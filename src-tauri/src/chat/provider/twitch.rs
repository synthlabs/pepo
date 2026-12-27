use super::{ChatProvider, ProviderAccount, ProviderTasks};
use crate::chat::ingress::{ChatIngress, IngestOutcome};
use crate::chat::membership::STEADY_ROOMS;
use crate::chat::notifications::MentionRecipient;
use crate::chat::runtime::ChatRuntime;
use crate::chat::users::UserProfile;
use crate::chat::{ChatEngine, ProviderId};
use crate::chat_send::{ChatSendDiagnostics, ChatSendError, SendAttempt};
use crate::emote::usage::EmoteUsageTracker;
use crate::eventsub::{self, EventSubManager};
use crate::network::{self, NetworkRuntime};
use crate::token::{self, TokenManager};
use crate::types::{self, ChannelStatus, ChatRoomInfo, ProviderChannelCache};
use crate::{
    app_settings, clear_auth_for_engine, BadgeManager, EmoteManager, SharedBadgeManager,
    SharedEmoteManager, SharedEventSubManager,
};
use directory::{
    handle_channel_cache_poll_error, persisted_channel_directory, poll_channel_cache,
    resolve_watched_twitch_channel, run_channel_cache_poll_loop_with_wake,
    set_channel_cache_load_state, spawn_joined_channel_cache_refresh,
};
use futures::future::BoxFuture;
use std::sync::Arc;
use tauri::{async_runtime::JoinHandle, AppHandle, Manager};
use tauri_svelte_synced_store::StateSyncer;
use tokio::sync::Mutex;
use tracing::error;
use twitch_api::HelixClient;

pub(in crate::chat) mod admission;
mod directory;
pub(crate) mod moderation;

const TWITCH: ProviderId = ProviderId::TWITCH;

pub(crate) struct TwitchChatProvider;

