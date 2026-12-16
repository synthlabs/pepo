use std::ffi::c_void;

use tokio::sync::oneshot;

use super::{DesktopNotificationPermission, DesktopNotificationStatus};

type Callback = extern "C" fn(*mut c_void, i32);
type PermissionCallback = extern "C" fn(*mut c_void, i32, bool);

unsafe extern "C" {
    fn pepo_macos_notifications_available() -> bool;
    fn pepo_macos_notifications_init();
    fn pepo_macos_notifications_permission(
        request: bool,
        context: *mut c_void,
        callback: PermissionCallback,
    );
    fn pepo_macos_notifications_send(
        title: *const u8,
        title_length: usize,
        body: *const u8,
        body_length: usize,
        show_banner: bool,
        play_sound: bool,
        context: *mut c_void,
        callback: Callback,
    );
    fn pepo_macos_open_notification_settings() -> bool;
    fn pepo_macos_play_notification_sound();
}

pub(super) fn available() -> bool {
    // The bridge also checks for a regular app bundle before using UserNotifications.
    unsafe { pepo_macos_notifications_available() }
}

pub(super) fn initialize() {
    if available() {
        // Called once from Tauri's main-thread setup, before any notification requests.
        unsafe { pepo_macos_notifications_init() }
    }
}

extern "C" fn complete(context: *mut c_void, result: i32) {
    // Each bridge entry point calls back once and takes ownership of this sender.
    let sender = unsafe { Box::from_raw(context.cast::<oneshot::Sender<i32>>()) };
    let _ = sender.send(result);
}

extern "C" fn complete_permission(context: *mut c_void, result: i32, sound_disabled: bool) {
    let sender = unsafe { Box::from_raw(context.cast::<oneshot::Sender<(i32, bool)>>()) };
    let _ = sender.send((result, sound_disabled));
}

pub(super) async fn permission(request: bool) -> Result<DesktopNotificationStatus, String> {
    let (sender, receiver) = oneshot::channel();
    let context = Box::into_raw(Box::new(sender)).cast();
    // The bridge retains the context until complete_permission is called.
    unsafe { pepo_macos_notifications_permission(request, context, complete_permission) };
    match receiver.await {
        Ok((0, _)) => Ok(DesktopNotificationStatus {
            permission: DesktopNotificationPermission::Blocked,
            sound_disabled: false,
        }),
        Ok((1, _)) => Ok(DesktopNotificationStatus {
            permission: DesktopNotificationPermission::PermissionNeeded,
            sound_disabled: false,
        }),
        Ok((2, sound_disabled)) => Ok(DesktopNotificationStatus {
            permission: DesktopNotificationPermission::Available,
            sound_disabled,
        }),
        Ok((3, sound_disabled)) => Ok(DesktopNotificationStatus {
            permission: DesktopNotificationPermission::Quiet,
            sound_disabled,
        }),
        _ if request => Err("Could not request macOS notification permission.".into()),
        _ => Err("Could not read macOS notification permission.".into()),
    }
}

pub(super) fn send(
    title: &str,
    body: &str,
    show_banner: bool,
    play_sound: bool,
) -> oneshot::Receiver<i32> {
    let (sender, receiver) = oneshot::channel();
    let context = Box::into_raw(Box::new(sender)).cast();
    // The bridge copies both UTF-8 strings before returning.
    unsafe {
        pepo_macos_notifications_send(
            title.as_ptr(),
            title.len(),
            body.as_ptr(),
            body.len(),
            show_banner,
            play_sound,
            context,
            complete,
        );
    }
    receiver
}

pub(super) async fn open_settings(app: &tauri::AppHandle) -> Result<(), String> {
    let (sender, receiver) = oneshot::channel();
    app.run_on_main_thread(move || {
        // NSWorkspace opens the system-owned Notifications panel on the main thread.
        let _ = sender.send(unsafe { pepo_macos_open_notification_settings() });
    })
    .map_err(|_| "Could not open macOS Notification Settings.".to_owned())?;
    match receiver.await {
        Ok(true) => Ok(()),
        _ => Err("Could not open macOS Notification Settings.".into()),
    }
}

pub(super) fn play_notification_sound() {
    unsafe { pepo_macos_play_notification_sound() }
}
