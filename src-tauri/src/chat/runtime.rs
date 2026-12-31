use super::moderation::{
    ChannelModerationCapabilities, ModerationCapabilitiesState, MODERATION_CAPABILITIES_KEY,
};
use super::notifications::{SessionNotificationsState, SESSION_NOTIFICATIONS_KEY};
use super::provider::{ChatProvider, ProviderAccount, ProviderRegistry, ProviderTasks};
use super::timeline::SystemMessageInput;
use super::users::{SyncedUserState, USER_DIRECTORY_KEY};
use super::{
    ChatEngine, ChatFeedContext, ChatFeedRequest, EngineStatus, FeedFrame, FeedScope, ProviderId,
    UserDirectoryPublishEvent,
};
use crate::types::{
    ChannelCache, ChatRoomInfo, NotificationSettings, ProviderChannelCache, TimestampStyle,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use synth_translate::plugin::TranslationExt;
use tauri::{AppHandle, Manager};
use tauri_svelte_synced_store::{MapSource, StateSyncer};

const USER_DIRECTORY_FLUSH_COOLDOWN: Duration = Duration::from_millis(200);

pub struct AppUserDirectorySource {
    app: AppHandle,
}

impl AppUserDirectorySource {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl MapSource for AppUserDirectorySource {
    type Value = SyncedUserState;

    fn get(&self, key: &str) -> Option<Self::Value> {
        self.get_many(&[key]).remove(key)
    }

    fn get_many(&self, keys: &[&str]) -> HashMap<String, Self::Value> {
        let Some(runtime) = self.app.try_state::<ChatRuntime>() else {
            return HashMap::new();
        };
        let Ok(engine) = runtime.current() else {
            return HashMap::new();
        };
        engine.synced_users_many(keys)
    }

    fn resolve_alias(&self, alias: &str) -> Option<String> {
        self.resolve_aliases(&[alias]).remove(alias)
    }

    fn resolve_aliases(&self, aliases: &[&str]) -> HashMap<String, String> {
        let Some(runtime) = self.app.try_state::<ChatRuntime>() else {
            return HashMap::new();
        };
        let Ok(engine) = runtime.current() else {
            return HashMap::new();
        };
        engine.resolve_user_aliases(aliases)
    }
}

pub struct ChatRuntime {
    registry: ProviderRegistry,
    activation: tokio::sync::Mutex<()>,
    session: Mutex<Option<ChatSession>>,
}

struct ChatSession {
    engine: Arc<ChatEngine>,
    account: String,
    directory: ChannelCache,
    providers: HashMap<ProviderId, (Arc<dyn ChatProvider>, Option<ProviderTasks>)>,
    _workers: ProviderTasks,
}

impl Default for ChatRuntime {
    fn default() -> Self {
        Self::new(ProviderRegistry::default())
    }
}

impl ChatRuntime {
    pub(crate) fn new(registry: ProviderRegistry) -> Self {
        Self {
            registry,
            activation: tokio::sync::Mutex::new(()),
            session: Mutex::new(None),
        }
    }

    pub fn current(&self) -> Result<Arc<ChatEngine>, String> {
        self.session
            .lock()
            .unwrap()
            .as_ref()
            .map(|session| session.engine.clone())
            .ok_or_else(|| "chat engine is not running".into())
    }

    pub(crate) fn provider_id(&self, name: &str) -> Option<ProviderId> {
        self.registry.get(name).ok().map(|provider| provider.id())
    }

    pub(crate) fn provider(
        &self,
        name: &str,
    ) -> Result<(Arc<ChatEngine>, Arc<dyn ChatProvider>), String> {
        let provider = self.registry.get(name)?;
        let session = self.session.lock().unwrap();
        let session = session.as_ref().ok_or("chat engine is not running")?;
        if !session
            .providers
            .get(&provider.id())
            .is_some_and(|(_, tasks)| tasks.is_some())
        {
            return Err("This chat provider is unavailable.".into());
        }
        Ok((session.engine.clone(), provider))
    }

    pub(crate) async fn activate_default(
        &self,
        app: &AppHandle,
        settings: crate::types::AppSettings,
        user: &crate::types::UserToken,
    ) -> Result<Arc<ChatEngine>, String> {
        let account = ProviderAccount {
            id: user.user_id.clone(),
            login: user.login.clone(),
            profile_image_url: user.profile_image_url.clone(),
        };
        let providers = self
            .registry
            .auto_activate_ids()
            .into_iter()
            .map(|id| (id, account.clone()));
        self.activate(app, settings, &user.user_id, providers).await
    }

    pub(crate) async fn activate(
        &self,
        app: &AppHandle,
        settings: crate::types::AppSettings,
        account: &str,
        providers: impl IntoIterator<Item = (ProviderId, ProviderAccount)>,
    ) -> Result<Arc<ChatEngine>, String> {
        let _activation = self.activation.lock().await;
        let providers = providers
            .into_iter()
            .map(|(id, account)| Ok((self.registry.get(id.as_str())?, account)))
            .collect::<Result<Vec<_>, String>>()?;
        self.stop(app);
        let publisher_app = app.clone();
        let notification_app = app.clone();
        let moderation_app = app.clone();
        let visibility_app = app.clone();
        let history_writer = app
            .try_state::<crate::chat_history_db::ChatHistoryWriter>()
            .map(|writer| writer.inner().clone());
        if let Some(writer) = &history_writer {
            writer.set_enabled(settings.chat.history_persistence_enabled);
        }
        let engine = ChatEngine::with_all_publishers_and_history(
            settings.chat,
            Some(Arc::new(move |event| {
                let syncer = publisher_app.state::<StateSyncer>();
                match event {
                    UserDirectoryPublishEvent::Delta(changes) => {
                        syncer.notify_map(USER_DIRECTORY_KEY, changes)
                    }
                    UserDirectoryPublishEvent::Reset => syncer.reset_map(USER_DIRECTORY_KEY),
                }
            })),
            Some(Arc::new(move |snapshot| {
                notification_app.state::<StateSyncer>().update(
                    SESSION_NOTIFICATIONS_KEY,
                    snapshot,
                    true,
                );
            })),
            Some(Arc::new(move |snapshot| {
                moderation_app.state::<StateSyncer>().update(
                    MODERATION_CAPABILITIES_KEY,
                    snapshot,
                    true,
                );
            })),
            Some(Arc::new(move || {
                visibility_app
                    .get_webview_window(crate::MAIN_WINDOW_LABEL)
                    .is_some_and(|window| {
                        window.is_visible().unwrap_or(false)
                            && window.is_focused().unwrap_or(false)
                            && !window.is_minimized().unwrap_or(true)
                    })
            })),
            history_writer,
        );
        for (provider, account) in &providers {
            let url_provider = provider.clone();
            engine.register_provider_profile_url(
                provider.id(),
                Arc::new(move |login| url_provider.user_profile_url(login)),
            );
            engine.configure_provider_persistence(provider.id(), provider.persist_history());
            engine.configure_provider_account(
                provider.id(),
                super::notifications::MentionRecipient {
                    user_id: account.id.clone(),
                    login: account.login.clone(),
                },
            );
        }
        engine.configure_notifications(settings.notifications);
        engine.configure_translation(settings.translation);
        {
            let mut session = self.session.lock().unwrap();
            let mut directory = self.registry.load_directory(app, account);
            directory.providers.retain(|id, _| {
                providers
                    .iter()
                    .any(|(provider, _)| provider.id().as_str() == id)
            });
            let state_syncer = app.state::<StateSyncer>();
            state_syncer.update("channel_cache", directory.clone(), true);
            let mut workers = ProviderTasks::default();
            workers.extend([
                tauri::async_runtime::spawn(super::translation::run(
                    engine.clone(),
                    app.translation(),
                )),
                tauri::async_runtime::spawn(run_diagnostics_with_app(
                    engine.clone(),
                    Some(app.clone()),
                )),
                tauri::async_runtime::spawn(run_user_directory_sync(engine.clone())),
            ]);
            *session = Some(ChatSession {
                engine: engine.clone(),
                account: account.into(),
                directory,
                providers: providers
                    .iter()
                    .map(|(provider, _)| (provider.id(), (provider.clone(), None)))
                    .collect(),
                _workers: workers,
            });
        }

        for (provider, account) in providers {
            let result = provider.start_session(app, &engine, &account).await;
            let mut session = self.session.lock().unwrap();
            let Some(current) = session
                .as_mut()
                .filter(|session| Arc::ptr_eq(&session.engine, &engine))
            else {
                return Err("chat session ended".into());
            };
            match result {
                Ok(mut tasks) => {
                    tasks.extend([provider.reconcile_rooms(app.clone(), engine.clone())]);
                    current
                        .providers
                        .insert(provider.id(), (provider, Some(tasks)));
                }
                Err(error) => {
                    let stopped = session.take();
                    drop(session);
                    Self::finish_stop(app, stopped);
                    return Err(error);
                }
            }
        }
        if let Some(cards) = app.try_state::<crate::usercard::UserCardRuntime>() {
            cards.prewarm_for_session(app.clone());
        }
        Ok(engine)
    }

    pub fn stop(&self, app: &AppHandle) {
        if let Some(desktop) = app.try_state::<crate::desktop_notifications::DesktopNotifications>()
        {
            desktop.clear_pending_channel();
        }
        let stopped = self.take_current_session();
        if stopped.is_none() {
            let syncer = app.state::<StateSyncer>();
            syncer.reset_map(USER_DIRECTORY_KEY);
            syncer.update(
                SESSION_NOTIFICATIONS_KEY,
                SessionNotificationsState::default(),
                true,
            );
            syncer.update(
                MODERATION_CAPABILITIES_KEY,
                ModerationCapabilitiesState::default(),
                true,
            );
        }
        Self::finish_stop(app, stopped);
    }

    pub fn mark_session_notification_seen(&self, session_id: u64, sequence: u64) {
        if let Ok(engine) = self.current() {
            if engine.session_id() == session_id {
                engine.mark_notification_seen(sequence);
            }
        }
    }

    pub fn mark_session_notifications_read(&self, up_to_sequence: u64) {
        if let Ok(engine) = self.current() {
            engine.mark_notifications_read(up_to_sequence);
        }
    }

    pub fn clear_session_notifications(&self) {
        if let Ok(engine) = self.current() {
            engine.clear_notifications();
        }
    }

    pub(crate) fn stop_if_current(&self, app: &AppHandle, expected: &ChatEngine) -> bool {
        let Some(stopped) = self.take_session_if_current(expected) else {
            return false;
        };
        Self::finish_stop(app, Some(stopped));
        true
    }

    fn take_current_session(&self) -> Option<ChatSession> {
        self.session.lock().unwrap().take()
    }

    fn take_session_if_current(&self, expected: &ChatEngine) -> Option<ChatSession> {
        let mut session = self.session.lock().unwrap();
        if !session
            .as_ref()
            .is_some_and(|session| std::ptr::eq(session.engine.as_ref(), expected))
        {
            return None;
        }
        session.take()
    }

    fn shutdown_session(session: ChatSession, mut on_provider_stop: impl FnMut(&dyn ChatProvider)) {
        let ChatSession {
            engine,
            providers,
            _workers,
            ..
        } = session;
        // Abort background workers and provider tasks before shutting down the engine
        // so producers stop before consumers drop channels.
        drop(_workers);
        for (_, (provider, tasks)) in providers {
            drop(tasks);
            on_provider_stop(provider.as_ref());
        }
        engine.shutdown();
    }

    fn finish_stop(app: &AppHandle, session: Option<ChatSession>) {
        let Some(session) = session else {
            return;
        };
        Self::shutdown_session(session, |provider| provider.stop_session(app));
        if let Some(writer) = app.try_state::<crate::chat_history_db::ChatHistoryWriter>() {
            writer.flush_blocking();
        }
        if let Some(network) = app.try_state::<crate::network::NetworkRuntime>() {
            network.recovered(app, crate::CHAT_HISTORY_PERSISTENCE_INCIDENT_OP);
        }
        if let Some(desktop) = app.try_state::<crate::desktop_notifications::DesktopNotifications>()
        {
            desktop.clear_pending_channel();
        }
        app.state::<StateSyncer>()
            .update("channel_cache", ChannelCache::default(), true);
        app.state::<StateSyncer>().update(
            MODERATION_CAPABILITIES_KEY,
            ModerationCapabilitiesState::default(),
            true,
        );
        if let Some(cards) = app.try_state::<crate::usercard::UserCardRuntime>() {
            cards.close_all(app);
        }
    }

    pub(super) fn directory_for(
        &self,
        engine: &ChatEngine,
        provider: ProviderId,
    ) -> ProviderChannelCache {
        self.session
            .lock()
            .unwrap()
            .as_ref()
            .filter(|session| std::ptr::eq(session.engine.as_ref(), engine))
            .and_then(|session| session.directory.providers.get(provider.as_str()))
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn update_directory(
        &self,
        app: &AppHandle,
        engine: &ChatEngine,
        provider: ProviderId,
        persist: bool,
        update: impl FnOnce(&mut ProviderChannelCache) -> bool,
    ) {
        let mut session = self.session.lock().unwrap();
        let Some(session) = session.as_mut().filter(|session| {
            std::ptr::eq(session.engine.as_ref(), engine)
                && session.providers.contains_key(&provider)
        }) else {
            return;
        };
        let snapshot = session
            .directory
            .providers
            .entry(provider.as_str().into())
            .or_default();
        if update(snapshot) {
            if persist {
                self.registry
                    .save_directory(app, &session.account, &session.directory);
            }
            app.state::<StateSyncer>()
                .update("channel_cache", session.directory.clone(), true);
        }
    }

    pub(crate) fn sync_watched_channels(&self, app: &AppHandle, settings: &NotificationSettings) {
        let (engine, seeds) = {
            let mut session = self.session.lock().unwrap();
            let Some(session) = session.as_mut() else {
                return;
            };
            let mut changed = false;
            let mut seeds: Vec<(ProviderId, String, Option<String>)> = Vec::new();
            for (provider_name, snapshot) in &mut session.directory.providers {
                let provider_id = session
                    .providers
                    .keys()
                    .copied()
                    .find(|id| id.as_str() == provider_name);
                for (login, status) in &mut snapshot.channels {
                    let watched = settings.watches_channel(provider_name, login);
                    if status.is_watched != watched {
                        status.is_watched = watched;
                        changed = true;
                        if watched {
                            if let Some(provider_id) = provider_id {
                                let stream_id = status
                                    .is_live
                                    .then(|| status.stream.as_ref().map(|stream| stream.id.clone()))
                                    .flatten();
                                seeds.push((provider_id, login.clone(), stream_id));
                            }
                        }
                    }
                }
                let before = snapshot.channels.len();
                snapshot.channels.retain(|_, status| {
                    status.is_followed || status.is_joined || status.is_watched
                });
                if snapshot.channels.len() != before {
                    changed = true;
                }
            }
            if changed {
                self.registry
                    .save_directory(app, &session.account, &session.directory);
                app.state::<StateSyncer>()
                    .update("channel_cache", session.directory.clone(), true);
            }
            (session.engine.clone(), seeds)
        };
        for (provider, login, stream_id) in seeds {
            engine.seed_go_live_channel(provider, &login, stream_id.as_deref());
        }
    }
}

#[derive(Deserialize, specta::Type)]
pub struct ChatRoomRef {
    pub provider: String,
    pub login: String,
}

#[derive(Deserialize, specta::Type)]
pub struct LoadOlderChannelHistoryRequest {
    pub provider: String,
    pub broadcaster_id: String,
    pub channel_login: String,
    pub before_cursor: super::HistoryCursor,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Deserialize, specta::Type)]
pub struct LoadOlderUserHistoryRequest {
    pub scope: ChatUserHistoryScope,
    pub target: super::store::UserHistoryTarget,
    pub before_cursor: super::HistoryCursor,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub provider: Option<String>,
}

#[derive(Deserialize, specta::Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatUserHistoryScope {
    Channel {
        provider: String,
        channel_id: String,
        channel_login: String,
    },
    All,
}

#[derive(Clone, Serialize, specta::Type)]
pub(crate) struct ProviderEngineStatus {
    pub provider: &'static str,
    pub status: EngineStatus,
}

#[tauri::command]
pub fn get_chat_feed_context(
    window: tauri::WebviewWindow,
    app: AppHandle,
) -> Result<ChatFeedContext, String> {
    Ok(app
        .state::<ChatRuntime>()
        .current()?
        .feed_context(window.label()))
}

#[tauri::command]
pub async fn format_chat_timestamps(
    locale: String,
    style: TimestampStyle,
    timestamps: Vec<String>,
    app: AppHandle,
) -> Result<super::timestamps::ChatTimestampBatch, String> {
    let engine = app.state::<ChatRuntime>().current()?;
    tauri::async_runtime::spawn_blocking(move || {
        engine.format_timestamp_batch(locale, style, timestamps)
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn post_system_message(
    provider: String,
    room: ChatRoomInfo,
    input: SystemMessageInput,
    app: AppHandle,
) -> Result<bool, String> {
    let (engine, provider) = app.state::<ChatRuntime>().provider(&provider)?;
    engine.insert_system_for(provider.id(), room, input)
}

pub(super) async fn prepare_feed(
    engine: &Arc<ChatEngine>,
    provider: ProviderId,
    owner: &str,
    request: &ChatFeedRequest,
    login: String,
    resolve: impl std::future::Future<Output = Result<ChatRoomInfo, String>>,
) -> Result<(ChatRoomInfo, super::FeedSubscription), String> {
    if !engine.begin_request(owner, request) {
        return Err("subscription canceled".into());
    }
    let info = match resolve.await {
        Ok(info) => info,
        Err(error) => {
            engine.detach(owner, request);
            return Err(error);
        }
    };
    engine.observe_room_broadcaster_for(provider, &info);
    engine
        .hydrate_room_if_needed(provider, &info, owner, request)
        .await;
    let feed = engine.subscribe_provider(provider, FeedScope::Channel(login.clone()));
    if !engine.attach_room(provider, owner, request, login, feed.id) {
        return Err("subscription canceled".into());
    }
    Ok((info, feed))
}

#[tauri::command]
pub async fn subscribe_chat(
    room: ChatRoomRef,
    request: ChatFeedRequest,
    on_event: tauri::ipc::Channel<FeedFrame>,
    window: tauri::WebviewWindow,
    app: AppHandle,
) -> Result<ChatRoomInfo, String> {
    let (engine, provider) = app.state::<ChatRuntime>().provider(&room.provider)?;
    let login = crate::normalize_channel_login(&room.login);
    let owner = window.label().to_owned();
    let (info, mut feed) = prepare_feed(
        &engine,
        provider.id(),
        &owner,
        &request,
        login.clone(),
        provider.resolve_channel(&app, &engine, &login),
    )
    .await?;
    let weak = Arc::downgrade(&engine);
    tauri::async_runtime::spawn(async move {
        loop {
            let Some(engine) = weak.upgrade() else {
                break;
            };
            if !engine.request_active(&owner, &request) {
                break;
            }
            for frame in feed.poll() {
                if on_event
                    .send(engine.prepare_frame(frame.as_ref().clone()))
                    .is_err()
                {
                    engine.detach(&owner, &request);
                    return;
                }
            }
            drop(engine);
            if !feed.changed().await {
                break;
            }
        }
    });
    Ok(info)
}

fn resolve_user_history_params(
    scope: ChatUserHistoryScope,
    mut target: super::store::UserHistoryTarget,
    explicit_provider: Option<String>,
    window_label: &str,
    app: &AppHandle,
) -> Result<
    (
        String,
        super::store::UserHistoryScope,
        super::store::UserHistoryTarget,
    ),
    String,
> {
    target.login = target.login.trim().to_ascii_lowercase();
    target.user_id = target.user_id.filter(|id| !id.trim().is_empty());
    if target.user_id.is_none() && target.login.is_empty() {
        return Err("This user reference is incomplete.".into());
    }
    use super::store::UserHistoryScope;
    let (provider, scope) = match scope {
        ChatUserHistoryScope::Channel {
            provider,
            channel_id,
            channel_login,
        } => {
            let channel_id = channel_id.trim().to_owned();
            let channel_login = crate::normalize_channel_login(&channel_login);
            if channel_id.is_empty() && channel_login.is_empty() {
                return Err("This channel reference is incomplete.".into());
            }
            (
                provider,
                UserHistoryScope::Channel {
                    channel_id,
                    channel_login,
                },
            )
        }
        ChatUserHistoryScope::All => {
            let provider = explicit_provider
                .map(|p| p.trim().to_owned())
                .filter(|p| !p.is_empty())
                .or_else(|| {
                    app.state::<crate::usercard::UserCardRuntime>()
                        .provider_for_window(window_label)
                        .map(|provider| provider.as_str().to_owned())
                })
                .ok_or("User history requires an open user card.")?;
            (provider, UserHistoryScope::All)
        }
    };
    Ok((provider, scope, target))
}

#[tauri::command]
pub async fn subscribe_user_history(
    scope: ChatUserHistoryScope,
    target: super::store::UserHistoryTarget,
    request: ChatFeedRequest,
    on_event: tauri::ipc::Channel<FeedFrame>,
    window: tauri::WebviewWindow,
    app: AppHandle,
) -> Result<(), String> {
    let owner = window.label().to_owned();
    let (provider, scope, target) = resolve_user_history_params(scope, target, None, &owner, &app)?;
    let (engine, provider) = app.state::<ChatRuntime>().provider(&provider)?;
    let provider = provider.id();
    if !engine.begin_request(&owner, &request) {
        return Err("subscription canceled".into());
    }
    let mut feed = engine
        .prepare_user_history_feed(provider, &owner, &request, scope, target)
        .await?;
    let weak = Arc::downgrade(&engine);
    tauri::async_runtime::spawn(async move {
        loop {
            let Some(engine) = weak.upgrade() else {
                break;
            };
            if !engine.request_active(&owner, &request) {
                break;
            }
            for frame in feed.poll() {
                if on_event
                    .send(engine.prepare_frame(frame.as_ref().clone()))
                    .is_err()
                {
                    engine.detach(&owner, &request);
                    return;
                }
            }
            drop(engine);
            if !feed.changed().await {
                break;
            }
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn load_older_user_history(
    request: LoadOlderUserHistoryRequest,
    window: tauri::WebviewWindow,
    app: AppHandle,
) -> Result<super::ChatHistoryPage, String> {
    let (provider, scope, target) = resolve_user_history_params(
        request.scope,
        request.target,
        request.provider,
        window.label(),
        &app,
    )?;
    let (engine, provider) = app.state::<ChatRuntime>().provider(&provider)?;
    engine
        .load_older_user_history(
            provider.id(),
            &scope,
            &target,
            request.before_cursor,
            request.limit,
        )
        .await
}

#[tauri::command]
pub async fn load_older_channel_history(
    request: LoadOlderChannelHistoryRequest,
    app: AppHandle,
) -> Result<super::ChatHistoryPage, String> {
    let (engine, provider) = app.state::<ChatRuntime>().provider(&request.provider)?;
    engine
        .load_older_channel_history(
            provider.id(),
            &request.broadcaster_id,
            &request.channel_login,
            request.before_cursor,
            request.limit,
        )
        .await
}

#[tauri::command]
pub async fn get_chat_history_stats(
    app: AppHandle,
) -> Result<crate::chat_history_db::ChatHistoryStats, String> {
    let writer = app
        .try_state::<crate::chat_history_db::ChatHistoryWriter>()
        .ok_or_else(|| "Chat history database is unavailable.".to_owned())?
        .inner()
        .clone();
    if !writer.is_available() {
        return Err("Chat history database is unavailable.".to_owned());
    }
    writer.flush().await;
    let db = writer.db().clone();
    tauri::async_runtime::spawn_blocking(move || db.stats())
        .await
        .map_err(|error| format!("Failed to read chat history stats: {error}"))?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn clear_channel_chat_history(
    provider: String,
    broadcaster_id: String,
    app: AppHandle,
) -> Result<crate::chat_history_db::ClearHistoryOutcome, String> {
    let provider_trimmed = provider.trim().to_ascii_lowercase();
    let broadcaster_trimmed = broadcaster_id.trim().to_owned();
    if provider_trimmed.is_empty() || broadcaster_trimmed.is_empty() {
        return Err("Channel reference is incomplete.".to_owned());
    }
    let writer = app
        .try_state::<crate::chat_history_db::ChatHistoryWriter>()
        .ok_or_else(|| "Chat history database is unavailable.".to_owned())?
        .inner()
        .clone();
    let outcome = writer
        .clear_channel(provider_trimmed.clone(), broadcaster_trimmed.clone())
        .await
        .map_err(|error| error.to_string())?;
    if let Some(runtime) = app.try_state::<ChatRuntime>() {
        if let (Ok(engine), Some(provider_id)) =
            (runtime.current(), runtime.provider_id(&provider_trimmed))
        {
            engine
                .clear_channel_history(
                    provider_id,
                    &broadcaster_trimmed,
                    outcome.cleared_login.as_deref(),
                )
                .await;
        }
    }
    Ok(outcome)
}

#[tauri::command]
pub async fn clear_all_chat_history(
    app: AppHandle,
) -> Result<crate::chat_history_db::ClearHistoryOutcome, String> {
    let writer = app
        .try_state::<crate::chat_history_db::ChatHistoryWriter>()
        .ok_or_else(|| "Chat history database is unavailable.".to_owned())?
        .inner()
        .clone();
    let outcome = writer
        .clear_all()
        .await
        .map_err(|error| error.to_string())?;
    if let Some(runtime) = app.try_state::<ChatRuntime>() {
        if let Ok(engine) = runtime.current() {
            engine.clear_all_history().await;
        }
    }
    Ok(outcome)
}

#[tauri::command]
pub fn acknowledge_chat(
    request: ChatFeedRequest,
    cursor: u64,
    window: tauri::WebviewWindow,
    app: AppHandle,
) {
    if let Ok(engine) = app.state::<ChatRuntime>().current() {
        engine.acknowledge(window.label(), &request, cursor);
    }
}
#[tauri::command]
pub fn unsubscribe_chat(request: ChatFeedRequest, window: tauri::WebviewWindow, app: AppHandle) {
    if let Ok(engine) = app.state::<ChatRuntime>().current() {
        engine.detach(window.label(), &request);
    }
}

#[tauri::command]
pub fn set_live_chat_visibility(
    room: Option<ChatRoomRef>,
    window: tauri::WebviewWindow,
    app: AppHandle,
) -> Result<(), String> {
    if window.label() != crate::MAIN_WINDOW_LABEL {
        return Ok(());
    }
    let runtime = app.state::<ChatRuntime>();
    match room {
        Some(room) => {
            let login = crate::normalize_channel_login(&room.login);
            if login.is_empty() {
                if let Ok(engine) = runtime.current() {
                    engine.set_visible_live_chat(None);
                }
                return Ok(());
            }
            match runtime.provider(&room.provider) {
                Ok((engine, provider)) => {
                    engine.set_visible_live_chat(Some((provider.id(), login)));
                }
                Err(_) => {
                    if let Ok(engine) = runtime.current() {
                        engine.set_visible_live_chat(None);
                    }
                }
            }
        }
        None => {
            if let Ok(engine) = runtime.current() {
                engine.set_visible_live_chat(None);
            }
        }
    }
    Ok(())
}
#[tauri::command]
pub fn get_chat_engine_status(provider: String, app: AppHandle) -> Result<EngineStatus, String> {
    let (engine, provider) = app.state::<ChatRuntime>().provider(&provider)?;
    let state = engine.state.lock().unwrap();
    Ok(state
        .providers
        .get(&provider.id())
        .map(|rooms| rooms.status.clone())
        .unwrap_or_default())
}

#[tauri::command]
pub fn get_channel_moderation_capabilities(
    provider: String,
    broadcaster_id: String,
    app: AppHandle,
) -> Result<ChannelModerationCapabilities, String> {
    let (engine, provider) = app.state::<ChatRuntime>().provider(&provider)?;
    Ok(provider.moderation_capabilities(&engine, broadcaster_id.trim()))
}

#[tauri::command]
pub async fn refresh_moderation_capabilities(
    provider: String,
    app: AppHandle,
) -> Result<(), String> {
    let (engine, provider) = app.state::<ChatRuntime>().provider(&provider)?;
    provider
        .refresh_moderation_capabilities(&app, &engine)
        .await
}

const DEFAULT_MENTION_RESULT_LIMIT: usize = 10;
const MAX_MENTION_RESULT_LIMIT: usize = 50;

#[tauri::command]
pub fn search_mention_users(
    provider: String,
    channel_id: String,
    query: String,
    exclude_user_id: Option<String>,
    exclude_login: Option<String>,
    limit: Option<usize>,
    app: AppHandle,
) -> Result<Vec<super::users::MentionSuggestion>, String> {
    let Ok((engine, provider)) = app.state::<ChatRuntime>().provider(&provider) else {
        return Ok(Vec::new());
    };
    let limit = limit
        .unwrap_or(DEFAULT_MENTION_RESULT_LIMIT)
        .clamp(1, MAX_MENTION_RESULT_LIMIT);
    Ok(engine.search_mention_users_for(
        provider.id(),
        &channel_id,
        &query,
        exclude_user_id.as_deref(),
        exclude_login.as_deref(),
        limit,
    ))
}

pub async fn run_diagnostics(engine: Arc<ChatEngine>) {
    run_diagnostics_with_app(engine, None).await;
}

async fn evict_unjoined_channels(engine: &ChatEngine, app: &AppHandle) {
    let pinned_user_cards = app
        .try_state::<crate::usercard::UserCardRuntime>()
        .map(|cards| cards.pinned_channels())
        .unwrap_or_default();
    let emotes = if let Some(state) = app.try_state::<crate::SharedEmoteManager>() {
        Some(state.lock().await.clone())
    } else {
        None
    };
    let badges = if let Some(state) = app.try_state::<crate::SharedBadgeManager>() {
        Some(state.lock().await.clone())
    } else {
        None
    };
    let mut twitch_cached_scopes = std::collections::HashSet::new();
    if let Some(manager) = &emotes {
        twitch_cached_scopes.extend(manager.channel_scopes());
    }
    if let Some(manager) = &badges {
        twitch_cached_scopes.extend(manager.channel_scopes());
    }
    let evicted_twitch = engine.evict_unjoined_rooms(&twitch_cached_scopes, &pinned_user_cards);
    if !evicted_twitch.is_empty() {
        let mut evicted_emote_scopes = 0usize;
        let mut evicted_badge_scopes = 0usize;
        for broadcaster_id in &evicted_twitch {
            if let Some(manager) = &emotes {
                if manager.evict_channel_scope(broadcaster_id) {
                    evicted_emote_scopes += 1;
                }
            }
            if let Some(manager) = &badges {
                if manager.evict_channel_scope(broadcaster_id) {
                    evicted_badge_scopes += 1;
                }
            }
        }
        tracing::debug!(
            evicted_rooms = evicted_twitch.len(),
            evicted_emote_scopes,
            evicted_badge_scopes,
            "evicted unjoined channel history and in-memory metadata scopes"
        );
    }
}

async fn run_diagnostics_with_app(engine: Arc<ChatEngine>, app: Option<AppHandle>) {
    let mut changed = engine.changed.subscribe();
    let mut timer = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(60),
        Duration::from_secs(60),
    );
    loop {
        tokio::select! {
            _ = timer.tick() => {
                if !engine.active() { break; }
                if let Some(app) = &app {
                    evict_unjoined_channels(&engine, app).await;
                }
                crate::intern::prune_all();
                let metrics = engine.metrics();
                let joined: usize = engine.state.lock().unwrap().providers.values().map(|rooms| rooms.status.joined).sum();
                let estimated_history_gb = metrics.estimated_history_bytes as f64 / 1_000_000_000.0;
                tracing::info!(joined_channels = joined, channels_with_history = metrics.channels_with_history,
                    retained_messages = metrics.retained_messages, history_limit_per_channel = metrics.history_limit_per_channel,
                    estimated_history_bytes = metrics.estimated_history_bytes,
                    estimated_history_gb = %format_args!("{estimated_history_gb:.9}"), "chat store summary");
                if let Some(app) = &app {
                    if let Some(writer) = app.try_state::<crate::chat_history_db::ChatHistoryWriter>() {
                        let writer_metrics = writer.metrics();
                        if writer.is_available() && writer.is_enabled() {
                            let db = writer.db().clone();
                            match tauri::async_runtime::spawn_blocking(move || db.stats()).await {
                                Ok(Ok(stats)) => {
                                    tracing::info!(
                                        db_bytes = stats.db_bytes,
                                        wal_bytes = stats.wal_bytes,
                                        total_bytes = stats.total_bytes,
                                        total_entries = stats.total_entries,
                                        persisted_channels = stats.channels.len(),
                                        queue_depth = writer_metrics.queue_depth,
                                        enqueued_ops = writer_metrics.enqueued_ops,
                                        written_ops = writer_metrics.written_ops,
                                        inserted_entries = writer_metrics.inserted_entries,
                                        duplicate_entries = writer_metrics.duplicate_entries,
                                        deleted_messages = writer_metrics.deleted_messages,
                                        batches_committed = writer_metrics.batches_committed,
                                        dropped_ops = writer_metrics.dropped_ops,
                                        write_errors = writer_metrics.write_errors,
                                        "chat history persistence summary"
                                    );
                                }
                                Ok(Err(error)) => {
                                    tracing::warn!(%error, "failed to collect chat history db stats");
                                }
                                Err(error) => {
                                    tracing::warn!(%error, "chat history db stats task failed");
                                }
                            }
                        }
                    }
                }
                #[cfg(feature = "memory-diagnostics")]
                if let Some(app) = &app {
                    crate::memory_diagnostics::log_memory_diagnostics(app, &engine).await;
                }
            }
            result = changed.changed() => {
                if result.is_err() || !engine.active() { break; }
            }
        }
    }
}

async fn run_user_directory_sync(engine: Arc<ChatEngine>) {
    let mut rx = engine.user_sync_changes();
    while rx.changed().await.is_ok() {
        if !engine.active() {
            break;
        }
        engine.flush_users();
        tokio::time::sleep(USER_DIRECTORY_FLUSH_COOLDOWN).await;
        if !engine.active() {
            break;
        }
        engine.flush_users();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ChannelMessage, ChatSettings};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tauri::ipc::{Channel, InvokeResponseBody};
    use tauri_svelte_synced_store::{MapDeliveryMode, MapMessage, StateSyncerConfig};

    struct TestUserDirectorySource {
        runtime: Arc<ChatRuntime>,
        lookups: Arc<AtomicUsize>,
    }

    impl MapSource for TestUserDirectorySource {
        type Value = SyncedUserState;

        fn get(&self, key: &str) -> Option<Self::Value> {
            self.get_many(&[key]).remove(key)
        }

        fn get_many(&self, keys: &[&str]) -> HashMap<String, Self::Value> {
            self.lookups.fetch_add(1, Ordering::SeqCst);
            let Ok(engine) = self.runtime.current() else {
                return HashMap::new();
            };
            engine.synced_users_many(keys)
        }

        fn resolve_aliases(&self, aliases: &[&str]) -> HashMap<String, String> {
            self.lookups.fetch_add(1, Ordering::SeqCst);
            let Ok(engine) = self.runtime.current() else {
                return HashMap::new();
            };
            engine.resolve_user_aliases(aliases)
        }
    }

    fn sample_message() -> ChannelMessage {
        serde_json::from_value(serde_json::json!({
            "ts": "2026-12-23T16:48:53Z",
            "broadcaster_user_id": "120036289",
            "broadcaster_user_name": "denims",
            "broadcaster_user_login": "denims",
            "chatter_user_id": "526354995",
            "chatter_user_name": "yepkawk",
            "chatter_user_login": "yepkawk",
            "message_id": "msg-1",
            "text": "hello",
            "fragments": [{"Text": {"index": 0, "text": "hello"}}],
            "message_type": "text",
            "badges": [],
            "color": "#ffffff",
            "translation": null,
            "index": 1,
            "channel_sequence": 0
        }))
        .unwrap()
    }

    #[test]
    fn stop_with_watched_user_directory_reset_does_not_deadlock() {
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_store::Builder::new().build())
            .plugin(tauri_svelte_synced_store::plugin(
                StateSyncerConfig::default(),
            ))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("build mock tauri app");
        let syncer = app
            .state::<StateSyncer<tauri::test::MockRuntime>>()
            .inner()
            .clone();

        let runtime = Arc::new(ChatRuntime::default());
        let lookups = Arc::new(AtomicUsize::new(0));
        syncer.register_map(
            USER_DIRECTORY_KEY,
            Arc::new(TestUserDirectorySource {
                runtime: runtime.clone(),
                lookups: lookups.clone(),
            }),
        );

        let publisher_syncer = syncer.clone();
        let engine = ChatEngine::with_publishers_and_visibility(
            ChatSettings::default(),
            Some(Arc::new(move |event| match event {
                UserDirectoryPublishEvent::Delta(changes) => {
                    publisher_syncer.notify_map(USER_DIRECTORY_KEY, changes)
                }
                UserDirectoryPublishEvent::Reset => publisher_syncer.reset_map(USER_DIRECTORY_KEY),
            })),
            None,
            None,
        );
        engine.insert(sample_message());
        *runtime.session.lock().unwrap() = Some(ChatSession {
            engine: engine.clone(),
            account: "526354995".into(),
            directory: ChannelCache::default(),
            providers: HashMap::new(),
            _workers: ProviderTasks::default(),
        });

        let received = Arc::new(Mutex::new(Vec::<MapMessage>::new()));
        let sink = received.clone();
        let channel = Channel::new(move |body| {
            if let InvokeResponseBody::Json(raw) = body {
                let msg: MapMessage = serde_json::from_str(&raw).expect("valid MapMessage");
                sink.lock().unwrap().push(msg);
            }
            Ok(())
        });
        let sub_id = syncer
            .subscribe_map_with_labels(
                USER_DIRECTORY_KEY,
                "main",
                "main",
                channel,
                MapDeliveryMode::OnDemand,
            )
            .expect("subscribe map");
        syncer
            .watch_map_keys(
                USER_DIRECTORY_KEY,
                "main",
                &sub_id,
                vec!["twitch:526354995".into()],
                vec!["twitch:yepkawk".into()],
            )
            .expect("watch map keys");

        let lookups_before_stop = lookups.load(Ordering::SeqCst);
        assert!(lookups_before_stop > 0);

        let runtime_for_thread = runtime.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let stopped = runtime_for_thread.take_current_session();
            assert!(stopped.is_some());
            ChatRuntime::shutdown_session(stopped.unwrap(), |_| {});
            let _ = done_tx.send(());
        });

        done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("session shutdown must not deadlock while resetting watched user_directory");
        assert!(runtime.current().is_err());
        assert!(!engine.active());
        assert!(
            lookups.load(Ordering::SeqCst) > lookups_before_stop,
            "reset_map should have re-queried MapSource during shutdown"
        );

        let messages = received.lock().unwrap();
        let reset = messages
            .iter()
            .rev()
            .find_map(|msg| match msg {
                MapMessage::Reset {
                    upserts, aliases, ..
                } => Some((upserts, aliases)),
                _ => None,
            })
            .expect("expected Reset frame after shutdown");
        assert!(reset.0.is_empty());
        assert!(reset.1.is_empty());
    }

    #[test]
    fn stop_if_current_drops_provider_tasks_before_engine_shutdown() {
        let runtime = ChatRuntime::default();
        let engine = ChatEngine::new(ChatSettings::default());
        let other_engine = ChatEngine::new(ChatSettings::default());

        let provider = runtime.registry.get("twitch").expect("default provider");
        let active_when_tasks_dropped = Arc::new(AtomicBool::new(false));
        let active_flag = active_when_tasks_dropped.clone();
        let engine_for_hook = engine.clone();
        let mut tasks = ProviderTasks::default();
        tasks.on_stop(move || {
            active_flag.store(engine_for_hook.active(), Ordering::SeqCst);
        });

        let mut providers = HashMap::new();
        providers.insert(provider.id(), (provider, Some(tasks)));
        *runtime.session.lock().unwrap() = Some(ChatSession {
            engine: engine.clone(),
            account: "526354995".into(),
            directory: ChannelCache::default(),
            providers,
            _workers: ProviderTasks::default(),
        });

        assert!(runtime.take_session_if_current(&other_engine).is_none());
        let stopped = runtime
            .take_session_if_current(&engine)
            .expect("should take matching session");
        assert!(runtime.current().is_err());

        let mut stopped_providers = 0usize;
        ChatRuntime::shutdown_session(stopped, |_| {
            stopped_providers += 1;
        });

        assert_eq!(stopped_providers, 1);
        assert!(
            active_when_tasks_dropped.load(Ordering::SeqCst),
            "provider tasks should be aborted/dropped before engine.shutdown() marks engine inactive"
        );
        assert!(!engine.active());
    }
}
