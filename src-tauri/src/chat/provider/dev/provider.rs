use super::driver::{
    user_state_to_profile, viewer_profile, DevChannelContext, DevChannelDriver, DevChannelSink,
    EmoteNamesReader, ModerationNoticesReader,
};
use super::ingress::DevIngressContext;
use super::registry::{
    default_dev_channels, env_enabled, validate_entries, DevChannelEntry, PEPO_DEV_CHANNELS_ENV,
};
use super::types::DevViewerIdentity;
use super::{DEV_CHATTER_ID_PREFIX, DEV_PROVIDER_ID};
use crate::app_settings;
use crate::chat::ingress::ChatIngress;
use crate::chat::notifications::MentionRecipient;
use crate::chat::provider::{ChatProvider, ProviderAccount, ProviderTasks};
use crate::chat::runtime::{ChatRuntime, ProviderEngineStatus};
use crate::chat::users::UserProfile;
use crate::chat::{ChatEngine, EngineStatus, ProviderId};
use crate::chat_send::{ChatSendDiagnostics, ChatSendError, ChatSendErrorKind, SendAttempt};
use crate::mock_gen::ChatterPool;
use crate::token::TokenManager;
use crate::types::{ChannelCacheLoadState, ChatRoomInfo, ProviderChannelCache};
use crate::{SharedBadgeManager, SharedEmoteManager};
use futures::future::BoxFuture;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};
use tauri::{async_runtime::JoinHandle, AppHandle, Emitter, Manager};
use tauri_svelte_synced_store::StateSyncer;
use time::OffsetDateTime;
use tracing::{debug, info};

#[derive(Clone)]
struct DevSession {
    engine: Weak<ChatEngine>,
    ingress: ChatIngress,
    app: Option<AppHandle>,
    moderation_notices_enabled: ModerationNoticesReader,
    emote_names: EmoteNamesReader,
    viewer: DevViewerIdentity,
    active_rooms: Arc<Mutex<HashSet<String>>>,
    chatter_pool: Arc<ChatterPool>,
}

#[derive(Default)]
struct DevRuntimeState {
    session: Option<DevSession>,
    active_tasks: HashMap<String, JoinHandle<()>>,
}

#[derive(Debug, Default)]
pub(crate) struct ReconcileReport {
    pub joined: Vec<String>,
    pub left: Vec<String>,
    pub active: HashSet<String>,
    pub status: EngineStatus,
    pub status_changed: bool,
}

#[derive(Clone)]
pub struct DevChatProvider {
    entries: Arc<[DevChannelEntry]>,
    by_login: Arc<HashMap<String, usize>>,
    by_broadcaster_id: Arc<HashMap<String, usize>>,
    runtime: Arc<Mutex<DevRuntimeState>>,
}

impl DevChatProvider {
    pub fn from_env() -> Option<Self> {
        let raw = std::env::var(PEPO_DEV_CHANNELS_ENV).ok();
        if !env_enabled(raw.as_deref()) {
            info!(
                env = PEPO_DEV_CHANNELS_ENV,
                value = raw.as_deref().unwrap_or(""),
                "dev chat provider disabled by environment"
            );
            return None;
        }
        let entries = default_dev_channels();
        let logins: Vec<&str> = entries
            .iter()
            .map(|entry| entry.descriptor.login.as_str())
            .collect();
        info!(?logins, "dev chat provider enabled");
        Some(Self::with_channels(entries))
    }

