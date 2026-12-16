pub use pepo_internal::InternalBuildInfo;

#[cfg(internal_enabled)]
mod local {
    pub use pepo_internal::{apply_plugins, detect_language, setup};

    #[cfg(debug_assertions)]
    pub use pepo_internal::specta_builder;
}

#[cfg(not(internal_enabled))]
mod local {
    use super::InternalBuildInfo;

    pub fn apply_plugins<R: tauri::Runtime>(
        builder: tauri::Builder<R>,
        _build_info: InternalBuildInfo,
    ) -> tauri::Builder<R> {
        builder
    }

    pub fn setup(_app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
        Ok(())
    }

    #[allow(dead_code)]
    pub fn detect_language(
        _app_handle: tauri::AppHandle,
        _channel_login: &str,
        _message_id: &str,
        _text: &str,
    ) {
    }
}

pub use local::{apply_plugins, setup};

#[cfg(all(debug_assertions, internal_enabled))]
pub use local::specta_builder;
