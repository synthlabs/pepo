use eventsub::EventSubManager;
#[cfg(debug_assertions)]
use specta_typescript::Typescript;
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri::{WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_store::StoreExt;
use tauri_specta::collect_commands;
use tauri_svelte_synced_store::{StateSyncer, StateSyncerConfig};
use token::TokenManager;
use tokio::sync::Mutex;
use tracing::{debug, error, info, warn};
use twitch_api::HelixClient;

use crate::badgemanager::BadgeManager;
use crate::emote::usage::EmoteUsageTracker;
use crate::emotemanager::EmoteManager;
use crate::types::{AppSettings, AuthState, ChannelCache};

mod auth_permissions;
mod badgemanager;
mod badgepersist;
mod cache_db;
pub mod chat;
pub mod chat_history_db;
use chat::runtime::{
    acknowledge_chat, clear_all_chat_history, clear_channel_chat_history, format_chat_timestamps,
    get_chat_engine_status, get_chat_feed_context, get_chat_history_stats,
    load_older_channel_history, load_older_user_history, post_system_message, subscribe_chat,
    subscribe_user_history, unsubscribe_chat, ChatRuntime,
};
mod chat_send;
mod desktop_notifications;
use desktop_notifications::DesktopNotifications;
mod emote;
mod emotemanager;
mod eventsub;
pub(crate) mod intern;
mod internal;
mod logging;
#[cfg(feature = "memory-diagnostics")]
mod memory_diagnostics;
mod message;
#[cfg(any(debug_assertions, test))]
pub(crate) mod mock_gen;
mod network;
use network::{
    begin_background_request, end_background_request, get_network_status, retry_network_operation,
    NetworkRuntime,
};
#[cfg(target_os = "linux")]
mod platform;
mod token;
mod types;
mod usercard;
mod window_chrome;
use usercard::{
    get_user_card_state, open_user_card, ready_user_card, refresh_user_card, resize_user_card,
    set_user_card_pinned, UserCardRuntime,
};

type SharedEventSubManager = Mutex<EventSubManager>;
pub(crate) type SharedBadgeManager = Mutex<BadgeManager>;
pub(crate) type SharedEmoteManager = Mutex<EmoteManager>;

pub(crate) const MAIN_WINDOW_LABEL: &str = "main";
pub(crate) const CHAT_HISTORY_PERSISTENCE_INCIDENT_OP: &str = "chat.history.persistence";
const APP_SETTINGS_KEY: &str = "app_settings";
const MAIN_WINDOW_DEFAULT_WIDTH: f64 = 1140.0;
const MAIN_WINDOW_DEFAULT_HEIGHT: f64 = 680.0;
const MAIN_WINDOW_MIN_WIDTH: f64 = 360.0;
const MAIN_WINDOW_MIN_HEIGHT: f64 = 480.0;

fn main_window_builder<'a, R: tauri::Runtime, M: Manager<R>>(
    manager: &'a M,
    title: impl Into<String>,
) -> WebviewWindowBuilder<'a, R, M> {
    let builder = WebviewWindowBuilder::new(manager, MAIN_WINDOW_LABEL, WebviewUrl::default())
        .title(title)
        .inner_size(MAIN_WINDOW_DEFAULT_WIDTH, MAIN_WINDOW_DEFAULT_HEIGHT)
        .min_inner_size(MAIN_WINDOW_MIN_WIDTH, MAIN_WINDOW_MIN_HEIGHT)
        .visible(false);

    window_chrome::configure(builder)
}

#[tauri::command]
fn update_state(
    state: tauri_svelte_synced_store::StateUpdate,
    app_handle: AppHandle,
    state_syncer: State<'_, StateSyncer>,
) -> Result<tauri_svelte_synced_store::UpdateOutcome, tauri_svelte_synced_store::SyncError> {
    let is_app_settings = state.name == APP_SETTINGS_KEY;
    let outcome = state_syncer.update_from_frontend(state)?;
    if is_app_settings
        && matches!(
            outcome,
            tauri_svelte_synced_store::UpdateOutcome::Synced { .. }
        )
    {
        let settings = app_settings(&state_syncer);
        app_handle.state::<DesktopNotifications>().update(
            settings.notifications.desktop_enabled,
            settings.notifications.sound_enabled,
        );
        let user_card_chrome = settings.chat.user_card_chrome;
        if let Some(writer) = app_handle.try_state::<chat_history_db::ChatHistoryWriter>() {
            let was_enabled = writer.set_enabled(settings.chat.history_persistence_enabled);
            if was_enabled && !settings.chat.history_persistence_enabled {
                let writer = writer.inner().clone();
                tauri::async_runtime::spawn(async move {
                    writer.flush().await;
                });
            }
        }
        if let Some(chat_runtime) = app_handle.try_state::<ChatRuntime>() {
            if let Ok(engine) = chat_runtime.current() {
                engine.configure_notifications(settings.notifications.clone());
                engine.configure_translation(settings.translation);
                engine.configure(settings.chat);
            }
            chat_runtime.sync_watched_channels(&app_handle, &settings.notifications);
        }
        if let Some(cards) = app_handle.try_state::<UserCardRuntime>() {
            cards.sync_settings(&app_handle, user_card_chrome);
        }
        sync_emote_usage_tracking(&app_handle, settings.emotes.track_usage);
    }
    Ok(outcome)
}

fn sync_emote_usage_tracking<R: tauri::Runtime>(app_handle: &AppHandle<R>, track_usage: bool) {
    if !track_usage {
        if let Some(usage) = app_handle.try_state::<EmoteUsageTracker>() {
            if let Err(err) = usage.clear_all() {
                warn!(
                    error = %err,
                    "failed to clear emote usage data after disabling tracking"
                );
            }
        }
    }
}

fn app_settings(state_syncer: &StateSyncer) -> AppSettings {
    state_syncer
        .snapshot::<AppSettings>(APP_SETTINGS_KEY)
        .normalized()
}

fn hydrate_app_settings<R: tauri::Runtime>(
    app: &impl StoreExt<R>,
    state_syncer: &StateSyncer<R>,
    sync_filename: &str,
) -> AppSettings {
    let raw_settings = match app.store(sync_filename) {
        Ok(store) => store
            .get(APP_SETTINGS_KEY)
            .unwrap_or(serde_json::Value::Null),
        Err(err) => {
            warn!(
                key = APP_SETTINGS_KEY,
                error = %err,
                "failed to open disk store for app settings; using defaults"
            );
            serde_json::Value::Null
        }
    };
    let (settings, migrated_settings) = types::migrate_app_settings(raw_settings);
    if migrated_settings {
        info!("migrated legacy app settings into notifications");
    }
    state_syncer.set(APP_SETTINGS_KEY, settings.clone());
    settings
}

fn normalize_channel_login(login: &str) -> String {
    login.trim().to_lowercase()
}

fn unix_timestamp_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(debug_assertions)]
fn repo_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri has no parent directory")
        .to_path_buf()
}

