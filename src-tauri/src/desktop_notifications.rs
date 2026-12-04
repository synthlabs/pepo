use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

#[cfg(target_os = "macos")]
mod macos;

const TEST_TITLE: &str = "Notifications Enabled!";
const TEST_BODY: &str = "This is a test of Pepo’s desktop mention alerts.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(
    not(target_os = "macos"),
    allow(
        dead_code,
        reason = "macOS permission outcomes are part of the shared IPC type"
    )
)]
pub(crate) enum MentionNotificationPermission {
    Blocked,
    PermissionNeeded,
    Available,
    Quiet,
    Skipped,
}

impl MentionNotificationPermission {
    fn can_deliver(self) -> bool {
        matches!(self, Self::Available | Self::Quiet)
    }
}

struct Confirmation {
    enabled: bool,
    generation: u64,
    pending: bool,
}

impl Confirmation {
    fn update(&mut self, enabled: bool) {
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
    pub(crate) fn new(enabled: bool) -> Self {
        #[cfg(target_os = "macos")]
        macos::initialize();

        Self(Mutex::new(Confirmation {
            enabled,
            generation: 0,
            pending: false,
        }))
    }

    pub(crate) fn update(&self, enabled: bool) {
        self.0.lock().unwrap().update(enabled);
    }
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn mention_notification_permission(
    app: AppHandle,
    state: State<'_, DesktopNotifications>,
    send_confirmation: bool,
) -> Result<MentionNotificationPermission, String> {
    if !send_confirmation {
        return permission(false).await;
    }

    let Some(attempt) = state.0.lock().unwrap().begin() else {
        return Ok(MentionNotificationPermission::Skipped);
    };
    let permission = permission(true).await?;
    let submission = {
        let state = state.0.lock().unwrap();
        if !state.is_current(attempt) {
            return Ok(MentionNotificationPermission::Skipped);
        }
        permission
            .can_deliver()
            .then(|| submit(&app, TEST_TITLE, TEST_BODY, permission))
            .transpose()?
    };
    if let Some(submission) = submission {
        submission.finish().await?;
    }
    Ok(permission)
}

#[tauri::command]
#[specta::specta]
pub(crate) async fn open_mention_notification_settings(_app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return macos::open_settings(&_app).await;

    #[cfg(not(target_os = "macos"))]
    Err("The notification settings shortcut is unavailable.".into())
}

async fn permission(_request: bool) -> Result<MentionNotificationPermission, String> {
    #[cfg(target_os = "macos")]
    if macos::available() {
        return macos::permission(_request).await;
    }

    Ok(MentionNotificationPermission::Available)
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
    _title: &str,
    _body: &str,
    _permission: MentionNotificationPermission,
) -> Result<Submission, String> {
    #[cfg(target_os = "macos")]
    if macos::available() {
        return Ok(Submission {
            native_result: Some(macos::send(
                _title,
                _body,
                _permission == MentionNotificationPermission::Available,
            )),
        });
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        use tauri_plugin_notification::NotificationExt;

        _app.notification()
            .builder()
            .title(_title)
            .body(_body)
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
pub(crate) fn send_mention(
    app: &AppHandle,
    engine: std::sync::Weak<crate::chat::ChatEngine>,
    title: String,
    body: String,
) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let result = async {
            let permission = permission(false).await?;
            if permission.can_deliver() && engine.upgrade().is_some_and(|engine| engine.active()) {
                let submission = {
                    let state = app.state::<DesktopNotifications>();
                    let state = state.0.lock().unwrap();
                    if !state.enabled {
                        return Ok(());
                    }
                    submit(&app, &title, &body, permission)?
                };
                submission.finish().await?;
            }
            Ok::<_, String>(())
        }
        .await;
        if result.is_err() {
            tracing::warn!("could not submit desktop mention notification");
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
            generation: 0,
            pending: false,
        };
        assert_eq!(confirmation.begin(), None);
        confirmation.update(false);
        confirmation.update(true);
        let first = confirmation.begin().unwrap();
        confirmation.update(true);
        assert_eq!(confirmation.begin(), None);
        assert!(confirmation.is_current(first));

        confirmation.update(false);
        assert!(!confirmation.is_current(first));
        confirmation.update(true);
        let second = confirmation.begin().unwrap();
        assert!(!confirmation.is_current(first));
        assert!(confirmation.is_current(second));
    }

    #[test]
    fn only_permitted_deliveries_submit_a_test() {
        assert!(MentionNotificationPermission::Available.can_deliver());
        assert!(MentionNotificationPermission::Quiet.can_deliver());
        assert!(!MentionNotificationPermission::PermissionNeeded.can_deliver());
        assert!(!MentionNotificationPermission::Blocked.can_deliver());
        assert!(!MentionNotificationPermission::Skipped.can_deliver());
    }
}