    pub fn with_channels(entries: Vec<DevChannelEntry>) -> Self {
        validate_entries(&entries);
        let mut by_login = HashMap::with_capacity(entries.len());
        let mut by_broadcaster_id = HashMap::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            by_login.insert(entry.descriptor.login.clone(), index);
            by_broadcaster_id.insert(entry.descriptor.broadcaster_id.clone(), index);
        }
        Self {
            entries: entries.into(),
            by_login: Arc::new(by_login),
            by_broadcaster_id: Arc::new(by_broadcaster_id),
            runtime: Arc::new(Mutex::new(DevRuntimeState::default())),
        }
    }

    fn entry_by_login(&self, login: &str) -> Option<&DevChannelEntry> {
        let normalized = crate::normalize_channel_login(login);
        self.by_login
            .get(&normalized)
            .and_then(|&index| self.entries.get(index))
    }

    fn entry_by_broadcaster_id(&self, broadcaster_id: &str) -> Option<&DevChannelEntry> {
        self.by_broadcaster_id
            .get(broadcaster_id)
            .and_then(|&index| self.entries.get(index))
    }

    pub(crate) fn directory_snapshot(
        &self,
        active_rooms: &HashSet<String>,
        session_started_at: OffsetDateTime,
    ) -> ProviderChannelCache {
        let channels = self
            .entries
            .iter()
            .map(|entry| {
                let is_joined = active_rooms.contains(&entry.descriptor.login);
                (
                    entry.descriptor.login.clone(),
                    entry
                        .descriptor
                        .channel_status(is_joined, session_started_at),
                )
            })
            .collect();
        ProviderChannelCache {
            channels,
            load_state: ChannelCacheLoadState::Ready,
            last_refreshed_at: Some(session_started_at.unix_timestamp().max(0) as u64),
        }
    }

    fn new_session_chatter_pool(&self, viewer: &DevViewerIdentity) -> Arc<ChatterPool> {
        let reserved_user_ids = std::iter::once(viewer.user_id.clone()).chain(
            self.entries
                .iter()
                .map(|entry| entry.descriptor.broadcaster_id.clone()),
        );
        let reserved_logins = std::iter::once(viewer.login.clone()).chain(
            self.entries
                .iter()
                .map(|entry| entry.descriptor.login.clone()),
        );
        Arc::new(ChatterPool::with_reserved(
            DEV_CHATTER_ID_PREFIX,
            reserved_user_ids,
            reserved_logins,
        ))
    }

    fn build_context(session: &DevSession, entry: &DevChannelEntry) -> DevChannelContext {
        DevChannelContext {
            descriptor: entry.descriptor.clone(),
            viewer: session.viewer.clone(),
            capabilities: entry.descriptor.capabilities.clone(),
            sink: DevChannelSink::new(
                session.ingress.clone(),
                session.engine.clone(),
                session.app.clone(),
                Arc::clone(&session.moderation_notices_enabled),
                Arc::clone(&session.emote_names),
                entry.descriptor.chat_room_info(),
            ),
            chatter_pool: Arc::clone(&session.chatter_pool),
        }
    }

    #[cfg(test)]
    pub(crate) fn start_test_session(
        &self,
        engine: &Arc<ChatEngine>,
        viewer: DevViewerIdentity,
        ingress_context_builder: impl FnOnce(
            MentionRecipient,
            Arc<Mutex<HashSet<String>>>,
        ) -> DevIngressContext,
        moderation_notices_enabled: ModerationNoticesReader,
    ) -> Arc<Mutex<HashSet<String>>> {
        self.stop_active_session();
        engine.configure_provider_rooms(DEV_PROVIDER_ID, None);
        let active_rooms = Arc::new(Mutex::new(HashSet::new()));
        let recipient = MentionRecipient {
            user_id: viewer.user_id.clone(),
            login: viewer.login.clone(),
        };
        let ingress_context = ingress_context_builder(recipient, Arc::clone(&active_rooms));
        let emote_names = ingress_context.emote_names_reader();
        let ingress = ChatIngress::new(engine, DEV_PROVIDER_ID, ingress_context);
        self.seed_engine_rooms(engine);
        self.seed_engine_moderation_capabilities(engine, Some(viewer.user_id.clone()));
        let chatter_pool = self.new_session_chatter_pool(&viewer);
        let session = DevSession {
            engine: Arc::downgrade(engine),
            ingress,
            app: None,
            moderation_notices_enabled,
            emote_names,
            viewer,
            active_rooms: Arc::clone(&active_rooms),
            chatter_pool,
        };
        self.runtime.lock().unwrap().session = Some(session);
        active_rooms
    }

    fn seed_engine_rooms(&self, engine: &ChatEngine) {
        let mut state = engine.state.lock().unwrap();
        let rooms = state.rooms_for_mut(DEV_PROVIDER_ID);
        rooms.directory.clear();
        rooms.membership.followed.clear();
        for entry in self.entries.iter() {
            let info = entry.descriptor.chat_room_info();
            rooms.directory.insert(entry.descriptor.login.clone(), info);
            rooms
                .membership
                .followed
                .insert(entry.descriptor.login.clone(), entry.descriptor.is_live());
        }
    }

    fn seed_engine_moderation_capabilities(
        &self,
        engine: &ChatEngine,
        account_user_id: Option<String>,
    ) {
        let channels = self
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.descriptor.broadcaster_id.clone(),
                    entry.descriptor.capabilities.to_moderation_capabilities(),
                )
            })
            .collect();
        engine.set_static_moderation_capabilities(DEV_PROVIDER_ID, account_user_id, channels);
    }

    pub(crate) fn stop_active_session(&self) {
        let to_leave: Vec<(Arc<dyn DevChannelDriver>, String)> = {
            let mut runtime = self.runtime.lock().unwrap();
            let tasks = std::mem::take(&mut runtime.active_tasks);
            for (_, handle) in tasks {
                handle.abort();
            }
            let left_logins: Vec<String> = runtime
                .session
                .take()
                .map(|session| session.active_rooms.lock().unwrap().drain().collect())
                .unwrap_or_default();
            left_logins
                .into_iter()
                .filter_map(|login| {
                    let entry = self.entry_by_login(&login)?;
                    Some((
                        Arc::clone(&entry.driver),
                        entry.descriptor.broadcaster_id.clone(),
                    ))
                })
                .collect()
        };
        for (driver, broadcaster_id) in to_leave {
            driver.on_leave(&broadcaster_id);
        }
        for entry in self.entries.iter() {
            entry.driver.on_session_stop();
        }
    }

    pub(crate) fn reconcile_once(&self, engine: &Arc<ChatEngine>) -> Option<ReconcileReport> {
        let (intended, lingering) = {
            let mut state = engine.state.lock().unwrap();
            if !state.active {
                return None;
            }
            let policy = state.settings.collection_policy();
            let rooms = state.rooms_for_mut(DEV_PROVIDER_ID);
            let intended: HashSet<String> = rooms
                .membership
                .intended(policy)
                .into_iter()
                .filter(|login| self.by_login.contains_key(login))
                .collect();
            let lingering = if policy.recent {
                rooms.membership.lingering.len()
            } else {
                0
            };
            (intended, lingering)
        };

        let (to_leave, to_join, current_active) = {
            let mut runtime = self.runtime.lock().unwrap();
            let session = runtime.session.clone()?;
            if !session
                .engine
                .upgrade()
                .is_some_and(|current| Arc::ptr_eq(&current, engine))
            {
                return None;
            }

            let existing: HashSet<String> = session.active_rooms.lock().unwrap().clone();
            let mut left_logins: Vec<String> = existing.difference(&intended).cloned().collect();
            let mut join_logins: Vec<String> = intended.difference(&existing).cloned().collect();
            left_logins.sort();
            join_logins.sort();

            let mut to_leave = Vec::with_capacity(left_logins.len());
            {
                let mut active = session.active_rooms.lock().unwrap();
                for login in &left_logins {
                    active.remove(login);
                    if let Some(handle) = runtime.active_tasks.remove(login) {
                        handle.abort();
                    }
                    if let Some(entry) = self.entry_by_login(login) {
                        to_leave.push((
                            login.clone(),
                            Arc::clone(&entry.driver),
                            entry.descriptor.broadcaster_id.clone(),
                        ));
                    }
                }
            }

            let mut to_join = Vec::with_capacity(join_logins.len());
            {
                let mut active = session.active_rooms.lock().unwrap();
                for login in &join_logins {
                    if let Some(entry) = self.entry_by_login(login) {
                        active.insert(login.clone());
                        let ctx = Self::build_context(&session, entry);
                        to_join.push((login.clone(), Arc::clone(&entry.driver), ctx));
                    }
                }
            }

            let current_active = session.active_rooms.lock().unwrap().clone();
            (to_leave, to_join, current_active)
        };

        let mut left = Vec::with_capacity(to_leave.len());
        for (login, driver, broadcaster_id) in to_leave {
            debug!(channel = %login, "dev chat channel left");
            driver.on_leave(&broadcaster_id);
            left.push(login);
        }

        let mut joined = Vec::with_capacity(to_join.len());
        for (login, driver, ctx) in to_join {
            debug!(channel = %login, "dev chat channel joined");
            if let Some(handle) = driver.on_join(ctx) {
                let mut runtime = self.runtime.lock().unwrap();
                let still_active = runtime.session.as_ref().is_some_and(|session| {
                    session
                        .engine
                        .upgrade()
                        .is_some_and(|current| Arc::ptr_eq(&current, engine))
                        && session.active_rooms.lock().unwrap().contains(&login)
                });
                if still_active {
                    if let Some(previous) = runtime.active_tasks.insert(login.clone(), handle) {
                        previous.abort();
                    }
                } else {
                    handle.abort();
                }
            }
            joined.push(login);
        }

        let (status, status_changed) = {
            let mut state = engine.state.lock().unwrap();
            if !state.active {
                return None;
            }
            let rooms = state.rooms_for_mut(DEV_PROVIDER_ID);
            rooms.membership.selected = current_active.clone();
            let status = EngineStatus {
                connected: true,
                joined: current_active.len(),
                eligible: intended.len(),
                lingering,
                pending: 0,
                limited: 0,
                failures: Vec::new(),
            };
            let status_changed = rooms.status != status;
            rooms.status = status.clone();
            (status, status_changed)
        };

        Some(ReconcileReport {
            joined,
            left,
            active: current_active,
            status,
            status_changed,
        })
    }

    pub(crate) async fn send_for_session(
        &self,
        engine: &ChatEngine,
        broadcaster_id: &str,
        message: &str,
        diagnostics: Option<ChatSendDiagnostics>,
    ) -> Result<(), ChatSendError> {
        let attempt = SendAttempt::new(broadcaster_id, message, diagnostics);
        let session = {
            let runtime = self.runtime.lock().unwrap();
            runtime.session.clone().filter(|session| {
                session
                    .engine
                    .upgrade()
                    .is_some_and(|current| std::ptr::eq(current.as_ref(), engine))
                    && engine.active()
            })
        };
        let Some(session) = session else {
            return Err(attempt.missing_token());
        };
        let Some(entry) = self.entry_by_broadcaster_id(broadcaster_id) else {
            return attempt.finish_local(
                &session.viewer.user_id,
                DEV_PROVIDER_ID.as_str(),
                Err(ChatSendError {
                    kind: ChatSendErrorKind::Rejected,
                    message: "This dev channel does not exist.".into(),
                    details: format!("unknown dev broadcaster_id: {broadcaster_id}"),
                    attempt_id: None,
                    retry_after_ms: None,
                }),
            );
        };
        let ctx = Self::build_context(&session, entry);
        let result = entry.driver.on_send_message(&ctx, message.to_owned()).await;
        let result =
            attempt.finish_local(&session.viewer.user_id, DEV_PROVIDER_ID.as_str(), result);
        if result.is_ok() {
            engine.record_sent_message(
                DEV_PROVIDER_ID,
                broadcaster_id,
                &session.viewer.user_id,
                message,
            );
        }
        result
    }

    pub(crate) async fn lookup_profile(
        &self,
        id: Option<&str>,
        login: &str,
        refreshed_viewer_avatar: Option<String>,
    ) -> Result<Option<UserProfile>, String> {
        let session = self.runtime.lock().unwrap().session.clone();
        let Some(mut session) = session else {
            return Ok(None);
        };
        if let Some(avatar) = refreshed_viewer_avatar {
            if !avatar.is_empty() {
                session.viewer.profile_image_url = avatar;
            }
        }
        if id.is_some_and(|user_id| user_id == session.viewer.user_id)
            || login.eq_ignore_ascii_case(&session.viewer.login)
        {
            return Ok(Some(viewer_profile(&session.viewer)));
        }

        if let Some(entry) = id
            .and_then(|user_id| self.entry_by_broadcaster_id(user_id))
            .or_else(|| self.entry_by_login(login))
        {
            let ctx = Self::build_context(&session, entry);
            return entry.driver.lookup_user(&ctx, id, login).await;
        }

        if let Some(engine) = session.engine.upgrade().filter(|engine| engine.active()) {
            if let Some(user) = engine.cached_user_for(DEV_PROVIDER_ID, id, login) {
                return Ok(Some(user_state_to_profile(user)));
            }
        }

        let active_logins: Vec<String> = session
            .active_rooms
            .lock()
            .unwrap()
            .iter()
            .cloned()
            .collect();
        for active_login in active_logins {
            if let Some(entry) = self.entry_by_login(&active_login) {
                let ctx = Self::build_context(&session, entry);
                if let Some(profile) = entry.driver.lookup_user(&ctx, id, login).await? {
                    return Ok(Some(profile));
                }
            }
        }

        Ok(None)
    }

    #[cfg(test)]
    pub(crate) fn context_for_login(&self, login: &str) -> Option<DevChannelContext> {
        let session = self.runtime.lock().unwrap().session.clone()?;
        let entry = self.entry_by_login(login)?;
        Some(Self::build_context(&session, entry))
    }
}

