use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex};
use std::thread::JoinHandle;

use tauri::{AppHandle, Manager, WebviewWindow};
use windows::core::{h, implement, IUnknown, Interface, Ref, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Win32::Foundation::{CLASS_E_NOAGGREGATION, E_POINTER};
use windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_ToastActivatorCLSID,
};
use windows::Win32::System::Com::StructuredStorage::{InitPropVariantFromCLSID, PROPVARIANT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoRegisterClassObject, CoRevokeClassObject, CoUninitialize,
    IClassFactory, IClassFactory_Impl, IPersistFile, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER,
    COINIT_MULTITHREADED, REGCLS_MULTIPLEUSE, STGM_READWRITE,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
    REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::Notifications::{
    INotificationActivationCallback, INotificationActivationCallback_Impl,
    NOTIFICATION_USER_INPUT_DATA,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, SetCurrentProcessExplicitAppUserModelID, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
};
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

use super::{handle_notification_activation, parse_action_payload};

const RELEASE_TOAST_ACTIVATOR_CLSID: GUID = GUID::from_u128(0x6b2f94e1_5c41_48d4_9e7c_3c2f8a104e21);
const DEV_TOAST_ACTIVATOR_CLSID: GUID = GUID::from_u128(0x9a4d62c3_1e85_4b7f_a13d_7e6b2c519f42);
const TOAST_ACTIVATED_ARG: &str = "--toast-activated";
const NOTIFICATION_ICON_BYTES: &[u8] = include_bytes!("../../icons/128x128.png");

#[derive(Clone, Debug, PartialEq, Eq)]
struct WindowsIdentity {
    aumid: String,
    display_name: &'static str,
    clsid: GUID,
    is_dev: bool,
}

impl WindowsIdentity {
    fn resolve(identifier: &str, exe_path: &Path) -> Self {
        let is_dev = cfg!(debug_assertions) || is_cargo_target_exe(exe_path);
        if is_dev {
            Self {
                aumid: format!("{identifier}.dev"),
                display_name: "Pepo (Dev)",
                clsid: DEV_TOAST_ACTIVATOR_CLSID,
                is_dev: true,
            }
        } else {
            Self {
                aumid: identifier.to_owned(),
                display_name: "Pepo",
                clsid: RELEASE_TOAST_ACTIVATOR_CLSID,
                is_dev: false,
            }
        }
    }
}

fn is_cargo_target_exe(exe_path: &Path) -> bool {
    let Some(parent) = exe_path.parent() else {
        return false;
    };
    let dir = parent.to_string_lossy().to_ascii_lowercase();
    dir.ends_with("\\target\\debug")
        || dir.ends_with("\\target\\release")
        || dir.ends_with("/target/debug")
        || dir.ends_with("/target/release")
}

fn format_clsid_braced(guid: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        guid.data1,
        guid.data2,
        guid.data3,
        guid.data4[0],
        guid.data4[1],
        guid.data4[2],
        guid.data4[3],
        guid.data4[4],
        guid.data4[5],
        guid.data4[6],
        guid.data4[7],
    )
}

fn format_local_server_command(exe_path: &Path) -> String {
    format!("\"{}\" {TOAST_ACTIVATED_ARG}", exe_path.display())
}

#[implement(INotificationActivationCallback)]
struct PepoToastActivator {
    app: AppHandle,
}

impl INotificationActivationCallback_Impl for PepoToastActivator_Impl {
    fn Activate(
        &self,
        _app_user_model_id: &PCWSTR,
        invoked_args: &PCWSTR,
        _data: *const NOTIFICATION_USER_INPUT_DATA,
        _count: u32,
    ) -> windows::core::Result<()> {
        let args = if invoked_args.is_null() {
            String::new()
        } else {
            unsafe { invoked_args.to_string().unwrap_or_default() }
        };
        let action = parse_action_payload(&args);
        handle_notification_activation(&self.app, action);
        Ok(())
    }
}

#[implement(IClassFactory)]
struct ToastActivatorFactory {
    app: AppHandle,
}

