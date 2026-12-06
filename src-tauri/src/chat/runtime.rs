use super::ingress::ChatIngress;
use super::timeline::SystemMessageInput;
use super::{
    admission::{AdmissionAction, AdmissionCoordinator},
    membership::STEADY_ROOMS,
    ChatEngine, ChatFeedContext, ChatFeedRequest, EngineStatus, FeedFrame, FeedScope,
};
use crate::eventsub::{subscription_error_status, JoinOutcome};
use crate::token::{AuthFailure, RecoveryError, TokenIdentity};
use crate::types::{ChatRoomInfo, ChatSettings, TimestampStyle};
use crate::{app_settings, SharedBadgeManager, SharedEmoteManager, SharedEventSubManager};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use synth_translate::plugin::TranslationExt;
use tauri::{AppHandle, Emitter, Listener, Manager};

#[derive(Default)]
pub struct ChatRuntime {
    session: Mutex<Option<Arc<ChatEngine>>>,
    translations: Mutex<HashMap<String, tauri::EventId>>,
    tasks: Mutex<Vec<tauri::async_runtime::JoinHandle<()>>>,
}

impl ChatRuntime {
    pub fn current(&self) -> Result<Arc<ChatEngine>, String> {
        self.session
            .lock()
            .unwrap()
            .clone()
            .filter(|e| e.active())
            .ok_or_else(|| "chat engine is not running".into())
    }
    pub fn activate(&self, app: &AppHandle, settings: ChatSettings) -> Arc<ChatEngine> {
        self.stop(app);
        let engine = ChatEngine::new(settings);
        *self.session.lock().unwrap() = Some(engine.clone());
        engine
    }
    pub fn stop(&self, app: &AppHandle) {
        if let Some(cards) = app.try_state::<crate::usercard::UserCardRuntime>() {
            cards.close_all(app);
        }
        if let Some(engine) = self.session.lock().unwrap().take() {
            engine.shutdown();
        }
        for handle in self.tasks.lock().unwrap().drain(..) {
            handle.abort();
        }
        app.state::<crate::network::NetworkRuntime>()
            .recovered(app, "chat.notices.connection");
        app.state::<crate::network::NetworkRuntime>()
            .recovered(app, "chat.notices.gap");
        for (_, id) in self.translations.lock().unwrap().drain() {
            app.unlisten(id);
        }
    }
    pub fn bridge_translation(&self, app: &AppHandle, engine: &Arc<ChatEngine>, login: &str) {
        let mut listeners = self.translations.lock().unwrap();
        if listeners.contains_key(login) || !engine.active() {
            return;
        }
        let weak = Arc::downgrade(engine);
        let channel = login.to_owned();
        let id = app.listen(format!("chat_translation:{login}"), move |event| {
            if let (Some(engine), Ok(update)) =
                (weak.upgrade(), serde_json::from_str(event.payload()))
            {
                engine.translate(&channel, update);
            }
        });
        listeners.insert(login.to_owned(), id);
    }
}

pub async fn resolve_channel(
    app: &AppHandle,
    engine: &Arc<ChatEngine>,
    login: &str,
) -> Result<ChatRoomInfo, String> {
    let cached = engine.state.lock().unwrap().directory.get(login).cloned();
    if let Some(info) = cached {
        let needs_refresh = app
            .state::<tauri_svelte_synced_store::StateSyncer>()
            .snapshot::<crate::types::ChannelCache>("channel_cache")
            .channels
            .get(login)
            .is_none_or(|status| !status.is_joined);
        if needs_refresh {
            if let Some(token) = app
                .state::<crate::token::TokenManager>()
                .active_twitch_token()
                .await
            {
                crate::spawn_joined_channel_cache_refresh(app.clone(), info.clone(), token);
            }
        }
        return Ok(info);
    }
    let token = app
        .state::<crate::token::TokenManager>()
        .active_twitch_token()
        .await
        .ok_or("no active token")?;
    let client = app
        .state::<twitch_api::HelixClient<'static, reqwest::Client>>()
        .inner()
        .clone();
    let channel = client
        .get_channel_from_login(login, &token)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("channel not found: {login}"))?;
    let info = ChatRoomInfo::from(channel);
    let mut state = engine.state.lock().unwrap();
    if !state.active {
        return Err("chat session ended".into());
    }
    state.directory.insert(login.to_owned(), info.clone());
    drop(state);
    app.state::<ChatRuntime>()
        .bridge_translation(app, engine, login);
    crate::spawn_joined_channel_cache_refresh(app.clone(), info.clone(), token);
    Ok(info)
}

