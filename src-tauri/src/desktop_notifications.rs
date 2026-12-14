use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

#[cfg(target_os = "macos")]
mod macos;

const EXAMPLE_SENDER: &str = "Pepo";
const EXAMPLE_CHANNEL: &str = "chat";
const EXAMPLE_FALLBACK_LOGIN: &str = "you";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DesktopNotification {
    pub(crate) title: String,
    pub(crate) body: String,
}

impl DesktopNotification {
    pub(crate) fn mention(sender_name: &str, channel_login: &str, body: impl Into<String>) -> Self {
        Self {
            title: format!("{sender_name} mentioned you in #{channel_login}"),
            body: body.into(),
        }
    }

    pub(crate) fn went_live(display_name: &str, title: &str, game_name: &str) -> Self {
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
        }
    }
}

fn example_notification(login: Option<&str>) -> DesktopNotification {
    let target = login
        .map(|login| login.trim().trim_start_matches('@'))
        .filter(|login| !login.is_empty())
        .unwrap_or(EXAMPLE_FALLBACK_LOGIN);
    DesktopNotification::mention(
        EXAMPLE_SENDER,
        EXAMPLE_CHANNEL,
        format!("@{target} This is an example notification."),
    )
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

pub(crate) struct DesktopNotifications(Mutex<Confirmation>);

impl DesktopNotifications {
    pub(crate) fn new(enabled: bool, sound_enabled: bool) -> Self {
        #[cfg(target_os = "macos")]
        macos::initialize();

        Self(Mutex::new(Confirmation {
            enabled,
            sound_enabled,
            generation: 0,
            pending: false,
        }))
    }

    pub(crate) fn update(&self, enabled: bool, sound_enabled: bool) {
        self.0.lock().unwrap().update(enabled, sound_enabled);
    }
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

    let Some(attempt) = state.0.lock().unwrap().begin() else {
        return Ok(DesktopNotificationStatus::skipped());
    };
    let status = permission(true).await?;
    let submission = {
        let state = state.0.lock().unwrap();
        if !state.is_current(attempt) {
            return Ok(DesktopNotificationStatus::skipped());
        }
        status
            .can_deliver()
            .then(|| {
                let login = signed_in_login(&app);
                let notification = example_notification(login.as_deref());
                submit(&app, &notification, status, state.sound_enabled)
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

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn default_plugin_sound() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Default"
    }
    #[cfg(target_os = "macos")]
    {
        "NSUserNotificationDefaultSoundName"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "message-new-instant"
    }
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
    _app: &AppHandle,
    _notification: &DesktopNotification,
    _status: DesktopNotificationStatus,
    _play_sound: bool,
) -> Result<Submission, String> {
    #[cfg(target_os = "macos")]
    if macos::available() {
        return Ok(Submission {
            native_result: Some(macos::send(
                &_notification.title,
                &_notification.body,
                _status.permission == DesktopNotificationPermission::Available,
                _play_sound,
            )),
        });
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        use tauri_plugin_notification::NotificationExt;

        let mut builder = _app
            .notification()
            .builder()
            .title(&_notification.title)
            .body(&_notification.body);
        if _play_sound {
            builder = builder.sound(default_plugin_sound());
        }
        builder
            .show()
            .map_err(|_| "Could not submit the notification.".to_owned())?;
        Ok(Submission {
            #[cfg(target_os = "macos")]
            native_result: None,
        })
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    Err("Desktop notifications are unavailable.".into())
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) fn send_desktop_notification(
    app: &AppHandle,
    engine: std::sync::Weak<crate::chat::ChatEngine>,
    notification: DesktopNotification,
) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = async {
            let status = permission(false).await?;
            if status.can_deliver() && engine.upgrade().is_some_and(|engine| engine.active()) {
                let submission = {
                    let state = app.state::<DesktopNotifications>();
                    let state = state.0.lock().unwrap();
                    if !state.enabled {
                        return Ok(());
                    }
                    submit(&app, &notification, status, state.sound_enabled)?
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

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn default_plugin_sound_matches_platform_spec() {
        #[cfg(target_os = "windows")]
        assert_eq!(default_plugin_sound(), "Default");
        #[cfg(target_os = "macos")]
        assert_eq!(default_plugin_sound(), "NSUserNotificationDefaultSoundName");
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        assert_eq!(default_plugin_sound(), "message-new-instant");
    }

    #[test]
    fn example_notification_matches_mention_shape_with_signed_in_login() {
        let expected =
            DesktopNotification::mention("Pepo", "chat", "@maya This is an example notification.");
        assert_eq!(example_notification(Some("maya")), expected);
        assert_eq!(example_notification(Some("  @maya  ")), expected);
        assert_eq!(expected.title, "Pepo mentioned you in #chat");
        assert_eq!(expected.body, "@maya This is an example notification.");
    }

    #[test]
    fn example_notification_falls_back_to_you_when_login_missing() {
        let expected =
            DesktopNotification::mention("Pepo", "chat", "@you This is an example notification.");
        for login in [None, Some(""), Some("   "), Some("@"), Some("  @@@  ")] {
            assert_eq!(example_notification(login), expected);
        }
    }

    #[test]
    fn went_live_notification_prefers_title_then_game_then_fallback() {
        assert_eq!(
            DesktopNotification::went_live("Maya", "  Chill stream  ", "Just Chatting"),
            DesktopNotification {
                title: "Maya went live".into(),
                body: "Chill stream".into(),
            }
        );
        assert_eq!(
            DesktopNotification::went_live("Maya", "   ", "  Hollow Knight  "),
            DesktopNotification {
                title: "Maya went live".into(),
                body: "Hollow Knight".into(),
            }
        );
        assert_eq!(
            DesktopNotification::went_live("Maya", "", "   "),
            DesktopNotification {
                title: "Maya went live".into(),
                body: "Now live on Twitch".into(),
            }
        );
    }
}
