use tauri::{Manager, Runtime, WebviewWindow, WebviewWindowBuilder};

pub const BACKGROUND_COLOR: tauri::webview::Color = tauri::webview::Color(20, 26, 39, 255);

pub fn configure<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    #[cfg(target_os = "linux")]
    let builder = builder.theme(Some(tauri::Theme::Dark));
    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Transparent)
        .accept_first_mouse(true);
    builder.background_color(BACKGROUND_COLOR)
}

pub fn configure_compact<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    #[cfg(target_os = "linux")]
    let builder = builder.theme(Some(tauri::Theme::Dark));
    #[cfg(target_os = "macos")]
    let builder = builder
        .decorations(true)
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .accept_first_mouse(true);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.decorations(false);
    builder.background_color(BACKGROUND_COLOR)
}

#[cfg(target_os = "macos")]
fn run_on_macos_main(
    window: &WebviewWindow,
    apply: impl FnOnce(&objc2_app_kit::NSWindow) + Send + 'static,
) {
    let target = window.clone();
    let task = move || {
        if let Ok(handle) = target.ns_window() {
            unsafe {
                let ns_window = &*(handle as *mut objc2_app_kit::NSWindow);
                apply(ns_window);
            }
        }
    };
    if objc2::MainThreadMarker::new().is_some() {
        task();
    } else {
        let _ = window.run_on_main_thread(task);
    }
}

#[cfg(target_os = "macos")]
unsafe fn apply_macos_background(window: &objc2_app_kit::NSWindow) {
    use objc2_app_kit::NSColor;

    let color = NSColor::colorWithRed_green_blue_alpha(
        f64::from(BACKGROUND_COLOR.0) / 255.0,
        f64::from(BACKGROUND_COLOR.1) / 255.0,
        f64::from(BACKGROUND_COLOR.2) / 255.0,
        1.0,
    );
    window.setBackgroundColor(color.downcast_ref());
}

pub fn apply(_window: &WebviewWindow) {
    #[cfg(target_os = "macos")]
    run_on_macos_main(_window, |window| unsafe {
        apply_macos_background(window);
    });

    #[cfg(target_os = "windows")]
    if let Ok(hwnd) = _window.hwnd() {
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
        };

        unsafe {
            let use_dark_mode: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &use_dark_mode as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );

            let caption_color = COLORREF(
                u32::from(BACKGROUND_COLOR.0)
                    | (u32::from(BACKGROUND_COLOR.1) << 8)
                    | (u32::from(BACKGROUND_COLOR.2) << 16),
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                &caption_color as *const COLORREF as *const std::ffi::c_void,
                std::mem::size_of::<COLORREF>() as u32,
            );
        }
    }
}

pub fn apply_compact(_window: &WebviewWindow) {
    #[cfg(target_os = "macos")]
    run_on_macos_main(_window, |window| unsafe {
        use objc2_app_kit::NSWindowButton;

        apply_macos_background(window);
        for kind in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(button) = window.standardWindowButton(kind) {
                button.setHidden(true);
            }
        }
    });

    #[cfg(target_os = "windows")]
    if let Ok(hwnd) = _window.hwnd() {
        use windows::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_ROUND, DWM_WINDOW_CORNER_PREFERENCE,
        };

        unsafe {
            let use_dark_mode: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &use_dark_mode as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );

            let corner_preference: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_preference as *const DWM_WINDOW_CORNER_PREFERENCE
                    as *const std::ffi::c_void,
                std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
            );
        }
    }
}