#[tauri::command]
#[specta::specta]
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
#[specta::specta]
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
#[specta::specta]
pub fn post_system_message(
    room: ChatRoomInfo,
    input: SystemMessageInput,
    app: AppHandle,
) -> Result<bool, String> {
    app.state::<ChatRuntime>()
        .current()?
        .insert_system(room, input)
}

pub(super) async fn prepare_feed(
    engine: &Arc<ChatEngine>,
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
    let feed = engine.subscribe(FeedScope::Channel(login.clone()));
    if !engine.attach(owner, request, login, feed.id) {
        return Err("subscription canceled".into());
    }
    Ok((info, feed))
}

#[tauri::command]
#[specta::specta]
pub async fn subscribe_chat(
    channel_name: String,
    request: ChatFeedRequest,
    on_event: tauri::ipc::Channel<FeedFrame>,
    window: tauri::WebviewWindow,
    app: AppHandle,
) -> Result<ChatRoomInfo, String> {
    let engine = app.state::<ChatRuntime>().current()?;
    let login = crate::normalize_channel_login(&channel_name);
    let owner = window.label().to_owned();
    let (info, mut feed) = prepare_feed(
        &engine,
        &owner,
        &request,
        login.clone(),
        resolve_channel(&app, &engine, &login),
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

#[tauri::command]
#[specta::specta]
pub async fn subscribe_user_history(
    mut scope: super::store::UserHistoryScope,
    mut target: super::store::UserHistoryTarget,
    request: ChatFeedRequest,
    on_event: tauri::ipc::Channel<FeedFrame>,
    window: tauri::WebviewWindow,
    app: AppHandle,
) -> Result<(), String> {
    let engine = app.state::<ChatRuntime>().current()?;
    target.login = target.login.trim().to_ascii_lowercase();
    target.user_id = target.user_id.filter(|id| !id.trim().is_empty());
    if target.user_id.is_none() && target.login.is_empty() {
        return Err("This user reference is incomplete.".into());
    }
    if let super::store::UserHistoryScope::Channel {
        channel_id,
        channel_login,
    } = &mut scope
    {
        *channel_id = channel_id.trim().to_owned();
        *channel_login = crate::normalize_channel_login(channel_login);
        if channel_id.is_empty() && channel_login.is_empty() {
            return Err("This channel reference is incomplete.".into());
        }
    }
    let owner = window.label().to_owned();
    if !engine.begin_request(&owner, &request) {
        return Err("subscription canceled".into());
    }
    let mut feed = engine.subscribe(FeedScope::User { scope, target });
    if !engine.attach_user_feed(&owner, &request, feed.id) {
        return Err("subscription canceled".into());
    }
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
#[specta::specta]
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
#[specta::specta]
pub fn unsubscribe_chat(request: ChatFeedRequest, window: tauri::WebviewWindow, app: AppHandle) {
    if let Ok(engine) = app.state::<ChatRuntime>().current() {
        engine.detach(window.label(), &request);
    }
}
#[tauri::command]
#[specta::specta]
pub fn get_chat_engine_status(app: AppHandle) -> EngineStatus {
    app.state::<ChatRuntime>()
        .current()
        .map(|e| e.state.lock().unwrap().status.clone())
        .unwrap_or_default()
}

pub async fn run_diagnostics(engine: Arc<ChatEngine>) {
    let mut changed = engine.changed.subscribe();
    let mut timer = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(60),
        Duration::from_secs(60),
    );
    loop {
        tokio::select! {
            _ = timer.tick() => {
                if !engine.active() { break; }
                let metrics = engine.metrics();
                let joined = engine.state.lock().unwrap().status.joined;
                tracing::debug!(joined_channels = joined, channels_with_history = metrics.channels_with_history,
                    retained_messages = metrics.retained_messages, history_limit_per_channel = metrics.history_limit_per_channel,
                    estimated_history_bytes = metrics.estimated_history_bytes, "chat store summary");
            }
            result = changed.changed() => {
                if result.is_err() || !engine.active() { break; }
            }
        }
    }
}

async fn stop_for_admission_auth_failure(
    engine: &ChatEngine,
    error: &str,
    recovery: impl std::future::Future<Output = Result<(), RecoveryError>>,
    clear_auth: impl FnOnce(AuthFailure),
) -> bool {
    if !engine.active() {
        return true;
    }
    if !crate::is_auth_failure_error(error) && !error.contains("AUTH_EXPIRED") {
        return false;
    }
    let result = recovery.await;
    if !engine.active() {
        return true;
    }
    match result {
        Ok(()) => false,
        Err(RecoveryError::SessionChanged) => true,
        Err(RecoveryError::ReauthenticationRequired(failure)) => {
            clear_auth(failure);
            true
        }
        Err(error) => {
            tracing::warn!(operation = "chat_admission_recovery", "{error}");
            false
        }
    }
}

async fn recover_failed_auth(
    app: &AppHandle,
    engine: &ChatEngine,
    identity: &TokenIdentity,
    error: &str,
) -> bool {
    let token_manager = app.state::<crate::token::TokenManager>();
    stop_for_admission_auth_failure(
        engine,
        error,
        async {
            token_manager
                .recover_rejected_token(identity)
                .await
                .map(|_| ())
        },
        |failure| {
            let clear_app = app.clone();
            tauri::async_runtime::spawn(async move {
                crate::clear_auth_if_current_async(&clear_app, true, Some(&failure.identity)).await;
            });
        },
    )
    .await
}

pub(super) fn admission_action(
    engine: &ChatEngine,
    manager: &crate::eventsub::EventSubManager,
    coordinator: &mut AdmissionCoordinator,
    now: Instant,
) -> (Option<AdmissionAction>, usize, usize) {
    let desired: Vec<_> = manager
        .desired_channels_snapshot()
        .into_iter()
        .map(|(login, _)| login)
        .collect();
    let physical = manager.channels_with_subscriptions();
    let complete: HashSet<_> = physical
        .iter()
        .filter(|login| manager.channel_complete(login))
        .cloned()
        .collect();
    let mut state = engine.state.lock().unwrap();
    let mode = state.settings.join_mode;
    let intended = state.membership.intended(mode);
    state
        .failures
        .retain(|login, _| intended.contains(login) || physical.contains(login));
    state.membership.unavailable = state
        .failures
        .iter()
        .filter(|(_, failure)| failure.retry_at > now)
        .map(|(login, _)| login.clone())
        .collect();
    state
        .membership
        .selected
        .retain(|login| complete.contains(login));
    state.refresh_notice_roster();
    let ranked = state.membership.ranked(mode);
    let eligible = ranked.len();
    let pending = ranked
        .iter()
        .take(STEADY_ROOMS)
        .filter(|login| !complete.contains(*login))
        .count();
    let action =
        coordinator.next_action(&state.membership, mode, &desired, &physical, &complete, now);
    (action, eligible, pending)
}

pub(crate) fn start(app: AppHandle, engine: Arc<ChatEngine>, ingress: ChatIngress) {
    let registry_app = app.clone();
    let notice_tasks = super::notices::runtime::start(&app, engine.clone(), ingress);
    let translation_task =
        tauri::async_runtime::spawn(super::translation::run(engine.clone(), app.translation()));
    let metrics_task = tauri::async_runtime::spawn(run_diagnostics(engine.clone()));
    let membership_task = tauri::async_runtime::spawn(async move {
        let manager = app.state::<SharedEventSubManager>().lock().await.clone();
        let badges = app.state::<SharedBadgeManager>().lock().await.clone();
        let emotes = app.state::<SharedEmoteManager>().lock().await.clone();
        let client = app
            .state::<twitch_api::HelixClient<'static, reqwest::Client>>()
            .inner()
            .clone();
        let mut coordinator = AdmissionCoordinator::default();
        let mut hydrated = HashSet::new();
        while engine.active() {
            for (login, reason) in manager.take_room_failures() {
                let mut state = engine.state.lock().unwrap();
                if state
                    .failures
                    .get(&login)
                    .is_none_or(|failure| failure.reason != reason)
                {
                    state.fail_room(&login, reason, Instant::now());
                }
                drop(state);
                coordinator.require_cleanup(&login);
                engine.wake();
            }
            let Some(snapshot) = app
                .state::<crate::token::TokenManager>()
                .active_snapshot()
                .await
            else {
                break;
            };
            if !engine.active() {
                break;
            }
            let token = snapshot.token;
            let (action, _, _) =
                admission_action(&engine, &manager, &mut coordinator, Instant::now());
            match action {
                Some(AdmissionAction::Leave { login, displaced }) => {
                    match manager
                        .clone()
                        .leave_chat(login.clone(), &client, token.clone())
                        .await
                    {
                        Ok(()) => {
                            coordinator.cleanup_succeeded(&login);
                            let still_foreground = {
                                let mut state = engine.state.lock().unwrap();
                                state.membership.selected.remove(&login);
                                if displaced {
                                    state.membership.displaced(&login);
                                }
                                state.refresh_notice_roster();
                                state.membership.foreground.contains(&login)
                            };
                            if !still_foreground {
                                crate::set_channel_cache_joined(&app, &login, false);
                            }
                            engine.wake();
                        }
                        Err(error) => {
                            if recover_failed_auth(
                                &app,
                                &engine,
                                &snapshot.identity,
                                &error.to_string(),
                            )
                            .await
                            {
                                return;
                            }
                            let now = Instant::now();
                            if subscription_error_status::<reqwest::Client>(&error) == Some(429) {
                                coordinator.throttle(now);
                            }
                            coordinator.cleanup_failed(&login, error.to_string(), now);
                        }
                    }
                }
                Some(AdmissionAction::Join(login)) if manager.is_connected() => {
                    let info = engine.state.lock().unwrap().directory.get(&login).cloned();
                    if let Some(info) = info {
                        let settings = app_settings(
                            app.state::<tauri_svelte_synced_store::StateSyncer>()
                                .inner(),
                        );
                        if hydrated.insert(login.clone()) {
                            badges.hydrate_global(&settings.providers).await;
                            badges
                                .hydrate_channel(&info.broadcaster_id, &settings.providers)
                                .await;
                            emotes.preload(
                                &info.broadcaster_id,
                                &settings.emotes,
                                &settings.providers,
                            );
                        }
                        let (current, _, _) =
                            admission_action(&engine, &manager, &mut coordinator, Instant::now());
                        if engine.active()
                            && current == Some(AdmissionAction::Join(login.clone()))
                            && coordinator.acquire_join(Instant::now())
                        {
                            app.state::<ChatRuntime>()
                                .bridge_translation(&app, &engine, &login);
                            match manager
                                .clone()
                                .join_chat(
                                    info.broadcaster_id.clone().into(),
                                    login.clone(),
                                    &client,
                                    token.clone(),
                                )
                                .await
                            {
                                Ok(JoinOutcome::Joined) if manager.channel_complete(&login) => {
                                    let wanted = {
                                        let mut state = engine.state.lock().unwrap();
                                        state.failures.remove(&login);
                                        let wanted = state
                                            .membership
                                            .would_admit(&login, state.settings.join_mode);
                                        if wanted {
                                            state.membership.selected.insert(login.clone());
                                        }
                                        state.refresh_notice_roster();
                                        wanted
                                    };
                                    engine.wake();
                                    if !wanted {
                                        coordinator.require_cleanup(&login);
                                    } else {
                                        crate::set_channel_cache_joined(&app, &login, true);
                                        let channel = Some((login.clone(), info.broadcaster_id));
                                        badges.schedule(&app, &engine, channel.clone()).await;
                                        emotes.schedule(&app, &engine, channel);
                                    }
                                }
                                Ok(_) => {}
                                Err(error) => {
                                    if recover_failed_auth(
                                        &app,
                                        &engine,
                                        &snapshot.identity,
                                        &error.to_string(),
                                    )
                                    .await
                                    {
                                        return;
                                    }
                                    let now = Instant::now();
                                    if subscription_error_status::<reqwest::Client>(&error)
                                        == Some(429)
                                    {
                                        coordinator.throttle(now);
                                    }
                                    engine.state.lock().unwrap().fail_room(
                                        &login,
                                        error.to_string(),
                                        now,
                                    );
                                    engine.wake();
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            let (_, eligible, pending) =
                admission_action(&engine, &manager, &mut coordinator, Instant::now());
            let (status, status_changed) = {
                let mut state = engine.state.lock().unwrap();
                let mut failures: Vec<_> = state
                    .failures
                    .iter()
                    .map(|(login, failure)| format!("{login}: {}", failure.reason))
                    .collect();
                failures.extend(
                    coordinator
                        .cleanup_errors()
                        .map(|(login, failure)| format!("{login}: cleanup: {}", failure.reason)),
                );
                failures.sort();
                let status = EngineStatus {
                    connected: manager.is_connected(),
                    joined: manager.joined_channels().len(),
                    eligible,
                    lingering: state.membership.lingering.len(),
                    pending,
                    limited: eligible.saturating_sub(STEADY_ROOMS),
                    failures,
                };
                let status_changed = state.status != status;
                state.status = status.clone();
                (status, status_changed)
            };
            if status_changed {
                let network = app.state::<crate::network::NetworkRuntime>();
                if status.connected {
                    network.recovered(&app, "chat.connect");
                } else {
                    network.failed(
                        &app,
                        "chat.connect",
                        "Chat",
                        &crate::network::Failure::new("connection", "Reconnecting to chat.", true),
                        false,
                        true,
                        None,
                    );
                }
                let _ = app.emit("chat_engine_status", &status);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    });
    registry_app
        .state::<ChatRuntime>()
        .tasks
        .lock()
        .unwrap()
        .extend([translation_task, metrics_task, membership_task]);
    registry_app
        .state::<ChatRuntime>()
        .tasks
        .lock()
        .unwrap()
        .extend(notice_tasks);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::AuthIssue;

    fn terminal_failure() -> AuthFailure {
        AuthFailure {
            identity: TokenIdentity {
                user_id: "user".into(),
                session: 2,
                generation: 3,
            },
            issue: AuthIssue::permanent("refresh_token_rejected"),
        }
    }

    #[tokio::test]
    async fn admission_access_rejection_recovers_without_stopping_engine() {
        let engine = ChatEngine::new(ChatSettings::default());
        let mut recovered = false;
        let stop = stop_for_admission_auth_failure(
            &engine,
            "AUTH_EXPIRED: subscription rejected with 401",
            async {
                recovered = true;
                Ok(())
            },
            |_| panic!("a recovered access token must not clear auth"),
        )
        .await;
        assert!(recovered);
        assert!(!stop);
        assert!(engine.active());
    }

    #[tokio::test]
    async fn admission_retryable_recovery_preserves_engine_and_auth() {
        let engine = ChatEngine::new(ChatSettings::default());
        let stop = stop_for_admission_auth_failure(
            &engine,
            "401 Unauthorized",
            async { Err(RecoveryError::RetryLater(AuthIssue::retry("network"))) },
            |_| panic!("a transient recovery failure must not clear auth"),
        )
        .await;
        assert!(!stop);
        assert!(engine.active());
    }

    #[tokio::test]
    async fn admission_terminal_recovery_passes_identity_to_guarded_cleanup() {
        let engine = ChatEngine::new(ChatSettings::default());
        let failure = terminal_failure();
        let mut cleared = None;
        let stop = stop_for_admission_auth_failure(
            &engine,
            "401 Unauthorized",
            async { Err(RecoveryError::ReauthenticationRequired(failure.clone())) },
            |failure| cleared = Some(failure),
        )
        .await;
        assert!(stop);
        assert_eq!(cleared, Some(failure));
    }

    #[tokio::test]
    async fn admission_session_change_stops_old_work_without_clearing_auth() {
        let engine = ChatEngine::new(ChatSettings::default());
        let stop = stop_for_admission_auth_failure(
            &engine,
            "401 Unauthorized",
            async { Err(RecoveryError::SessionChanged) },
            |_| panic!("a different session must not be cleared"),
        )
        .await;
        assert!(stop);
    }

    #[tokio::test]
    async fn admission_late_recovery_cannot_clear_replacement_engine() {
        let engine = ChatEngine::new(ChatSettings::default());
        let replacement = ChatEngine::new(ChatSettings::default());
        let stop = stop_for_admission_auth_failure(
            &engine,
            "401 Unauthorized",
            async {
                tokio::task::yield_now().await;
                engine.shutdown();
                Err(RecoveryError::ReauthenticationRequired(terminal_failure()))
            },
            |_| panic!("a stopped engine must not clear the replacement session"),
        )
        .await;
        assert!(stop);
        assert!(replacement.active());
    }

    #[tokio::test]
    async fn admission_room_failure_does_not_attempt_token_recovery() {
        let engine = ChatEngine::new(ChatSettings::default());
        let stop = stop_for_admission_auth_failure(
            &engine,
            "403 subscription missing proper authorization",
            async { panic!("a room failure must not refresh account credentials") },
            |_| panic!("a room failure must not clear auth"),
        )
        .await;
        assert!(!stop);
        assert!(engine.active());
    }
}