async fn resolve_twitch_channel(
    app: &AppHandle,
    engine: &Arc<ChatEngine>,
    login: &str,
) -> Result<ChatRoomInfo, String> {
    let cached = engine
        .state
        .lock()
        .unwrap()
        .rooms_for_mut(TWITCH)
        .directory
        .get(login)
        .cloned();
    if let Some(info) = cached {
        let needs_refresh = app
            .state::<ChatRuntime>()
            .directory_for(engine, TWITCH)
            .channels
            .get(login)
            .is_none_or(|status| !status.is_joined);
        if needs_refresh {
            if let Some(token) = app
                .state::<crate::token::TokenManager>()
                .active_twitch_token()
                .await
            {
                spawn_joined_channel_cache_refresh(
                    app.clone(),
                    engine.clone(),
                    info.clone(),
                    token,
                );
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
    state
        .rooms_for_mut(TWITCH)
        .directory
        .insert(login.to_owned(), info.clone());
    drop(state);
    spawn_joined_channel_cache_refresh(app.clone(), engine.clone(), info.clone(), token);
    Ok(info)
}

fn make_eventsub_settings_reader(state_syncer: StateSyncer) -> eventsub::EventSubSettingsReader {
    Arc::new(move || app_settings(&state_syncer).eventsub)
}

async fn start_twitch_session(
    app_handle: AppHandle,
    chat_engine: Arc<ChatEngine>,
    account: &ProviderAccount,
) -> Result<ProviderTasks, String> {
    let mut tasks = ProviderTasks::default();
    let state_syncer = app_handle.state::<StateSyncer>();
    let client = app_handle
        .state::<HelixClient<'static, reqwest::Client>>()
        .inner()
        .clone();
    let token_manager = app_handle.state::<TokenManager>().inner().clone();
    let runtime = app_handle.state::<ChatRuntime>();
    chat_engine.configure_provider_rooms(TWITCH, Some(STEADY_ROOMS));
    let cached_directory = runtime.directory_for(&chat_engine, TWITCH);
    if cached_directory.load_state == types::ChannelCacheLoadState::Idle {
        set_channel_cache_load_state(
            &app_handle,
            &chat_engine,
            types::ChannelCacheLoadState::Loading,
        );
    }
    // Create empty managers - no network calls, just register state so
    // other Tauri commands can access them immediately.
    let eventsub_manager = EventSubManager::new();
    let badge_manager = BadgeManager::empty(token_manager.clone(), app_handle.clone());
    let emote_manager = EmoteManager::empty(
        client.clone(),
        token_manager.clone(),
        app_handle.clone(),
        account.id.clone(),
        EmoteUsageTracker::account_key(TWITCH, &account.id),
        app_handle.state::<EmoteUsageTracker>().inner().clone(),
    );
    {
        let badges = badge_manager.clone();
        let emotes = emote_manager.clone();
        tasks.on_stop(move || {
            badges.clear_ephemeral();
            emotes.clear_ephemeral();
        });
    }

    // Register or update shared state (safe for re-login)
    if !app_handle.manage::<SharedEventSubManager>(Mutex::new(eventsub_manager.clone())) {
        *app_handle.state::<SharedEventSubManager>().lock().await = eventsub_manager.clone();
    }
    if !app_handle.manage::<SharedBadgeManager>(Mutex::new(badge_manager.clone())) {
        *app_handle.state::<SharedBadgeManager>().lock().await = badge_manager.clone();
    }
    if !app_handle.manage::<SharedEmoteManager>(Mutex::new(emote_manager.clone())) {
        *app_handle.state::<SharedEmoteManager>().lock().await = emote_manager.clone();
    }
    {
        let mut state = chat_engine.state.lock().unwrap();
        for (login, channel) in &cached_directory.channels {
            state.rooms_for_mut(TWITCH).directory.insert(
                login.clone(),
                types::ChatRoomInfo {
                    broadcaster_id: channel.broadcaster_id.clone(),
                    broadcaster_login: login.clone(),
                    broadcaster_name: channel.display_name.clone(),
                },
            );
        }
    }
    {
        let app = app_handle.clone();
        app_handle
            .state::<NetworkRuntime>()
            .enqueue(network::MetadataJob {
                key: "twitch:profile".into(),
                provider: "twitch".into(),
                feature: "Profile picture".into(),
                cached: account.has_profile_image(),
                priority: network::metadata_priority(&chat_engine, None),
                run: Arc::new(move || {
                    let app = app.clone();
                    Box::pin(async move {
                        let manager = app.state::<TokenManager>();
                        let token = manager.active_twitch_token().await.ok_or_else(|| {
                            network::Failure::new(
                                "authentication",
                                "Waiting for Twitch authentication.",
                                true,
                            )
                        })?;
                        let client = app.state::<HelixClient<'static, reqwest::Client>>();
                        if let Some(user) = client
                            .get_user_from_id(&token.user_id, &token)
                            .await
                            .map_err(network::Failure::helix)?
                        {
                            manager
                                .update_profile_image(
                                    token.user_id.as_str(),
                                    user.profile_image_url.unwrap_or_default(),
                                )
                                .await
                                .map_err(|_| {
                                    network::Failure::new(
                                        "persistence",
                                        "Could not save the profile picture.",
                                        false,
                                    )
                                })?;
                        }
                        Ok(())
                    })
                }),
            });
    }
    badge_manager.schedule(&app_handle, &chat_engine, None);
    emote_manager.schedule(&app_handle, &chat_engine, None);

    let chat_ingress = ChatIngress::new(
        &chat_engine,
        TWITCH,
        eventsub::ingress::TwitchIngressContext {
            settings: state_syncer.inner().clone(),
            manager: eventsub_manager.clone(),
            badges: badge_manager,
            emotes: emote_manager,
            recipient: MentionRecipient {
                user_id: account.id.clone(),
                login: account.login.clone(),
            },
        },
    );

    // EventSub connection + message processing thread
    {
        let eventsub_manager = eventsub_manager.clone();
        let client = client.clone();
        let token_manager = token_manager.clone();
        let app_ref = app_handle.clone();
        let chat_engine_ref = chat_engine.clone();
        let ingress = chat_ingress.clone();
        let eventsub_settings_reader = make_eventsub_settings_reader(state_syncer.inner().clone());

        let eventsub_runtime =
            match eventsub_manager
                .clone()
                .start(client, token_manager, eventsub_settings_reader)
            {
                Ok(runtime) => runtime,
                Err(e) => {
                    error!("failed to start eventsub: {}", e);
                    return Err("failed to start eventsub".to_string());
                }
            };
        let eventsub::EventSubRuntime { events, handles } = eventsub_runtime;

        tasks.extend(handles);

        std::thread::spawn(move || {
            for msg in events {
                if !chat_engine_ref.active() {
                    break;
                }
                match msg {
                    eventsub::EventSubMessage::AuthFailed(failure) => {
                        tauri::async_runtime::block_on(clear_auth_for_engine(
                            &app_ref,
                            Some(&failure.identity),
                            Some(&chat_engine_ref),
                        ));
                        break;
                    }
                    eventsub::EventSubMessage::DetailedModerationRevoked {
                        broadcaster_id,
                        status,
                    } => {
                        chat_engine_ref.report_channel_moderation_loss(
                            TWITCH,
                            &broadcaster_id,
                            status,
                        );
                        chat_engine_ref.request_moderation_refresh();
                    }
                    eventsub::EventSubMessage::Chat(event) => {
                        let outcome = ingress.submit(event);
                        if let IngestOutcome::Accepted(Some(alert)) = outcome {
                            if chat_engine_ref.active() {
                                alert.show(&app_ref, &chat_engine_ref);
                            }
                        }
                    }
                }
            }
        });
    }

    tasks.extend(crate::chat::notices::runtime::start(
        &app_handle,
        chat_engine.clone(),
        TWITCH,
        chat_ingress,
    ));
    {
        let app = app_handle.clone();
        let engine = Arc::downgrade(&chat_engine);
        let validation = tauri::async_runtime::spawn(async move {
            let mut attempt = 0;
            while engine.upgrade().is_some_and(|engine| engine.active()) {
                let manager = app.state::<TokenManager>();
                let network = app.state::<NetworkRuntime>();
                match manager.validate_startup().await {
                    Ok(()) => {
                        network.recovered(&app, "auth.validate");
                        break;
                    }
                    Err(token::RecoveryError::ReauthenticationRequired(failure)) => {
                        if let Some(engine) = engine.upgrade() {
                            clear_auth_for_engine(&app, Some(&failure.identity), Some(&engine))
                                .await;
                        }
                        break;
                    }
                    Err(token::RecoveryError::SessionChanged) => break,
                    Err(_) => {
                        attempt += 1;
                        let delay = app_settings(app.state::<StateSyncer>().inner())
                            .network
                            .retry_delay(attempt);
                        network.failed(
                            &app,
                            "auth.validate",
                            "Twitch authentication",
                            &network::Failure::new(
                                "connection",
                                "Waiting to confirm your saved Twitch session.",
                                true,
                            ),
                            true,
                            true,
                            Some(delay),
                        );
                        tokio::time::sleep(delay).await;
                    }
                }
            }
        });
        tasks.extend([validation]);
    }

    let moderation_app = app_handle.clone();
    let moderation_engine = chat_engine.clone();
    let moderation_account = account.id.clone();
    let moderation_wake = chat_engine.moderation_refresh_wake();
    tasks.extend([tauri::async_runtime::spawn(
        moderation::run_twitch_moderation_coordinator(
            moderation_app,
            moderation_engine,
            moderation_account,
            moderation_wake,
        ),
    )]);

    let poll_app = app_handle.clone();
    tasks.extend([tauri::async_runtime::spawn(async move {
        run_channel_cache_poll_loop_with_wake(
            || app_settings(poll_app.state::<StateSyncer>().inner()).channel_cache,
            || poll_channel_cache(&poll_app, &chat_engine),
            |context, error, can_retry_immediately| {
                handle_channel_cache_poll_error(
                    &poll_app,
                    &chat_engine,
                    context,
                    error,
                    can_retry_immediately,
                )
            },
            Some(poll_app.state::<NetworkRuntime>().channels_retry.clone()),
        )
        .await;
    })]);
    Ok(tasks)
}

impl ChatProvider for TwitchChatProvider {
    fn id(&self) -> ProviderId {
        TWITCH
    }

    fn persist_directory(&self, snapshot: &ProviderChannelCache) -> Option<ProviderChannelCache> {
        Some(persisted_channel_directory(snapshot))
    }

    fn persist_history(&self) -> bool {
        true
    }

    fn resolve_channel<'a>(
        &self,
        app: &'a AppHandle,
        engine: &'a Arc<ChatEngine>,
        login: &'a str,
    ) -> BoxFuture<'a, Result<ChatRoomInfo, String>> {
        Box::pin(resolve_twitch_channel(app, engine, login))
    }

    fn resolve_watched_channel<'a>(
        &self,
        app: &'a AppHandle,
        engine: &'a Arc<ChatEngine>,
        login: &'a str,
    ) -> BoxFuture<'a, Result<ChannelStatus, String>> {
        Box::pin(resolve_watched_twitch_channel(
            app.clone(),
            engine.clone(),
            login.to_owned(),
        ))
    }

    fn send_chat_message<'a>(
        &self,
        app: &'a AppHandle,
        engine: &'a ChatEngine,
        broadcaster_id: &'a str,
        message: &'a str,
        diagnostics: Option<ChatSendDiagnostics>,
    ) -> BoxFuture<'a, Result<(), ChatSendError>> {
        Box::pin(async move {
            let attempt = SendAttempt::new(broadcaster_id, message, diagnostics);
            let client = app.state::<HelixClient<'static, reqwest::Client>>();
            let token_manager = app.state::<TokenManager>();

            let snapshot = token_manager
                .active_snapshot()
                .await
                .filter(|_| engine.active())
                .ok_or_else(|| attempt.missing_token())?;
            let retry_enabled = || {
                let state = engine.state.lock().unwrap();
                state.active && state.settings.retry_rejected_sends
            };
            let retry_token = retry_enabled().then_some(async {
                let current = token_manager.active_snapshot().await?;
                (retry_enabled()
                    && current.identity.user_id == snapshot.identity.user_id
                    && current.identity.session == snapshot.identity.session)
                    .then_some(current.token)
            });
            let result = attempt
                .send_with_duplicate_lookup(
                    client.get_client(),
                    &snapshot.token,
                    retry_token,
                    |sender_id| {
                        engine.duplicate_retry_after_ms(TWITCH, broadcaster_id, sender_id, message)
                    },
                )
                .await;
            if result.is_ok() {
                engine.record_sent_message(
                    TWITCH,
                    broadcaster_id,
                    snapshot.identity.user_id.as_str(),
                    message,
                );
                if let Some(emote_manager_state) = app.try_state::<SharedEmoteManager>() {
                    let emote_manager = emote_manager_state.lock().await.clone();
                    let settings = app_settings(app.state::<StateSyncer>().inner());
                    emote_manager.record_sent_message_emotes(
                        broadcaster_id,
                        message,
                        &settings.emotes,
                    );
                }
            }
            result
        })
    }

    fn fetch_user_profile<'a>(
        &self,
        app: &'a AppHandle,
        id: Option<&'a str>,
        login: &'a str,
    ) -> BoxFuture<'a, Result<Option<UserProfile>, String>> {
        Box::pin(fetch_twitch_profile(app, id, login))
    }

    fn valid_user_login(&self, login: &str) -> bool {
        !login.is_empty()
            && login.len() <= 25
            && login
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    }

    fn user_profile_url(&self, login: &str) -> Option<String> {
        self.valid_user_login(login)
            .then(|| format!("https://www.twitch.tv/{login}"))
    }

    fn start_session<'a>(
        &self,
        app: &'a AppHandle,
        engine: &'a Arc<ChatEngine>,
        account: &'a ProviderAccount,
    ) -> BoxFuture<'a, Result<ProviderTasks, String>> {
        Box::pin(start_twitch_session(app.clone(), engine.clone(), account))
    }

    fn reconcile_rooms(&self, app: AppHandle, engine: Arc<ChatEngine>) -> JoinHandle<()> {
        admission::reconcile(app, engine)
    }

    fn refresh_moderation_capabilities<'a>(
        &self,
        _app: &'a AppHandle,
        engine: &'a Arc<ChatEngine>,
    ) -> BoxFuture<'a, Result<(), String>> {
        engine.request_moderation_refresh();
        Box::pin(std::future::ready(Ok(())))
    }

    fn stop_session(&self, app: &AppHandle) {
        let network = app.state::<NetworkRuntime>();
        network.recovered(app, "chat.notices.connection");
        network.recovered(app, "chat.notices.gap");
    }
}

async fn fetch_twitch_profile(
    app: &AppHandle,
    id: Option<&str>,
    login: &str,
) -> Result<Option<UserProfile>, String> {
    let _request = app
        .state::<NetworkRuntime>()
        .request_guard(app, "twitch")
        .await;
    let manager = app.state::<TokenManager>();
    let snapshot = manager
        .active_snapshot()
        .await
        .ok_or("Sign in again to load this profile.")?;
    let snapshot = manager
        .ready_token_for_session(&snapshot.identity)
        .await
        .map_err(|_| "Could not authenticate with Twitch. Try again.".to_string())?;
    let client = app.state::<twitch_api::HelixClient<'static, reqwest::Client>>();
    let result = if let Some(id) = id {
        client.get_user_from_id(id, &snapshot.token).await
    } else {
        client.get_user_from_login(login, &snapshot.token).await
    };
    result
        .map(|user| user.map(UserProfile::from))
        .map_err(|error| {
            let failure = crate::network::Failure::helix(error);
            tracing::warn!(category = failure.category, "user profile lookup failed");
            "Could not load this profile from Twitch. Try again.".into()
        })
}