#[cfg(debug_assertions)]
pub fn export_bindings(
    builder: &tauri_specta::Builder<tauri::Wry>,
    path: impl AsRef<std::path::Path>,
) {
    struct RequiredIpcFields(Typescript);

    impl tauri_specta::LanguageExt for RequiredIpcFields {
        type Error = <Typescript as tauri_specta::LanguageExt>::Error;

        fn export(
            self,
            cfg: &tauri_specta::BuilderConfiguration,
            path: &std::path::Path,
        ) -> Result<(), Self::Error> {
            let mut cfg = cfg.clone();
            // Container-level #[serde(default)] supports reading partial disk stores;
            // serialized IPC payloads always include every field.
            cfg.types.for_each_named_mut(|ndt| {
                if let Some(specta::datatype::DataType::Struct(strct)) = ndt.ty.as_mut() {
                    strct.attributes.remove("serde:container:default");
                    if let specta::datatype::Fields::Named(fields) = &mut strct.fields {
                        for (_, field) in &mut fields.fields {
                            field.attributes.remove("specta:nullable");
                        }
                    }
                }
            });
            self.0.export(&cfg, path)
        }
    }

    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("Failed to create bindings output directory");
    }

    builder
        .export(
            RequiredIpcFields(Typescript::default().header("/* eslint-disable */")),
            path,
        )
        .expect("Failed to export typescript bindings");

    let raw = std::fs::read_to_string(path).expect("Failed to read exported bindings");
    let cleaned = raw
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    if cleaned != raw {
        std::fs::write(path, cleaned).expect("Failed to normalize exported bindings");
    }
}

pub fn specta_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
        .dangerously_cast_bigints_to_number()
        .disable_serde_phases()
        .typ::<types::UserToken>()
        .typ::<types::ChannelMessage>()
        .typ::<types::ChannelMessageTranslation>()
        .typ::<types::ChannelMessageTranslationUpdate>()
        .typ::<types::AuthState>()
        .typ::<types::AuthPhase>()
        .typ::<types::LoginOutcome>()
        .typ::<auth_permissions::AuthPermissionsState>()
        .typ::<auth_permissions::ScopeSyncStatus>()
        .typ::<auth_permissions::TokenUpgradeState>()
        .typ::<chat::moderation::ChannelModerationRole>()
        .typ::<chat::moderation::ModerationRoleSource>()
        .typ::<chat::moderation::ModeratedChannelsSyncStatus>()
        .typ::<chat::moderation::ModerationScopeGrants>()
        .typ::<chat::moderation::DetailedModerationAuthState>()
        .typ::<chat::moderation::ChannelModerationCapabilities>()
        .typ::<chat::moderation::ProviderModerationState>()
        .typ::<chat::moderation::ModerationCapabilitiesState>()
        .typ::<types::ChannelCache>()
        .typ::<types::ChannelCacheLoadState>()
        .typ::<chat::runtime::ProviderEngineStatus>()
        .typ::<types::ChannelStatus>()
        .typ::<types::AppSettings>()
        .typ::<chat::users::UserState>()
        .typ::<chat::users::SyncedUserState>()
        .typ::<chat::notifications::SessionMentionNotification>()
        .typ::<chat::notifications::SessionGoLiveNotification>()
        .typ::<chat::notifications::SessionNotification>()
        .typ::<chat::notifications::SessionNotificationsState>()
        .commands(collect_commands![
            subscribe_chat,
            subscribe_user_history,
            load_older_channel_history,
            load_older_user_history,
            get_chat_history_stats,
            clear_channel_chat_history,
            clear_all_chat_history,
            post_system_message,
            unsubscribe_chat,
            chat::runtime::set_live_chat_visibility,
            acknowledge_chat,
            format_chat_timestamps,
            get_chat_engine_status,
            get_chat_feed_context,
            login,
            cancel_login,
            logout,
            auth_permissions::start_token_upgrade,
            auth_permissions::cancel_token_upgrade,
            auth_permissions::restart_token_upgrade,
            auth_permissions::confirm_token_upgrade_account_switch,
            auth_permissions::dismiss_token_upgrade,
            chat::runtime::get_channel_moderation_capabilities,
            chat::runtime::refresh_moderation_capabilities,
            send_chat_message,
            tauri_svelte_synced_store::commands::subscribe_state,
            tauri_svelte_synced_store::commands::unsubscribe_state,
            tauri_svelte_synced_store::commands::snapshot_state,
            tauri_svelte_synced_store::commands::subscribe_map,
            tauri_svelte_synced_store::commands::unsubscribe_map,
            tauri_svelte_synced_store::commands::watch_map_keys,
            tauri_svelte_synced_store::commands::unwatch_map_keys,
            update_state,
            desktop_notifications::desktop_notification_permission,
            desktop_notifications::open_desktop_notification_settings,
            desktop_notifications::take_pending_notification_channel,
            mark_session_notifications_read,
            clear_session_notifications,
            resolve_go_live_channel,
            search_emotes,
            reset_emote_usage,
            chat::runtime::search_mention_users,
            get_network_status,
            begin_background_request,
            end_background_request,
            retry_network_operation,
            open_user_card,
            get_user_card_state,
            ready_user_card,
            resize_user_card,
            set_user_card_pinned,
            refresh_user_card,
            prepare_for_update_exit,
            relaunch_after_update,
        ])
        .events(tauri_specta::collect_events![])
}

#[tauri::command]
fn mark_session_notifications_read(
    up_to_sequence: u64,
    runtime: State<'_, ChatRuntime>,
) -> Result<(), String> {
    runtime.mark_session_notifications_read(up_to_sequence);
    Ok(())
}

#[tauri::command]
fn clear_session_notifications(runtime: State<'_, ChatRuntime>) -> Result<(), String> {
    runtime.clear_session_notifications();
    Ok(())
}

#[tauri::command]
async fn resolve_go_live_channel(
    provider: String,
    login: String,
    app: AppHandle,
) -> Result<types::ChannelStatus, String> {
    let (engine, provider) = app.state::<ChatRuntime>().provider(&provider)?;
    provider
        .resolve_watched_channel(&app, &engine, &login)
        .await
}

#[tauri::command]
async fn send_chat_message(
    provider: String,
    broadcaster_id: String,
    message: String,
    diagnostics: Option<chat_send::ChatSendDiagnostics>,
    app: AppHandle,
) -> Result<(), chat_send::ChatSendError> {
    let (engine, provider) = app
        .state::<ChatRuntime>()
        .provider(&provider)
        .map_err(|error| {
            chat_send::ChatSendError::unavailable_provider(error, diagnostics.as_ref())
        })?;
    provider
        .send_chat_message(&app, &engine, &broadcaster_id, &message, diagnostics)
        .await
}

#[tauri::command]
async fn search_emotes(
    query: String,
    broadcaster_id: String,
    limit: Option<usize>,
    emote_manager_ref: State<'_, SharedEmoteManager>,
    state_syncer: State<'_, StateSyncer>,
) -> Result<Vec<Arc<emote::Emote>>, String> {
    let emote_manager = emote_manager_ref.lock().await.clone();
    let settings = app_settings(state_syncer.inner());
    Ok(emote_manager.search_emotes(
        &query,
        &broadcaster_id,
        limit.unwrap_or(settings.emotes.autocomplete_result_limit),
        &settings.emotes,
    ))
}