impl IClassFactory_Impl for ToastActivatorFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Ref<'_, IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if ppvobject.is_null() || riid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            *ppvobject = std::ptr::null_mut();
        }
        if punkouter.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let activator: IUnknown = PepoToastActivator {
            app: self.app.clone(),
        }
        .into();
        let hr: HRESULT = unsafe { activator.query(&*riid, ppvobject) };
        hr.ok()
    }

    fn LockServer(&self, _flock: windows::core::BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

struct ComServerGuard {
    shutdown: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for ComServerGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub(super) struct WindowsNotifications {
    aumid: String,
    _com_server: Mutex<ComServerGuard>,
}

impl WindowsNotifications {
    pub(super) fn send(
        &self,
        title: &str,
        body: &str,
        action_payload: Option<&str>,
        play_sound: bool,
    ) -> Result<(), String> {
        let xml = build_toast_xml(title, body, action_payload, play_sound)
            .map_err(|err| format!("Could not build Windows toast XML: {err}"))?;
        let toast = ToastNotification::CreateToastNotification(&xml)
            .map_err(|err| format!("Could not create Windows toast notification: {err}"))?;
        let notifier =
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(&self.aumid))
                .map_err(|err| format!("Could not create Windows toast notifier: {err}"))?;
        notifier
            .Show(&toast)
            .map_err(|err| format!("Could not show Windows toast notification: {err}"))
    }
}

pub(super) fn initialize(app: AppHandle) -> Option<WindowsNotifications> {
    let exe_path = match std::env::current_exe() {
        Ok(path) => path,
        Err(err) => {
            tracing::warn!("could not resolve current exe for Windows notifications: {err}");
            return None;
        }
    };
    let identity = WindowsIdentity::resolve(&app.config().identifier, &exe_path);

    unsafe {
        if let Err(err) = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(&identity.aumid)) {
            tracing::debug!("SetCurrentProcessExplicitAppUserModelID failed: {err}");
        }
    }

    let icon_path = ensure_notification_icon(&app);
    if let Err(err) = register_hkcu_aumid_and_com_server(&identity, &exe_path, icon_path.as_deref())
    {
        tracing::warn!("could not register Windows notification COM activator in HKCU: {err}");
        return None;
    }

    if !identity.is_dev {
        sync_user_start_menu_shortcut(&identity);
    }

    match start_com_server(app, identity.clsid) {
        Ok(guard) => Some(WindowsNotifications {
            aumid: identity.aumid,
            _com_server: Mutex::new(guard),
        }),
        Err(err) => {
            tracing::warn!("could not register Windows toast COM class object: {err}");
            None
        }
    }
}

pub(super) fn focus_window(window: &WebviewWindow) {
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn ensure_notification_icon(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_local_data_dir().ok()?;
    let path = dir.join("notification-icon.png");
    let up_to_date = std::fs::metadata(&path)
        .map(|meta| meta.len() == NOTIFICATION_ICON_BYTES.len() as u64)
        .unwrap_or(false);
    if !up_to_date {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&path, NOTIFICATION_ICON_BYTES).ok()?;
    }
    Some(path)
}

