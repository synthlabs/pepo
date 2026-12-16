use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

use super::{handle_notification_activation, parse_action_payload};

const PLUGIN_ACTION_EXTRA_KEY: &str = "pepo_action";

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

pub(super) fn register_action_listener(app: &AppHandle) {
    let handle = app.clone();
    if let Err(err) = app.notification().on_action(move |performed| {
        if performed.action_id() != "tap" {
            return;
        }
        let action = performed
            .notification()
            .and_then(|notification| notification.extra().get(PLUGIN_ACTION_EXTRA_KEY))
            .and_then(|value| value.as_str())
            .and_then(parse_action_payload);
        handle_notification_activation(&handle, action);
    }) {
        tracing::warn!("could not register notification action listener: {err}");
    }
}

pub(super) fn send(
    app: &AppHandle,
    title: &str,
    body: &str,
    action_payload: Option<&str>,
    play_sound: bool,
) -> Result<(), String> {
    let mut builder = app.notification().builder().title(title).body(body);
    if play_sound {
        builder = builder.sound(default_plugin_sound());
    }
    if let Some(payload) = action_payload {
        builder = builder.extra(PLUGIN_ACTION_EXTRA_KEY, payload);
    }
    builder
        .show()
        .map_err(|_| "Could not submit the notification.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_plugin_sound_matches_platform_spec() {
        #[cfg(target_os = "windows")]
        assert_eq!(default_plugin_sound(), "Default");
        #[cfg(target_os = "macos")]
        assert_eq!(default_plugin_sound(), "NSUserNotificationDefaultSoundName");
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        assert_eq!(default_plugin_sound(), "message-new-instant");
    }
}