#[tauri::command]
async fn reset_emote_usage(
    state_syncer: State<'_, StateSyncer>,
    usage_tracker: State<'_, EmoteUsageTracker>,
) -> Result<(), String> {
    let auth = state_syncer.snapshot::<AuthState>("auth_state");
    let Some(token) = auth.token else {
        return Err("Sign in to reset emote usage history.".to_owned());
    };
    let account_key = EmoteUsageTracker::account_key(chat::ProviderId::TWITCH, &token.user_id);
    usage_tracker.reset_account(&account_key)
}

fn is_auth_failure_error(error: &str) -> bool {
    let lower = error.to_lowercase();
    lower.contains("401") || lower.contains("unauthorized") || lower.contains("invalid oauth token")
}

fn sanitize_hydrated_auth_state(auth_state: AuthState) -> AuthState {
    match auth_state.phase {
        types::AuthPhase::Authorized => AuthState {
            phase: types::AuthPhase::Authorized,
            device_code: String::new(),
            verification_uri: String::new(),
            token: auth_state.token,
        },
        types::AuthPhase::Unauthorized
        | types::AuthPhase::WaitingForDeviceCode
        | types::AuthPhase::ShowingDeviceCode
        | types::AuthPhase::WaitingForAuth
        | types::AuthPhase::FailedAuth => AuthState::default(),
    }
}

fn reset_pending_auth_state(state_syncer: &StateSyncer) -> bool {
    let current = state_syncer.snapshot::<AuthState>("auth_state");
    if matches!(
        current.phase,
        types::AuthPhase::WaitingForDeviceCode
            | types::AuthPhase::ShowingDeviceCode
            | types::AuthPhase::WaitingForAuth
    ) {
        state_syncer.update::<AuthState>("auth_state", AuthState::default(), true);
        true
    } else {
        false
    }
}

#[tauri::command]
async fn cancel_login(
    state_syncer: State<'_, StateSyncer>,
    token_manager: State<'_, TokenManager>,
) -> Result<(), String> {
    let cancelled = token_manager.cancel_device_login().await;
    let reset = if token_manager.active_snapshot().await.is_none() {
        reset_pending_auth_state(state_syncer.inner())
    } else {
        false
    };
    info!(cancelled, reset, "cancel_login");
    Ok(())
}

#[tauri::command]
async fn login(
    app_handle: AppHandle,
    state_syncer: State<'_, StateSyncer>,
    client: State<'_, HelixClient<'static, reqwest::Client>>,
    token_manager: State<'_, TokenManager>,
    quick: bool,
) -> Result<types::LoginOutcome, String> {
    let client = client.inner();
    let token_manager = token_manager.inner().clone();
    info!(quick, "login");

    let auth_state_snapshot = state_syncer.snapshot::<AuthState>("auth_state");
    token_manager
        .ensure_loaded(auth_state_snapshot.token.clone())
        .await?;

    if clear_stale_authorized_auth_if_needed(&app_handle, &token_manager, &auth_state_snapshot)
        .await
        && quick
    {
        return Err("no valid token".to_string());
    }

    let user_token: types::UserToken = if token_manager.active_snapshot().await.is_some() {
        debug!("using saved token while validation runs in the background");
        token_manager
            .active_public_token()
            .await
            .ok_or_else(|| "no active token".to_owned())?
    } else if quick {
        return Err("no valid token".to_string());
    } else {
        let mut session = token_manager.begin_device_login().await;
        if session.is_active().await {
            state_syncer.update::<AuthState>(
                "auth_state",
                AuthState {
                    phase: types::AuthPhase::WaitingForDeviceCode,
                    device_code: String::new(),
                    verification_uri: String::new(),
                    token: None,
                },
                true,
            );
        }

        let device_code = match session.start(client).await {
            Ok(token::DeviceLoginStep::Ready(device_code)) => device_code,
            Ok(token::DeviceLoginStep::Cancelled) => {
                session.release().await;
                return Ok(types::LoginOutcome::Cancelled);
            }
            Err(err) => {
                if session.release().await {
                    reset_pending_auth_state(state_syncer.inner());
                }
                return Err(err);
            }
        };

        if !session.is_active().await {
            return Ok(types::LoginOutcome::Cancelled);
        }

        state_syncer.update::<AuthState>(
            "auth_state",
            AuthState {
                phase: types::AuthPhase::ShowingDeviceCode,
                device_code: device_code.user_code.clone(),
                verification_uri: device_code.verification_uri.clone(),
                token: None,
            },
            true,
        );

        debug!("pausing to show verification code");
        let activation_delay = app_settings(state_syncer.inner())
            .auth
            .login_activation_delay();
        if matches!(
            session.wait_delay(activation_delay).await,
            token::DeviceLoginStep::Cancelled
        ) {
            session.release().await;
            return Ok(types::LoginOutcome::Cancelled);
        }

        if !session.is_active().await {
            return Ok(types::LoginOutcome::Cancelled);
        }

        info!("login {}", device_code.verification_uri);
        if let Err(err) = app_handle
            .opener()
            .open_url(device_code.verification_uri.clone(), None::<&str>)
        {
            warn!("could not open browser for Twitch activation: {}", err);
        }

        if !session.is_active().await {
            return Ok(types::LoginOutcome::Cancelled);
        }

        state_syncer.update::<AuthState>(
            "auth_state",
            AuthState {
                phase: types::AuthPhase::WaitingForAuth,
                device_code: device_code.user_code.clone(),
                verification_uri: device_code.verification_uri.clone(),
                token: None,
            },
            true,
        );

        let twitch_token = match session.wait_for_token(client).await {
            Ok(token::DeviceLoginStep::Ready(token)) => token,
            Ok(token::DeviceLoginStep::Cancelled) => {
                session.release().await;
                return Ok(types::LoginOutcome::Cancelled);
            }
            Err(err) => {
                if session.release().await {
                    reset_pending_auth_state(state_syncer.inner());
                }
                return Err(err);
            }
        };

        match token_manager
            .complete_device_login(session, twitch_token)
            .await?
        {
            token::DeviceLoginStep::Ready(public_token) => public_token,
            token::DeviceLoginStep::Cancelled => return Ok(types::LoginOutcome::Cancelled),
        }
    };

    let identity = token_manager
        .active_snapshot()
        .await
        .filter(|snapshot| snapshot.identity.user_id == user_token.user_id)
        .ok_or("chat session ended")?
        .identity;
    app_handle
        .state::<NetworkRuntime>()
        .start(app_handle.clone());
    let engine = app_handle
        .state::<ChatRuntime>()
        .activate_default(&app_handle, app_settings(state_syncer.inner()), &user_token)
        .await?;
    let Some(session) = token_manager.guard_active_session(&identity).await else {
        app_handle
            .state::<ChatRuntime>()
            .stop_if_current(&app_handle, &engine);
        return Err("chat session ended".into());
    };
    if !engine.active() {
        return Err("chat session ended".into());
    }
    let user_token = session.active_public_token().ok_or("chat session ended")?;
    state_syncer.update::<AuthState>(
        "auth_state",
        AuthState {
            phase: types::AuthPhase::Authorized,
            device_code: String::new(),
            verification_uri: String::new(),
            token: Some(user_token.clone()),
        },
        true,
    );

    info!("login returned");
    Ok(types::LoginOutcome::Authorized { token: user_token })
}