fn wide_nul_bytes(value: &str) -> Vec<u8> {
    value
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn write_hkcu_sz(subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
    let subkey_h = HSTRING::from(subkey);
    let mut key = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &subkey_h,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    if status.is_err() {
        return Err(format!("RegCreateKeyExW({subkey}) failed: {status:?}"));
    }

    let name_h = value_name.map(HSTRING::from);
    let name_ptr = name_h
        .as_ref()
        .map(|h| PCWSTR(h.as_ptr()))
        .unwrap_or(PCWSTR::null());
    let bytes = wide_nul_bytes(data);
    let set_status = unsafe { RegSetValueExW(key, name_ptr, None, REG_SZ, Some(&bytes)) };
    unsafe {
        let _ = RegCloseKey(key);
    }
    if set_status.is_err() {
        return Err(format!("RegSetValueExW({subkey}) failed: {set_status:?}"));
    }
    Ok(())
}

fn register_hkcu_aumid_and_com_server(
    identity: &WindowsIdentity,
    exe_path: &Path,
    icon_path: Option<&Path>,
) -> Result<(), String> {
    let clsid_str = format_clsid_braced(&identity.clsid);
    let aumid_key = format!("Software\\Classes\\AppUserModelId\\{}", identity.aumid);
    write_hkcu_sz(&aumid_key, Some("DisplayName"), identity.display_name)?;
    write_hkcu_sz(&aumid_key, Some("CustomActivator"), &clsid_str)?;
    if let Some(icon) = icon_path {
        let _ = write_hkcu_sz(&aumid_key, Some("IconUri"), &icon.to_string_lossy());
    }

    let local_server_key = format!("Software\\Classes\\CLSID\\{clsid_str}\\LocalServer32");
    let command = format_local_server_command(exe_path);
    write_hkcu_sz(&local_server_key, None, &command)?;
    Ok(())
}

fn sync_user_start_menu_shortcut(identity: &WindowsIdentity) {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return;
    };
    let programs = PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs");
    let candidates = [
        programs.join("Pepo.lnk"),
        programs.join("Pepo").join("Pepo.lnk"),
    ];
    for shortcut in candidates {
        if shortcut.is_file() {
            if let Err(err) = stamp_shortcut_properties(&shortcut, identity) {
                tracing::debug!(
                    path = %shortcut.display(),
                    "could not stamp toast activator properties on Start Menu shortcut: {err}"
                );
            }
        }
    }
}

fn stamp_shortcut_properties(shortcut: &Path, identity: &WindowsIdentity) -> Result<(), String> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let should_uninit = hr.is_ok();
        let result = (|| -> windows::core::Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let persist: IPersistFile = link.cast()?;
            let shortcut_h = HSTRING::from(shortcut.as_os_str());
            persist.Load(&shortcut_h, STGM_READWRITE)?;

            let store: IPropertyStore = link.cast()?;
            let aumid_prop = PROPVARIANT::from(identity.aumid.as_str());
            store.SetValue(&PKEY_AppUserModel_ID, &aumid_prop)?;
            let clsid_prop = InitPropVariantFromCLSID(&identity.clsid)?;
            store.SetValue(&PKEY_AppUserModel_ToastActivatorCLSID, &clsid_prop)?;
            store.Commit()?;
            persist.Save(&shortcut_h, true)?;
            Ok(())
        })();
        if should_uninit {
            CoUninitialize();
        }
        result.map_err(|err| err.to_string())
    }
}

fn start_com_server(app: AppHandle, clsid: GUID) -> Result<ComServerGuard, String> {
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    let (shutdown_tx, shutdown_rx) = mpsc::channel::<()>();

    let thread = std::thread::Builder::new()
        .name("pepo-toast-com".into())
        .spawn(move || unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            if hr.is_err() {
                let _ = ready_tx.send(Err(format!("CoInitializeEx failed: {hr:?}")));
                return;
            }
            let factory: IUnknown = ToastActivatorFactory { app }.into();
            let cookie = match CoRegisterClassObject(
                &clsid,
                &factory,
                CLSCTX_LOCAL_SERVER,
                REGCLS_MULTIPLEUSE,
            ) {
                Ok(cookie) => cookie,
                Err(err) => {
                    CoUninitialize();
                    let _ = ready_tx.send(Err(format!("CoRegisterClassObject failed: {err}")));
                    return;
                }
            };
            let _ = ready_tx.send(Ok(()));
            let _ = shutdown_rx.recv();
            let _ = CoRevokeClassObject(cookie);
            CoUninitialize();
        })
        .map_err(|err| format!("failed to spawn toast COM thread: {err}"))?;

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(ComServerGuard {
            shutdown: Some(shutdown_tx),
            thread: Some(thread),
        }),
        Ok(Err(err)) => {
            let _ = thread.join();
            Err(err)
        }
        Err(err) => {
            let _ = thread.join();
            Err(format!("toast COM thread exited unexpectedly: {err}"))
        }
    }
}