impl ChatProvider for DevChatProvider {
    fn id(&self) -> ProviderId {
        DEV_PROVIDER_ID
    }

    fn auto_activate_with_default(&self) -> bool {
        true
    }

    fn resolve_channel<'a>(
        &self,
        _app: &'a AppHandle,
        _engine: &'a Arc<ChatEngine>,
        login: &'a str,
    ) -> BoxFuture<'a, Result<ChatRoomInfo, String>> {
        let result = self
            .entry_by_login(login)
            .map(|entry| entry.descriptor.chat_room_info())
            .ok_or_else(|| format!("channel not found: {login}"));
        Box::pin(std::future::ready(result))
    }

    fn send_chat_message<'a>(
        &self,
        _app: &'a AppHandle,
        engine: &'a ChatEngine,
        broadcaster_id: &'a str,
        message: &'a str,
        diagnostics: Option<ChatSendDiagnostics>,
    ) -> BoxFuture<'a, Result<(), ChatSendError>> {
        let provider = self.clone();
        Box::pin(async move {
            provider
                .send_for_session(engine, broadcaster_id, message, diagnostics)
                .await
        })
    }

    fn fetch_user_profile<'a>(
        &self,
        app: &'a AppHandle,
        id: Option<&'a str>,
        login: &'a str,
    ) -> BoxFuture<'a, Result<Option<UserProfile>, String>> {
        let provider = self.clone();
        let app = app.clone();
        Box::pin(async move {
            let refreshed_avatar = if let Some(token_manager) = app.try_state::<TokenManager>() {
                token_manager
                    .active_public_token()
                    .await
                    .map(|token| token.profile_image_url)
            } else {
                None
            };
            provider.lookup_profile(id, login, refreshed_avatar).await
        })
    }

    fn valid_user_login(&self, login: &str) -> bool {
        !login.is_empty()
            && login.len() <= 25
            && login
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    }

    fn start_session<'a>(
        &self,
        app: &'a AppHandle,
        engine: &'a Arc<ChatEngine>,
        account: &'a ProviderAccount,
    ) -> BoxFuture<'a, Result<ProviderTasks, String>> {
        let provider = self.clone();
        let app = app.clone();
        let engine = Arc::clone(engine);
        let account = account.clone();
        Box::pin(async move {
            provider.stop_active_session();
            engine.configure_provider_rooms(DEV_PROVIDER_ID, None);

            let badges = app.state::<SharedBadgeManager>().lock().await.clone();
            let emotes = app.state::<SharedEmoteManager>().lock().await.clone();
            for entry in provider.entries.iter() {
                if !entry.descriptor.custom_badges.is_empty() {
                    badges.register_ephemeral_channel(
                        DEV_PROVIDER_ID,
                        entry.descriptor.broadcaster_id.clone(),
                        entry.descriptor.custom_badges.clone(),
                    );
                }
                if !entry.descriptor.custom_emotes.is_empty() {
                    emotes.register_ephemeral_channel(
                        DEV_PROVIDER_ID,
                        entry.descriptor.broadcaster_id.clone(),
                        entry.descriptor.custom_emotes.clone(),
                    );
                }
            }

            let state_syncer = app.state::<StateSyncer>().inner().clone();
            let active_rooms = Arc::new(Mutex::new(HashSet::new()));
            let viewer = DevViewerIdentity {
                user_id: account.id.clone(),
                login: account.login.clone(),
                display_name: account.login.clone(),
                profile_image_url: account.profile_image_url.clone(),
            };
            let recipient = MentionRecipient {
                user_id: viewer.user_id.clone(),
                login: viewer.login.clone(),
            };
            let ingress_context = DevIngressContext::from_syncer(
                state_syncer.clone(),
                badges,
                emotes,
                recipient,
                Arc::clone(&active_rooms),
            );
            let emote_names = ingress_context.emote_names_reader();
            let ingress = ChatIngress::new(&engine, DEV_PROVIDER_ID, ingress_context);
            let moderation_notices_enabled: ModerationNoticesReader =
                Arc::new(move || app_settings(&state_syncer).chat.moderation_notices_enabled);

            provider.seed_engine_rooms(&engine);
            provider.seed_engine_moderation_capabilities(&engine, Some(viewer.user_id.clone()));

            let session_started_at = OffsetDateTime::now_utc();
            let initial_snapshot = provider.directory_snapshot(&HashSet::new(), session_started_at);
            app.state::<ChatRuntime>().update_directory(
                &app,
                &engine,
                DEV_PROVIDER_ID,
                false,
                |cache| {
                    *cache = initial_snapshot;
                    true
                },
            );

            let chatter_pool = provider.new_session_chatter_pool(&viewer);
            provider.runtime.lock().unwrap().session = Some(DevSession {
                engine: Arc::downgrade(&engine),
                ingress,
                app: Some(app.clone()),
                moderation_notices_enabled,
                emote_names,
                viewer,
                active_rooms,
                chatter_pool,
            });

            let stop_provider = provider.clone();
            let mut tasks = ProviderTasks::default();
            tasks.on_stop(move || {
                stop_provider.stop_active_session();
            });
            Ok(tasks)
        })
    }

    fn reconcile_rooms(&self, app: AppHandle, engine: Arc<ChatEngine>) -> JoinHandle<()> {
        let provider = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut changed = engine.changed.subscribe();
            loop {
                if !engine.active() {
                    break;
                }
                if let Some(report) = provider.reconcile_once(&engine) {
                    if !report.joined.is_empty() || !report.left.is_empty() {
                        app.state::<ChatRuntime>().update_directory(
                            &app,
                            &engine,
                            DEV_PROVIDER_ID,
                            false,
                            |cache| {
                                let mut updated = false;
                                for (login, status) in &mut cache.channels {
                                    let joined = report.active.contains(login);
                                    if status.is_joined != joined {
                                        status.is_joined = joined;
                                        updated = true;
                                    }
                                }
                                updated
                            },
                        );
                    }
                    if report.status_changed {
                        let _ = app.emit(
                            "chat_engine_status",
                            ProviderEngineStatus {
                                provider: DEV_PROVIDER_ID.as_str(),
                                status: report.status,
                            },
                        );
                    }
                }
                if changed.changed().await.is_err() {
                    break;
                }
            }
        })
    }

    fn stop_session(&self, _app: &AppHandle) {
        self.stop_active_session();
    }
}