async fn clear_auth_async(app_handle: &AppHandle) {
    clear_auth_if_current_async(app_handle, None).await;
}

async fn clear_auth_if_current_async(
    app_handle: &AppHandle,
    identity: Option<&token::TokenIdentity>,
) -> bool {
    clear_auth_for_engine(app_handle, identity, None).await
}

async fn clear_auth_for_engine(
    app_handle: &AppHandle,
    identity: Option<&token::TokenIdentity>,
    engine: Option<&chat::ChatEngine>,
) -> bool {
    let token_manager = app_handle.state::<TokenManager>();
    let Some(mut session) = token_manager.guard_session(identity).await else {
        return false;
    };
    let runtime = app_handle.state::<ChatRuntime>();
    if let Some(engine) = engine {
        if !runtime.stop_if_current(app_handle, engine) {
            return false;
        }
    } else {
        runtime.stop(app_handle);
    }
    if let Some(desktop) = app_handle.try_state::<DesktopNotifications>() {
        desktop.clear_pending_channel();
    }
    if let Some(upgrade) = app_handle.try_state::<auth_permissions::TokenUpgradeRuntime>() {
        upgrade.on_auth_cleared(app_handle).await;
    }
    app_handle.state::<NetworkRuntime>().reset(app_handle);
    let state_syncer = app_handle.state::<StateSyncer>();

    if let Err(err) = session.remove_active_token() {
        error!("failed to remove active token while clearing auth: {}", err);
    }

    state_syncer.update::<AuthState>("auth_state", AuthState::default(), true);

    if let Ok(store) = app_handle.store("account.json") {
        store.delete("token");
    }
    true
}

fn persist_authorized_token(state_syncer: &StateSyncer, token: types::UserToken) {
    state_syncer.update::<AuthState>(
        "auth_state",
        AuthState {
            phase: types::AuthPhase::Authorized,
            device_code: String::new(),
            verification_uri: String::new(),
            token: Some(token.clone()),
        },
        true,
    );
    info!(
        login = %token.login,
        user_id = %token.user_id,
        expires_in = token.expires_in,
        "active token persisted to auth_state"
    );
}

fn is_stale_authorized_auth(auth_state: &AuthState, has_active_runtime_token: bool) -> bool {
    matches!(auth_state.phase, types::AuthPhase::Authorized) && !has_active_runtime_token
}

async fn clear_stale_authorized_auth_if_needed(
    app_handle: &AppHandle,
    token_manager: &TokenManager,
    auth_state: &AuthState,
) -> bool {
    if !is_stale_authorized_auth(
        auth_state,
        token_manager.active_public_token().await.is_some(),
    ) {
        return false;
    }

    warn!(
        login = auth_state
            .token
            .as_ref()
            .map(|token| token.login.as_str())
            .unwrap_or(""),
        user_id = auth_state
            .token
            .as_ref()
            .map(|token| token.user_id.as_str())
            .unwrap_or(""),
        "authorized auth_state has no active runtime token; clearing auth"
    );
    clear_auth_async(app_handle).await;
    true
}

/// The token manager serializes maintenance with reactive auth recovery.
async fn refresh_token_if_needed(app_handle: &AppHandle, force_validate: bool) {
    let state_syncer = app_handle.state::<StateSyncer>();
    let Some(token_manager) = app_handle.try_state::<TokenManager>() else {
        return;
    };

    let auth_state = state_syncer.snapshot::<AuthState>("auth_state");
    if let Err(err) = token_manager.ensure_loaded(auth_state.token.clone()).await {
        warn!("failed to load persisted tokens for refresh: {}", err);
        return;
    }

    if clear_stale_authorized_auth_if_needed(app_handle, token_manager.inner(), &auth_state).await {
        return;
    }

    let auth_settings = app_settings(state_syncer.inner()).auth;
    let failures = token_manager
        .refresh_all_tokens(force_validate, auth_settings.refresh_threshold())
        .await;
    for failure in failures {
        clear_auth_if_current_async(app_handle, Some(&failure.identity)).await;
    }
}

/// Long-lived token maintenance loop, spawned once at startup.
async fn token_refresh_supervisor(app_handle: AppHandle) {
    info!("token refresh supervisor started");
    let mut last_validation = Instant::now();
    loop {
        let auth_settings = app_settings(app_handle.state::<StateSyncer>().inner()).auth;
        tokio::time::sleep(auth_settings.refresh_supervisor_tick()).await;

        let auth_settings = app_settings(app_handle.state::<StateSyncer>().inner()).auth;
        let force_validate = last_validation.elapsed() > auth_settings.validation_interval();
        refresh_token_if_needed(&app_handle, force_validate).await;
        if force_validate {
            last_validation = Instant::now();
        }
    }
}

fn inbound_build_info() -> inbound::BuildInfo {
    inbound::BuildInfo {
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        app_commit: option_env!("INBOUND_GIT_SHA")
            .unwrap_or("unknown")
            .to_owned(),
        build_time: option_env!("INBOUND_BUILD_TIME")
            .unwrap_or("unknown")
            .to_owned(),
    }
}

fn internal_build_info(build_info: &inbound::BuildInfo) -> internal::InternalBuildInfo {
    internal::InternalBuildInfo {
        app_version: build_info.app_version.clone(),
        app_commit: build_info.app_commit.clone(),
        build_time: build_info.build_time.clone(),
    }
}

fn scrub_auth_state_json(value: &mut serde_json::Value) {
    if let Some(auth) = value
        .get_mut("auth_state")
        .and_then(|value| value.as_object_mut())
    {
        for field in ["device_code", "verification_uri"] {
            if auth
                .get(field)
                .and_then(|value| value.as_str())
                .is_some_and(|value| !value.is_empty())
            {
                auth.insert(
                    field.to_owned(),
                    serde_json::Value::String("[redacted]".to_owned()),
                );
            }
        }

        if let Some(token) = auth
            .get_mut("token")
            .and_then(|value| value.as_object_mut())
        {
            token.insert(
                "access_token".to_owned(),
                serde_json::Value::String("[redacted]".to_owned()),
            );
            token.insert(
                "refresh_token".to_owned(),
                serde_json::Value::String("[redacted]".to_owned()),
            );
        }
    }
}

struct PepoScrubber;

impl inbound::Scrubber<tauri::Wry> for PepoScrubber {
    fn scrub(&self, app: &AppHandle) -> Result<Option<serde_json::Value>, String> {
        let state_syncer = app.state::<StateSyncer>();
        let auth_state = state_syncer.snapshot::<AuthState>("auth_state");
        let auth_permissions = state_syncer.snapshot::<auth_permissions::AuthPermissionsState>(
            auth_permissions::AUTH_PERMISSIONS_KEY,
        );
        let settings = app_settings(state_syncer.inner());
        let mut value = serde_json::json!({
            "auth_state": auth_state,
            "auth_permissions": auth_permissions,
            "app_settings": settings,
        });

        scrub_auth_state_json(&mut value);
        auth_permissions::scrub_auth_permissions_json(&mut value);

        Ok(Some(value))
    }
}