fn build_toast_xml(
    title: &str,
    body: &str,
    action_payload: Option<&str>,
    play_sound: bool,
) -> windows::core::Result<XmlDocument> {
    let doc = XmlDocument::new()?;
    let toast = doc.CreateElement(h!("toast"))?;
    toast.SetAttribute(h!("activationType"), h!("foreground"))?;
    if let Some(payload) = action_payload {
        toast.SetAttribute(h!("launch"), &HSTRING::from(payload))?;
    }

    let visual = doc.CreateElement(h!("visual"))?;
    let binding = doc.CreateElement(h!("binding"))?;
    binding.SetAttribute(h!("template"), h!("ToastGeneric"))?;

    let title_el = doc.CreateElement(h!("text"))?;
    title_el.SetAttribute(h!("id"), h!("1"))?;
    title_el.SetInnerText(&HSTRING::from(title))?;
    binding.AppendChild(&title_el)?;

    let body_el = doc.CreateElement(h!("text"))?;
    body_el.SetAttribute(h!("id"), h!("2"))?;
    body_el.SetInnerText(&HSTRING::from(body))?;
    binding.AppendChild(&body_el)?;

    visual.AppendChild(&binding)?;
    toast.AppendChild(&visual)?;

    if !play_sound {
        let audio = doc.CreateElement(h!("audio"))?;
        audio.SetAttribute(h!("silent"), h!("true"))?;
        toast.AppendChild(&audio)?;
    }

    doc.AppendChild(&toast)?;
    Ok(doc)
}

pub(super) fn play_notification_sound() {
    use windows::core::w;
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};

    // Respects the user's configured Windows Notification sound asynchronously without
    // falling back to a generic beep if Notification.Default is set to None.
    unsafe {
        let _ = PlaySoundW(
            w!("Notification.Default"),
            None,
            SND_ALIAS | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_distinct_dev_and_installed_identities() {
        assert!(is_cargo_target_exe(Path::new(
            r"C:\src\pepo\target\debug\pepo.exe"
        )));
        assert!(is_cargo_target_exe(Path::new(
            r"C:\src\pepo\target\release\pepo.exe"
        )));
        assert!(!is_cargo_target_exe(Path::new(
            r"C:\Users\alice\AppData\Local\Pepo\pepo.exe"
        )));
        assert_ne!(RELEASE_TOAST_ACTIVATOR_CLSID, DEV_TOAST_ACTIVATOR_CLSID);
        assert_eq!(
            format_clsid_braced(&RELEASE_TOAST_ACTIVATOR_CLSID),
            "{6B2F94E1-5C41-48D4-9E7C-3C2F8A104E21}"
        );
        assert_eq!(
            format_clsid_braced(&DEV_TOAST_ACTIVATOR_CLSID),
            "{9A4D62C3-1E85-4B7F-A13D-7E6B2C519F42}"
        );
    }

    #[test]
    fn quotes_local_server_command_for_paths_with_spaces() {
        let cmd = format_local_server_command(Path::new(r"C:\Program Files\Pepo Chat\pepo.exe"));
        assert_eq!(
            cmd,
            r#""C:\Program Files\Pepo Chat\pepo.exe" --toast-activated"#
        );
    }

    #[test]
    fn build_toast_xml_escapes_special_chars_and_sets_launch_and_sound() {
        let payload = r#"{"kind":"open_channel","provider":"twitch","channel_login":"maya","session_id":3,"sequence":7}"#;
        let doc = build_toast_xml(
            "A<B>&\"C\" mentioned you in #maya",
            "check <script> & 'quotes'",
            Some(payload),
            false,
        )
        .unwrap();
        let xml = doc.GetXml().unwrap().to_string();
        assert!(xml.contains(r#"activationType="foreground""#), "{xml}");
        assert!(xml.contains(r#"silent="true""#), "{xml}");
        assert!(xml.contains("&lt;script&gt;"), "{xml}");
        assert!(xml.contains("&amp;"), "{xml}");

        let root = doc.DocumentElement().unwrap();
        assert_eq!(
            root.GetAttribute(h!("launch")).unwrap().to_string(),
            payload
        );

        let loud_doc = build_toast_xml("Luna went live", "Stream title", None, true).unwrap();
        let loud_xml = loud_doc.GetXml().unwrap().to_string();
        assert!(!loud_xml.contains("<audio"), "{loud_xml}");
        assert_eq!(
            loud_doc
                .DocumentElement()
                .unwrap()
                .GetAttribute(h!("launch"))
                .unwrap()
                .to_string(),
            ""
        );
    }
}
