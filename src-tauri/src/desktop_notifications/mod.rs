use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

#[cfg(target_os = "macos")]
mod macos;
mod plugin;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) const DESKTOP_NOTIFICATION_ACTION_EVENT: &str = "desktop_notification_action";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub(crate) const DESKTOP_NOTIFICATION_SOUND_EVENT: &str = "desktop_notification_sound";

const EXAMPLE_SENDER: &str = "Pepo";
const EXAMPLE_CHANNEL: &str = "chat";
const EXAMPLE_FALLBACK_LOGIN: &str = "you";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum DesktopNotificationAction {
    OpenChannel {
        provider: String,
        channel_login: String,
        session_id: u64,
        sequence: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub(crate) struct NotificationChannelTarget {
    pub(crate) provider: String,
    pub(crate) channel_login: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DesktopNotification {
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) action: Option<DesktopNotificationAction>,
}

impl DesktopNotification {
    pub(crate) fn mention(
        provider: &str,
        sender_name: &str,
        channel_login: &str,
        body: impl Into<String>,
        session_id: u64,
        sequence: u64,
    ) -> Self {
        Self {
            title: format!("{sender_name} mentioned you in #{channel_login}"),
            body: body.into(),
            action: Some(DesktopNotificationAction::OpenChannel {
                provider: provider.to_owned(),
                channel_login: crate::normalize_channel_login(channel_login),
                session_id,
                sequence,
            }),
        }
    }

    pub(crate) fn go_live(
        provider: &str,
        channel_login: &str,
        display_name: &str,
        title: &str,
        game_name: &str,
        session_id: u64,
        sequence: u64,
    ) -> Self {
        let title_text = title.trim();
        let game_text = game_name.trim();
        let body = if !title_text.is_empty() {
            title_text.to_owned()
        } else if !game_text.is_empty() {
            game_text.to_owned()
        } else {
            "Now live on Twitch".to_owned()
        };
        Self {
            title: format!("{display_name} went live"),
            body,
            action: Some(DesktopNotificationAction::OpenChannel {
                provider: provider.to_owned(),
                channel_login: crate::normalize_channel_login(channel_login),
                session_id,
                sequence,
            }),
        }
    }
}

pub(super) fn encode_action_payload(action: &Option<DesktopNotificationAction>) -> Option<String> {
    action
        .as_ref()
        .and_then(|action| serde_json::to_string(action).ok())
}

pub(super) fn parse_action_payload(raw: &str) -> Option<DesktopNotificationAction> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

fn example_notification(login: Option<&str>) -> DesktopNotification {
    let target = login
        .map(|login| login.trim().trim_start_matches('@'))
        .filter(|login| !login.is_empty())
        .unwrap_or(EXAMPLE_FALLBACK_LOGIN);
    DesktopNotification {
        title: format!("{EXAMPLE_SENDER} mentioned you in #{EXAMPLE_CHANNEL}"),
        body: format!("@{target} This is an example notification."),
        action: None,
    }
}

fn signed_in_login(app: &AppHandle) -> Option<String> {
    let syncer = app.try_state::<tauri_svelte_synced_store::StateSyncer>()?;
    let auth = syncer.snapshot::<crate::types::AuthState>("auth_state");
    auth.token.map(|token| token.login)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(
    not(target_os = "macos"),
    allow(
        dead_code,
        reason = "macOS permission outcomes are part of the shared IPC type"
    )
)]
pub(crate) enum DesktopNotificationPermission {
    Blocked,
    PermissionNeeded,
    Available,
    Quiet,
    Skipped,
}

impl DesktopNotificationPermission {
    fn can_deliver(self) -> bool {
        matches!(self, Self::Available | Self::Quiet)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub(crate) struct DesktopNotificationStatus {
    pub(crate) permission: DesktopNotificationPermission,
    pub(crate) sound_disabled: bool,
}

impl DesktopNotificationStatus {
    fn available() -> Self {
        Self {
            permission: DesktopNotificationPermission::Available,
            sound_disabled: false,
        }
    }

    fn skipped() -> Self {
        Self {
            permission: DesktopNotificationPermission::Skipped,
            sound_disabled: false,
        }
    }

    fn can_deliver(self) -> bool {
        self.permission.can_deliver()
    }
}

struct Confirmation {
    enabled: bool,
    sound_enabled: bool,
    generation: u64,
    pending: bool,
}

impl Confirmation {
    fn update(&mut self, enabled: bool, sound_enabled: bool) {
        self.sound_enabled = sound_enabled;
        if self.enabled != enabled {
            self.enabled = enabled;
            self.generation += 1;
            self.pending = enabled;
        }
    }

    fn begin(&mut self) -> Option<u64> {
        std::mem::take(&mut self.pending).then_some(self.generation)
    }

    fn is_current(&self, generation: u64) -> bool {
        self.enabled && self.generation == generation
    }
}

#[derive(Default)]
struct PendingNavigation {
    channel: Option<NotificationChannelTarget>,
}

impl PendingNavigation {
    fn set(&mut self, target: NotificationChannelTarget) {
        self.channel = Some(target);
    }

    fn take(&mut self) -> Option<NotificationChannelTarget> {
        self.channel.take()
    }

    fn clear(&mut self) {
        self.channel = None;
    }
}

pub(crate) struct DesktopNotifications {
    confirmation: Mutex<Confirmation>,
    pending_navigation: Mutex<PendingNavigation>,
    #[cfg(target_os = "windows")]
    windows: Option<windows::WindowsNotifications>,
}

impl DesktopNotifications {
    pub(crate) fn new(app: &AppHandle, enabled: bool, sound_enabled: bool) -> Self {
        #[cfg(target_os = "macos")]
        macos::initialize();

        #[cfg(target_os = "windows")]
        let windows = windows::initialize(app.clone());

        plugin::register_action_listener(app);

        Self {
            confirmation: Mutex::new(Confirmation {
                enabled,
                sound_enabled,
                generation: 0,
                pending: false,
            }),
            pending_navigation: Mutex::new(PendingNavigation::default()),
            #[cfg(target_os = "windows")]
            windows,
        }
    }

    pub(crate) fn update(&self, enabled: bool, sound_enabled: bool) {
        self.confirmation
            .lock()
            .unwrap()
            .update(enabled, sound_enabled);
    }

    fn queue_channel(&self, target: NotificationChannelTarget) {
        self.pending_navigation.lock().unwrap().set(target);
    }

    pub(crate) fn take_pending_channel(&self) -> Option<NotificationChannelTarget> {
        self.pending_navigation.lock().unwrap().take()
    }

    pub(crate) fn clear_pending_channel(&self) {
        self.pending_navigation.lock().unwrap().clear();
    }
}

pub(crate) fn handle_notification_activation(
    app: &AppHandle,
    action: Option<DesktopNotificationAction>,
) {
    focus_main_window(app);

    let Some(DesktopNotificationAction::OpenChannel {
        provider,
        channel_login,
        session_id,
        sequence,
    }) = action
    else {
        return;
    };

    let provider = provider.trim().to_ascii_lowercase();
    let channel_login = crate::normalize_channel_login(&channel_login);
    if provider.is_empty() || channel_login.is_empty() {
        return;
    }

    if let Some(runtime) = app.try_state::<crate::chat::runtime::ChatRuntime>() {
        runtime.mark_session_notification_seen(session_id, sequence);
    }

    if let Some(desktop) = app.try_state::<DesktopNotifications>() {
        desktop.queue_channel(NotificationChannelTarget {
            provider,
            channel_login,
        });
        let _ = app.emit_to(
            crate::MAIN_WINDOW_LABEL,
            DESKTOP_NOTIFICATION_ACTION_EVENT,
            (),
        );
    }
}

fn focus_main_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window(crate::MAIN_WINDOW_LABEL) else {
        return;
    };
    let target = window.clone();
    let _ = window.run_on_main_thread(move || {
        let _ = target.unminimize();
        let _ = target.show();
        #[cfg(target_os = "windows")]
        windows::focus_window(&target);
        let _ = target.set_focus();
    });
}

#[tauri::command]
#[specta::specta]
pub(crate) fn take_pending_notification_channel(
    state: State<'_, DesktopNotifications>,
) -> Option<NotificationChannelTarget> {
    state.take_pending_channel()
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn desktop_notification_permission(
    app: AppHandle,
    state: State<'_, DesktopNotifications>,
    send_confirmation: bool,
) -> Result<DesktopNotificationStatus, String> {
    if !send_confirmation {
        return permission(false).await;
    }

    let Some(attempt) = state.confirmation.lock().unwrap().begin() else {
        return Ok(DesktopNotificationStatus::skipped());
    };
    let status = permission(true).await?;
    let submission = {
        let confirmation = state.confirmation.lock().unwrap();
        if !confirmation.is_current(attempt) {
            return Ok(DesktopNotificationStatus::skipped());
        }
        status
            .can_deliver()
            .then(|| {
                let login = signed_in_login(&app);
                let notification = example_notification(login.as_deref());
                submit(
                    &app,
                    &state,
                    &notification,
                    status,
                    confirmation.sound_enabled,
                )
            })
            .transpose()?
    };
    if let Some(submission) = submission {
        submission.finish().await?;
    }
    Ok(status)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn open_desktop_notification_settings(_app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return macos::open_settings(&_app).await;

    #[cfg(not(target_os = "macos"))]
    Err("The notification settings shortcut is unavailable.".into())
}

async fn permission(_request: bool) -> Result<DesktopNotificationStatus, String> {
    #[cfg(target_os = "macos")]
    if macos::available() {
        return macos::permission(_request).await;
    }

    Ok(DesktopNotificationStatus::available())
}

struct Submission {
    #[cfg(target_os = "macos")]
    native_result: Option<tokio::sync::oneshot::Receiver<i32>>,
}

impl Submission {
    async fn finish(self) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        if let Some(result) = self.native_result {
            if !matches!(result.await, Ok(0)) {
                return Err("macOS could not submit the notification.".into());
            }
        }
        Ok(())
    }
}

fn submit(
    app: &AppHandle,
    _desktop: &DesktopNotifications,
    notification: &DesktopNotification,
    _status: DesktopNotificationStatus,
    play_sound: bool,
) -> Result<Submission, String> {
    #[cfg(target_os = "macos")]
    if macos::available() {
        return Ok(Submission {
            native_result: Some(macos::send(
                &notification.title,
                &notification.body,
                _status.permission == DesktopNotificationPermission::Available,
                play_sound,
            )),
        });
    }

    let action_payload = encode_action_payload(&notification.action);

    #[cfg(target_os = "windows")]
    if let Some(backend) = &_desktop.windows {
        backend.send(
            &notification.title,
            &notification.body,
            action_payload.as_deref(),
            play_sound,
        )?;
        return Ok(Submission {});
    }

    plugin::send(
        app,
        &notification.title,
        &notification.body,
        action_payload.as_deref(),
        play_sound,
    )?;
    Ok(Submission {
        #[cfg(target_os = "macos")]
        native_result: None,
    })
}

pub(crate) fn send_desktop_notification(
    app: &AppHandle,
    engine: std::sync::Weak<crate::chat::ChatEngine>,
    notification: DesktopNotification,
    allow_sound: bool,
) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = async {
            let status = permission(false).await?;
            if status.can_deliver() && engine.upgrade().is_some_and(|engine| engine.active()) {
                let submission = {
                    let desktop = app.state::<DesktopNotifications>();
                    let confirmation = desktop.confirmation.lock().unwrap();
                    if !confirmation.enabled {
                        return Ok(());
                    }
                    submit(
                        &app,
                        &desktop,
                        &notification,
                        status,
                        confirmation.sound_enabled && allow_sound,
                    )?
                };
                submission.finish().await?;
            }
            Ok::<_, String>(())
        }
        .await;
        if result.is_err() {
            tracing::warn!("could not submit desktop notification");
        }
    });
}

pub(crate) fn play_notification_sound(
    app: &AppHandle,
    engine: std::sync::Weak<crate::chat::ChatEngine>,
) {
    if !engine.upgrade().is_some_and(|engine| engine.active()) {
        return;
    }
    let sound_enabled = app
        .try_state::<DesktopNotifications>()
        .is_some_and(|desktop| desktop.confirmation.lock().unwrap().sound_enabled);
    if !sound_enabled {
        return;
    }

    #[cfg(target_os = "windows")]
    {
        let _ = app;
        windows::play_notification_sound();
    }

    #[cfg(target_os = "macos")]
    {
        let _ = app;
        macos::play_notification_sound();
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = app.emit_to(
            crate::MAIN_WINDOW_LABEL,
            DESKTOP_NOTIFICATION_SOUND_EVENT,
            (),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_each_new_enable_can_start_a_confirmation() {
        let mut confirmation = Confirmation {
            enabled: true,
            sound_enabled: true,
            generation: 0,
            pending: false,
        };
        assert_eq!(confirmation.begin(), None);
        confirmation.update(false, true);
        confirmation.update(true, true);
        let first = confirmation.begin().unwrap();
        confirmation.update(true, false);
        assert_eq!(confirmation.begin(), None);
        assert!(confirmation.is_current(first));
        assert!(!confirmation.sound_enabled);
        confirmation.update(true, true);
        assert_eq!(confirmation.begin(), None);
        assert!(confirmation.is_current(first));
        assert!(confirmation.sound_enabled);

        confirmation.update(false, true);
        assert!(!confirmation.is_current(first));
        confirmation.update(true, false);
        let second = confirmation.begin().unwrap();
        assert!(!confirmation.is_current(first));
        assert!(confirmation.is_current(second));
        assert!(!confirmation.sound_enabled);
    }

    #[test]
    fn only_permitted_deliveries_submit_a_test() {
        for sound_disabled in [false, true] {
            assert!(DesktopNotificationStatus {
                permission: DesktopNotificationPermission::Available,
                sound_disabled,
            }
            .can_deliver());
            assert!(DesktopNotificationStatus {
                permission: DesktopNotificationPermission::Quiet,
                sound_disabled,
            }
            .can_deliver());
            assert!(!DesktopNotificationStatus {
                permission: DesktopNotificationPermission::PermissionNeeded,
                sound_disabled,
            }
            .can_deliver());
            assert!(!DesktopNotificationStatus {
                permission: DesktopNotificationPermission::Blocked,
                sound_disabled,
            }
            .can_deliver());
            assert!(!DesktopNotificationStatus {
                permission: DesktopNotificationPermission::Skipped,
                sound_disabled,
            }
            .can_deliver());
        }
    }

    #[test]
    fn example_notification_matches_mention_shape_without_navigation_action() {
        let expected = DesktopNotification {
            title: "Pepo mentioned you in #chat".into(),
            body: "@maya This is an example notification.".into(),
            action: None,
        };
        assert_eq!(example_notification(Some("maya")), expected);
        assert_eq!(example_notification(Some("  @maya  ")), expected);
    }

    #[test]
    fn example_notification_falls_back_to_you_when_login_missing() {
        let expected = DesktopNotification {
            title: "Pepo mentioned you in #chat".into(),
            body: "@you This is an example notification.".into(),
            action: None,
        };
        for login in [None, Some(""), Some("   "), Some("@"), Some("  @@@  ")] {
            assert_eq!(example_notification(login), expected);
        }
    }

    #[test]
    fn mention_and_go_live_attach_normalized_open_channel_actions() {
        let mention = DesktopNotification::mention("twitch", "Alex", " Maya ", "hi @you", 7, 3);
        assert_eq!(mention.title, "Alex mentioned you in # Maya ");
        assert_eq!(
            mention.action,
            Some(DesktopNotificationAction::OpenChannel {
                provider: "twitch".into(),
                channel_login: "maya".into(),
                session_id: 7,
                sequence: 3,
            })
        );

        let go_live = DesktopNotification::go_live(
            "twitch",
            " Luna ",
            "Luna",
            "  Chill stream  ",
            "Just Chatting",
            7,
            4,
        );
        assert_eq!(go_live.title, "Luna went live");
        assert_eq!(go_live.body, "Chill stream");
        assert_eq!(
            go_live.action,
            Some(DesktopNotificationAction::OpenChannel {
                provider: "twitch".into(),
                channel_login: "luna".into(),
                session_id: 7,
                sequence: 4,
            })
        );
    }

    #[test]
    fn go_live_notification_prefers_title_then_game_then_fallback() {
        assert_eq!(
            DesktopNotification::go_live(
                "twitch",
                "maya",
                "Maya",
                "  Chill stream  ",
                "Just Chatting",
                1,
                1
            )
            .body,
            "Chill stream"
        );
        assert_eq!(
            DesktopNotification::go_live(
                "twitch",
                "maya",
                "Maya",
                "   ",
                "  Hollow Knight  ",
                1,
                2
            )
            .body,
            "Hollow Knight"
        );
        assert_eq!(
            DesktopNotification::go_live("twitch", "maya", "Maya", "", "   ", 1, 3).body,
            "Now live on Twitch"
        );
    }

    #[test]
    fn action_payload_round_trips_and_tolerates_empty_or_invalid_inputs() {
        let action = DesktopNotificationAction::OpenChannel {
            provider: "twitch".into(),
            channel_login: "maya".into(),
            session_id: 42,
            sequence: 9,
        };
        let encoded = encode_action_payload(&Some(action.clone())).unwrap();
        assert_eq!(parse_action_payload(&encoded), Some(action));
        assert_eq!(encode_action_payload(&None), None);
        assert_eq!(parse_action_payload(""), None);
        assert_eq!(parse_action_payload("   "), None);
        assert_eq!(parse_action_payload("{not-json"), None);
    }

    #[test]
    fn pending_navigation_sets_overwrites_takes_once_and_clears() {
        let mut pending = PendingNavigation::default();
        assert_eq!(pending.take(), None);

        let first = NotificationChannelTarget {
            provider: "twitch".into(),
            channel_login: "alpha".into(),
        };
        let second = NotificationChannelTarget {
            provider: "twitch".into(),
            channel_login: "beta".into(),
        };
        pending.set(first);
        pending.set(second.clone());
        assert_eq!(pending.take(), Some(second.clone()));
        assert_eq!(pending.take(), None);

        pending.set(second);
        pending.clear();
        assert_eq!(pending.take(), None);
    }
}