const FORCE_UPDATE_FLAG: &str = "--force-update";

fn has_force_update_flag<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    args.into_iter()
        .skip(1)
        .any(|arg| arg.as_ref() == FORCE_UPDATE_FLAG)
}

fn strip_force_update_flag(args: &mut Vec<std::ffi::OsString>) {
    args.retain(|arg| arg != FORCE_UPDATE_FLAG);
}

fn shutdown_runtime_for_exit(app: &AppHandle) {
    if let Some(runtime) = app.try_state::<ChatRuntime>() {
        runtime.stop(app);
    }
    if let Some(writer) = app.try_state::<chat_history_db::ChatHistoryWriter>() {
        writer.shutdown_blocking();
    }
}

#[tauri::command]
fn prepare_for_update_exit(app: AppHandle) {
    shutdown_runtime_for_exit(&app);
}

#[tauri::command]
fn relaunch_after_update(app: AppHandle) {
    let mut env = app.env();
    strip_force_update_flag(&mut env.args_os);
    shutdown_runtime_for_exit(&app);
    app.cleanup_before_exit();
    tauri::process::restart(&env);
}

#[tauri::command]
async fn logout(app_handle: AppHandle) -> Result<(), String> {
    info!("logout");
    clear_auth_async(&app_handle).await;
    Ok(())
}

pub fn run(make_context: fn() -> tauri::Context<tauri::Wry>) {
    #[cfg(target_os = "linux")]
    let nvidia_wayland_workaround_applied = platform::apply_nvidia_wayland_workaround();

    color_eyre::install().expect("failed to install color_eyre");
    let pepo_log_level = logging::pepo_log_level();
    let inbound_build = inbound_build_info();
    let internal_build = internal_build_info(&inbound_build);

    let mut sync_cfg = StateSyncerConfig::default();
    sync_cfg.persist_keys.insert("auth_state".to_owned(), true);
    sync_cfg
        .persist_keys
        .insert(APP_SETTINGS_KEY.to_owned(), true);
    let sync_filename = sync_cfg.filename.clone();

    let builder = tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .max_file_size(9_000_000) // 9 MB per log file
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepSome(10))
                .level(log::LevelFilter::Info)
                .level_for("pepo_lib", pepo_log_level)
                .level_for("pepo_internal", pepo_log_level)
                .level_for("hyper_util", log::LevelFilter::Warn)
                .level_for("reqwest", log::LevelFilter::Warn)
                .level_for("tauri_svelte_synced_store", log::LevelFilter::Warn)
                .targets([
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Stdout),
                    tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::LogDir {
                        file_name: None,
                    }),
                    inbound::capture::log_target(),
                ])
                .build(),
        )
        .plugin(inbound::init(inbound::Config {
            app: inbound::AppId::Pepo,
            build: inbound_build,
            scrubber: Some(Arc::new(PepoScrubber)),
        }))
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_svelte_synced_store::plugin(sync_cfg));

    let public_handlers = specta_builder();

    #[cfg(debug_assertions)] // <- Only export on non-release builds
    export_bindings(&public_handlers, repo_root().join("src/lib/bindings.ts"));

    #[cfg(all(debug_assertions, internal_enabled))]
    export_bindings(
        &internal::specta_builder(),
        repo_root().join("internal/frontend/bindings.ts"),
    );

    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            info!("{}, {argv:?}, {cwd}", app.package_info().name);
            app.emit("single-instance", argv).unwrap();
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_filter(|label| label == "main")
                .build(),
        );

    let builder = internal::apply_plugins(builder, internal_build);
    let builder = builder.on_page_load(|webview, payload| {
        if matches!(payload.event(), tauri::webview::PageLoadEvent::Started) {
            if let Some(runtime) = webview.try_state::<ChatRuntime>() {
                if let Ok(engine) = runtime.current() {
                    engine.close_owner(webview.label());
                }
            }
        }
    });

    builder
        .invoke_handler(public_handlers.invoke_handler())
        .setup(move |app| {
            #[cfg(target_os = "linux")]
            if nvidia_wayland_workaround_applied {
                info!("NVIDIA on Wayland detected; disabled EGL explicit sync");
            }

            let force_update = has_force_update_flag(std::env::args_os());
            let mut updater_builder = tauri_plugin_updater::Builder::new();
            if force_update {
                info!(
                    "Force-update flag enabled; latest release will always be treated as an update"
                );
                updater_builder = updater_builder.default_version_comparator(|_, _| true);
            }
            app.handle().plugin(updater_builder.build()).unwrap();

            // This is also required if you want to use events
            public_handlers.mount_events(app)?;
            internal::setup(app)?;

            let state_syncer = app.state::<StateSyncer>().inner().clone();

            let auth_state: AuthState = state_syncer.load("auth_state");
            let sanitized_auth = sanitize_hydrated_auth_state(auth_state.clone());
            if sanitized_auth.phase != auth_state.phase
                || sanitized_auth.device_code != auth_state.device_code
                || sanitized_auth.verification_uri != auth_state.verification_uri
                || sanitized_auth.token.is_some() != auth_state.token.is_some()
            {
                state_syncer.update("auth_state", sanitized_auth, true);
            }
            state_syncer.set("channel_cache", ChannelCache::default());
            #[cfg(debug_assertions)]
            let additional_providers: Vec<Arc<dyn chat::provider::ChatProvider>> =
                chat::provider::dev::DevChatProvider::from_env()
                    .into_iter()
                    .map(|provider| Arc::new(provider) as Arc<dyn chat::provider::ChatProvider>)
                    .collect();
            #[cfg(not(debug_assertions))]
            let additional_providers: Vec<Arc<dyn chat::provider::ChatProvider>> = Vec::new();
            app.manage(ChatRuntime::new(chat::provider::ProviderRegistry::new(
                Arc::new(chat::provider::twitch::TwitchChatProvider),
                additional_providers,
            )));
            state_syncer.register_map(
                chat::users::USER_DIRECTORY_KEY,
                Arc::new(chat::runtime::AppUserDirectorySource::new(
                    app.handle().clone(),
                )),
            );
            state_syncer.set(
                chat::notifications::SESSION_NOTIFICATIONS_KEY,
                chat::notifications::SessionNotificationsState::default(),
            );
            state_syncer.set(
                auth_permissions::AUTH_PERMISSIONS_KEY,
                auth_permissions::build_permissions_state(
                    None,
                    auth_permissions::TokenUpgradeState::Idle,
                ),
            );
            state_syncer.set(
                chat::moderation::MODERATION_CAPABILITIES_KEY,
                chat::moderation::ModerationCapabilitiesState::default(),
            );
            app.manage(auth_permissions::TokenUpgradeRuntime::default());
            let settings = hydrate_app_settings(app.handle(), &state_syncer, &sync_filename);
            app.manage(cache_db::MetadataCacheDb::open_for_app(
                app.handle(),
                &settings.providers,
            ));
            let chat_history_db = chat_history_db::ChatHistoryDb::open_for_app(app.handle());
            let history_health_app = app.handle().clone();
            let chat_history_writer = chat_history_db::ChatHistoryWriter::new(
                chat_history_db.clone(),
                settings.chat.history_persistence_enabled,
                Some(Arc::new(move |event| {
                    let Some(network) = history_health_app.try_state::<NetworkRuntime>() else {
                        return;
                    };
                    match event {
                        chat_history_db::HistoryWriterHealthEvent::QueueOverflow {
                            dropped_total,
                        } => {
                            network.failed(
                                &history_health_app,
                                CHAT_HISTORY_PERSISTENCE_INCIDENT_OP,
                                "Chat history",
                                &network::Failure::new(
                                    "persistence",
                                    format!(
                                        "Chat history write queue overflowed ({dropped_total} updates dropped)."
                                    ),
                                    false,
                                ),
                                true,
                                false,
                                None,
                            );
                        }
                        chat_history_db::HistoryWriterHealthEvent::WriteError { message } => {
                            network.failed(
                                &history_health_app,
                                CHAT_HISTORY_PERSISTENCE_INCIDENT_OP,
                                "Chat history",
                                &network::Failure::new(
                                    "persistence",
                                    format!("Could not save chat history ({message})."),
                                    false,
                                ),
                                true,
                                false,
                                None,
                            );
                        }
                        chat_history_db::HistoryWriterHealthEvent::Recovered => {
                            network.recovered(
                                &history_health_app,
                                CHAT_HISTORY_PERSISTENCE_INCIDENT_OP,
                            );
                        }
                    }
                })),
            );
            app.manage(chat_history_db);
            app.manage(chat_history_writer);
            app.manage(DesktopNotifications::new(
                app.handle(),
                settings.notifications.desktop_enabled,
                settings.notifications.sound_enabled,
            ));
            app.manage(NetworkRuntime::default());
            app.manage(UserCardRuntime::default());
            let catalog_app = app.handle().clone();
            let gate: synth_translate::CatalogRequestGate = Arc::new(move || {
                let app = catalog_app.clone();
                Box::pin(async move {
                    let network = app.state::<NetworkRuntime>().inner().clone();
                    network.request_guard(&app, "translation-catalog").await
                })
            });
            app.handle()
                .plugin(synth_translate::plugin::init_with_catalog_network(
                    Default::default(),
                    std::time::Duration::from_secs(settings.network.connect_timeout_secs),
                    std::time::Duration::from_secs(settings.network.request_timeout_secs),
                    Some(gate),
                ))?;
            let package_info = app.package_info();
            let window = main_window_builder(
                app,
                format!("{} {}", package_info.name, package_info.version),
            )
            .build()
            .unwrap();
            window_chrome::apply(&window);

            // Revalidate/refresh the token whenever the window regains focus -
            // covers returning to the app after the machine has slept.
            {
                let focus_app = app.handle().clone();
                let owner = window.label().to_owned();
                window.on_window_event(move |event| {
                    if matches!(
                        event,
                        WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
                    ) {
                        focus_app.state::<UserCardRuntime>().close_all(&focus_app);
                    }
                    if matches!(event, WindowEvent::Destroyed) {
                        focus_app.state::<NetworkRuntime>().release_owner(&owner);
                        if let Ok(engine) = focus_app.state::<ChatRuntime>().current() {
                            engine.close_owner(&owner);
                        }
                    }
                    if let WindowEvent::Focused(focused) = event {
                        if *focused {
                            let app = focus_app.clone();
                            tauri::async_runtime::spawn(async move {
                                info!("window focused; checking token freshness");
                                refresh_token_if_needed(&app, true).await;
                            });
                        }
                    }
                });
            }

            let client: HelixClient<'static, reqwest::Client> = HelixClient::with_client(
                reqwest::Client::builder()
                    .user_agent(concat!("pepo/", env!("CARGO_PKG_VERSION")))
                    .redirect(reqwest::redirect::Policy::none())
                    .connect_timeout(std::time::Duration::from_secs(
                        settings.network.connect_timeout_secs,
                    ))
                    .timeout(std::time::Duration::from_secs(
                        settings.network.request_timeout_secs,
                    ))
                    .build()
                    .expect("valid Twitch HTTP client"),
            );

            info!("made client");

            let emote_usage = EmoteUsageTracker::for_app(app.handle().clone());
            if !settings.emotes.track_usage {
                if let Err(err) = emote_usage.clear_all() {
                    warn!(
                        error = %err,
                        "failed to clear emote usage data on startup while tracking is disabled"
                    );
                }
            }
            app.manage(emote_usage);

            let token_manager = TokenManager::new(client.clone(), app.handle().clone());
            let mut token_changes = token_manager.subscribe_changes();
            app.manage(token_manager);
            app.manage(client);

            // Keep auth_permissions synced whenever the active token or its confirmed scopes change.
            {
                let permissions_app = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    permissions_app
                        .state::<auth_permissions::TokenUpgradeRuntime>()
                        .sync_from_token_manager(&permissions_app)
                        .await;
                    while token_changes.changed().await.is_ok() {
                        permissions_app
                            .state::<auth_permissions::TokenUpgradeRuntime>()
                            .sync_from_token_manager(&permissions_app)
                            .await;
                    }
                });
            }

            // Single long-lived token maintenance loop; see token_refresh_supervisor.
            tauri::async_runtime::spawn(token_refresh_supervisor(app.handle().clone()));

            #[cfg(feature = "memory-diagnostics")]
            memory_diagnostics::start_runtime_heartbeat();

            #[cfg(debug_assertions)]
            window.open_devtools();

            Ok(())
        })
        .build(make_context())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(runtime) = app_handle.try_state::<ChatRuntime>() {
                    runtime.stop(app_handle);
                }
                if let Some(writer) = app_handle.try_state::<chat_history_db::ChatHistoryWriter>() {
                    writer.shutdown_blocking();
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(debug_assertions)]
    #[test]
    fn specta_bindings_export_channel_sync_commands_without_internal_state() {
        let path =
            std::env::temp_dir().join(format!("pepo-specta-bindings-{}.ts", std::process::id()));
        export_bindings(&specta_builder(), &path);
        let generated = std::fs::read_to_string(&path).expect("generated bindings readable");
        let _ = std::fs::remove_file(&path);

        assert!(generated.contains("\"subscribe_state\""));
        assert!(generated.contains("\"unsubscribe_state\""));
        assert!(generated.contains("\"snapshot_state\""));
        assert!(generated.contains("\"subscribe_map\""));
        assert!(generated.contains("\"unsubscribe_map\""));
        assert!(generated.contains("\"watch_map_keys\""));
        assert!(generated.contains("\"unwatch_map_keys\""));
        assert!(generated.contains("\"update_state\""));
        assert!(generated.contains("\"cancel_login\""));
        assert!(generated.contains("\"start_token_upgrade\""));
        assert!(generated.contains("\"cancel_token_upgrade\""));
        assert!(generated.contains("\"restart_token_upgrade\""));
        assert!(generated.contains("\"confirm_token_upgrade_account_switch\""));
        assert!(generated.contains("\"dismiss_token_upgrade\""));
        assert!(generated.contains("\"get_channel_moderation_capabilities\""));
        assert!(generated.contains("\"refresh_moderation_capabilities\""));
        assert!(generated.contains("AuthPermissionsState"));
        assert!(generated.contains("TokenUpgradeState"));
        assert!(generated.contains("ModerationCapabilitiesState"));
        assert!(generated.contains("ChannelModerationCapabilities"));
        assert!(generated.contains("DetailedModerationAuthState"));
        assert!(generated.contains("\"prepare_for_update_exit\""));
        assert!(generated.contains("\"relaunch_after_update\""));
        assert!(generated.contains("\"reset_emote_usage\""));
        assert!(generated.contains("\"get_chat_history_stats\""));
        assert!(generated.contains("\"clear_channel_chat_history\""));
        assert!(generated.contains("\"clear_all_chat_history\""));
        assert!(generated.contains("ChatHistoryStats"));
        assert!(generated.contains("ChannelHistoryStats"));
        assert!(generated.contains("ClearHistoryOutcome"));
        assert!(generated.contains("EmoteSearchSortOrder"));
        assert!(generated.contains("LoginOutcome"));
        assert!(generated.contains("token: UserToken | null"));
        assert!(generated.contains("chat: ChatSettings"));
        assert!(generated.contains("subscriberId?: string | null"));
        assert!(generated.contains("canonical?: JsonValue | null"));
        assert!(generated.contains("typedError<LoginOutcome, string>"));
        assert!(generated.contains("ChannelCacheLoadState"));
        assert!(generated.contains("UserState"));
        assert!(generated.contains("SyncedUserState"));
        assert!(generated.contains("MapDeliveryMode"));
        assert!(generated.contains("MapMessage"));
        assert!(!generated.contains("ProviderUserDirectoryState"));
        assert!(!generated.contains("UserDirectoryState"));
        assert!(!generated.contains("ObservedUser"));
        assert!(!generated.contains("UserDirectoryUpdate"));
        assert!(!generated.contains("get_followed_channels"));
        assert!(!generated.contains("get_channel_info"));
        assert!(!generated.contains("Broadcaster"));
        assert!(!generated.contains("ChannelInfo"));
        assert!(!generated.contains("InternalState"));
    }

    #[cfg(all(debug_assertions, internal_enabled))]
    #[test]
    fn internal_specta_bindings_export_build_info_command() {
        let path = std::env::temp_dir().join(format!(
            "pepo-internal-specta-bindings-{}.ts",
            std::process::id()
        ));
        export_bindings(&internal::specta_builder(), &path);
        let generated = std::fs::read_to_string(&path).expect("generated internal bindings");
        let _ = std::fs::remove_file(&path);

        assert!(generated.contains("\"plugin:internal|internal_build_info\""));
        assert!(generated.contains("InternalBuildInfo"));
    }

    #[test]
    fn has_force_update_flag_ignores_binary_name_and_matches_flag_args() {
        assert!(!has_force_update_flag(["pepo"]));
        assert!(!has_force_update_flag([FORCE_UPDATE_FLAG]));
        assert!(!has_force_update_flag(["pepo", "--other"]));
        assert!(has_force_update_flag(["pepo", FORCE_UPDATE_FLAG]));
        assert!(has_force_update_flag([
            "pepo",
            "--foo",
            FORCE_UPDATE_FLAG,
            "--bar"
        ]));
    }

    #[test]
    fn strip_force_update_flag_removes_all_occurrences_and_preserves_other_args() {
        let mut args = vec![
            std::ffi::OsString::from("pepo"),
            std::ffi::OsString::from("--foo"),
            std::ffi::OsString::from(FORCE_UPDATE_FLAG),
            std::ffi::OsString::from("--bar"),
            std::ffi::OsString::from(FORCE_UPDATE_FLAG),
        ];
        strip_force_update_flag(&mut args);
        assert_eq!(
            args,
            vec![
                std::ffi::OsString::from("pepo"),
                std::ffi::OsString::from("--foo"),
                std::ffi::OsString::from("--bar"),
            ]
        );
    }

    fn auth_state(phase: types::AuthPhase, token: Option<types::UserToken>) -> AuthState {
        AuthState {
            phase,
            device_code: String::new(),
            verification_uri: String::new(),
            token,
        }
    }

    fn user_token() -> types::UserToken {
        types::UserToken {
            access_token: "access".to_owned(),
            client_id: "client".to_owned(),
            login: "viewer".to_owned(),
            user_id: "1234".to_owned(),
            refresh_token: Some("refresh".to_owned()),
            expires_in: 3600,
            profile_image_url: String::new(),
            scopes: None,
        }
    }

    #[test]
    fn stale_authorized_auth_requires_repair_without_runtime_token() {
        let auth_state = auth_state(types::AuthPhase::Authorized, Some(user_token()));

        assert!(is_stale_authorized_auth(&auth_state, false));
    }

    #[test]
    fn authorized_auth_with_runtime_token_does_not_require_repair() {
        let auth_state = auth_state(types::AuthPhase::Authorized, Some(user_token()));

        assert!(!is_stale_authorized_auth(&auth_state, true));
    }

    #[test]
    fn non_authorized_auth_without_runtime_token_does_not_require_repair() {
        for phase in [
            types::AuthPhase::Unauthorized,
            types::AuthPhase::WaitingForDeviceCode,
            types::AuthPhase::ShowingDeviceCode,
            types::AuthPhase::WaitingForAuth,
            types::AuthPhase::FailedAuth,
        ] {
            let auth_state = auth_state(phase, None);

            assert!(!is_stale_authorized_auth(&auth_state, false));
        }
    }

    #[test]
    fn auth_state_without_verification_uri_deserializes_cleanly() {
        let auth: AuthState = serde_json::from_value(serde_json::json!({
            "phase": "waitingForAuth",
            "device_code": "RCHBGSBT",
            "token": null
        }))
        .unwrap();

        assert_eq!(auth.phase, types::AuthPhase::WaitingForAuth);
        assert_eq!(auth.device_code, "RCHBGSBT");
        assert!(auth.verification_uri.is_empty());
        assert!(auth.token.is_none());
    }

    #[test]
    fn sanitize_hydrated_auth_state_clears_in_progress_flows_and_preserves_authorized() {
        for phase in [
            types::AuthPhase::Unauthorized,
            types::AuthPhase::WaitingForDeviceCode,
            types::AuthPhase::ShowingDeviceCode,
            types::AuthPhase::WaitingForAuth,
            types::AuthPhase::FailedAuth,
        ] {
            let sanitized = sanitize_hydrated_auth_state(AuthState {
                phase,
                device_code: "RCHBGSBT".to_owned(),
                verification_uri: "https://www.twitch.tv/activate?device-code=RCHBGSBT".to_owned(),
                token: Some(user_token()),
            });

            assert_eq!(sanitized.phase, types::AuthPhase::Unauthorized);
            assert!(sanitized.device_code.is_empty());
            assert!(sanitized.verification_uri.is_empty());
            assert!(sanitized.token.is_none());
        }

        let authorized = sanitize_hydrated_auth_state(AuthState {
            phase: types::AuthPhase::Authorized,
            device_code: "STALE".to_owned(),
            verification_uri: "https://www.twitch.tv/activate?device-code=STALE".to_owned(),
            token: Some(user_token()),
        });
        assert_eq!(authorized.phase, types::AuthPhase::Authorized);
        assert!(authorized.device_code.is_empty());
        assert!(authorized.verification_uri.is_empty());
        assert_eq!(
            authorized
                .token
                .as_ref()
                .map(|token| token.user_id.as_str()),
            Some("1234")
        );
    }

    #[test]
    fn scrub_auth_state_json_redacts_device_code_verification_uri_and_tokens() {
        let mut payload = serde_json::json!({
            "auth_state": {
                "phase": "waitingForAuth",
                "device_code": "RCHBGSBT",
                "verification_uri": "https://www.twitch.tv/activate?device-code=RCHBGSBT",
                "token": {
                    "access_token": "secret-access",
                    "refresh_token": "secret-refresh"
                }
            }
        });

        scrub_auth_state_json(&mut payload);

        assert_eq!(payload["auth_state"]["device_code"], "[redacted]");
        assert_eq!(payload["auth_state"]["verification_uri"], "[redacted]");
        assert_eq!(payload["auth_state"]["token"]["access_token"], "[redacted]");
        assert_eq!(
            payload["auth_state"]["token"]["refresh_token"],
            "[redacted]"
        );
    }

    fn temp_state_store_path(tag: &str) -> std::path::PathBuf {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pepo-app-settings-hydrate-{}-{}-{unique}",
            std::process::id(),
            tag
        ));
        std::fs::create_dir_all(&dir).expect("create temp store dir");
        dir.join("state.json")
    }

    #[test]
    fn hydrate_app_settings_migrates_legacy_store_and_registers_typed_entry() {
        let store_path = temp_state_store_path("legacy");
        std::fs::write(
            &store_path,
            serde_json::json!({
                "app_settings": {
                    "chat": {
                        "desktop_mention_notifications": true,
                        "desktop_mention_notification_sound": false,
                        "mention_alert_mode": "only_when_unfocused",
                        "mention_match_case": true,
                        "mention_match_whole_username": false,
                        "mention_match_bare_username": false
                    }
                }
            })
            .to_string(),
        )
        .expect("write legacy state.json");

        let mut sync_cfg = StateSyncerConfig {
            filename: store_path.to_string_lossy().into_owned(),
            ..StateSyncerConfig::default()
        };
        sync_cfg
            .persist_keys
            .insert(APP_SETTINGS_KEY.to_owned(), true);
        let sync_filename = sync_cfg.filename.clone();

        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_store::Builder::new().build())
            .plugin(tauri_svelte_synced_store::plugin(sync_cfg))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("build mock tauri app");

        let state_syncer = app
            .state::<StateSyncer<tauri::test::MockRuntime>>()
            .inner()
            .clone();
        let hydrated = hydrate_app_settings(app.handle(), &state_syncer, &sync_filename);
        let snapshotted = state_syncer.snapshot::<AppSettings>(APP_SETTINGS_KEY);

        assert!(hydrated.notifications.desktop_enabled);
        assert!(!hydrated.notifications.sound_enabled);
        assert_eq!(
            hydrated.notifications.mention_alert_mode,
            types::MentionAlertMode::OnlyWhenUnfocused
        );
        assert!(snapshotted.notifications.desktop_enabled);
        assert!(!snapshotted.notifications.sound_enabled);
        assert!(snapshotted.notifications.mention_match_case);
        assert!(!snapshotted.notifications.mention_match_whole_username);
        assert!(!snapshotted.notifications.mention_match_bare_username);

        let persisted = app
            .store(&sync_filename)
            .expect("open disk store")
            .get(APP_SETTINGS_KEY)
            .expect("persisted app_settings");
        assert_eq!(persisted["notifications"]["desktop_enabled"], true);
        assert_eq!(persisted["notifications"]["sound_enabled"], false);

        let _ = std::fs::remove_dir_all(store_path.parent().unwrap());
    }

    #[test]
    fn hydrate_app_settings_uses_defaults_when_store_key_missing() {
        let store_path = temp_state_store_path("fresh");
        let mut sync_cfg = StateSyncerConfig {
            filename: store_path.to_string_lossy().into_owned(),
            ..StateSyncerConfig::default()
        };
        sync_cfg
            .persist_keys
            .insert(APP_SETTINGS_KEY.to_owned(), true);
        let sync_filename = sync_cfg.filename.clone();

        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_store::Builder::new().build())
            .plugin(tauri_svelte_synced_store::plugin(sync_cfg))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("build mock tauri app");

        let state_syncer = app
            .state::<StateSyncer<tauri::test::MockRuntime>>()
            .inner()
            .clone();
        let hydrated = hydrate_app_settings(app.handle(), &state_syncer, &sync_filename);
        let snapshotted = state_syncer.snapshot::<AppSettings>(APP_SETTINGS_KEY);

        assert!(!hydrated.notifications.desktop_enabled);
        assert!(hydrated.notifications.sound_enabled);
        assert!(snapshotted.notifications.go_live_enabled);

        let _ = std::fs::remove_dir_all(store_path.parent().unwrap());
    }

    #[test]
    fn main_window_builder_configures_default_and_minimum_inner_size() {
        const {
            assert!(MAIN_WINDOW_MIN_WIDTH > 0.0);
            assert!(MAIN_WINDOW_MIN_HEIGHT > 0.0);
            assert!(MAIN_WINDOW_MIN_WIDTH < MAIN_WINDOW_DEFAULT_WIDTH);
            assert!(MAIN_WINDOW_MIN_HEIGHT < MAIN_WINDOW_DEFAULT_HEIGHT);
        }

        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("build mock tauri app");

        // MockRuntime stubs window geometry/visibility queries, so assert builder wiring here.
        let window = main_window_builder(&app, "Pepo test")
            .build()
            .expect("build mock main window");

        assert_eq!(window.label(), "main");
    }

    #[test]
    fn disabling_emote_usage_tracking_clears_managed_tracker() {
        let app = tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("build mock tauri app");
        let tracker = EmoteUsageTracker::in_memory();
        let account = EmoteUsageTracker::account_key(chat::ProviderId::TWITCH, "user-1");
        tracker.record_message_emotes_at(&account, "chan-1", &["LUL".into()], 1_000);
        app.manage(tracker.clone());

        sync_emote_usage_tracking(app.handle(), true);
        assert_eq!(
            tracker.channel_usage(&account, "chan-1").score_for("LUL"),
            (1, 1, 1_000, 1_000)
        );

        sync_emote_usage_tracking(app.handle(), false);
        assert_eq!(
            tracker.channel_usage(&account, "chan-1").score_for("LUL"),
            (0, 0, 0, 0)
        );
    }
}
