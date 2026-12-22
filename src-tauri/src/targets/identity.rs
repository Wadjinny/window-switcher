//! Which app a window belongs to, and that app's name.

use std::{ffi::c_void, path::Path};

use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::HWND,
        Storage::EnhancedStorage::PKEY_AppUserModel_ID,
        System::Com::{CoTaskMemFree, StructuredStorage::PropVariantToStringAlloc},
        UI::Shell::{
            IShellItem,
            PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
            SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY,
        },
    },
};

use super::Target;

/// Use the same identity for enumerated cards and the foreground window.
pub(crate) fn target_key(target: &Target) -> String {
    app_key(&target.process_path, target.app_id.as_deref())
}

pub(crate) fn window_key(hwnd: HWND, path: &Path) -> String {
    app_key(path, app_user_model_id(hwnd).as_deref())
}

fn app_key(path: &Path, app_id: Option<&str>) -> String {
    // Chrome gives browser profiles distinct taskbar IDs. Group them by
    // executable, including windows without an ID. Installed web apps have
    // separate IDs (Chrome._crx_...) that must keep their own cards.
    let chrome = path
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("chrome.exe"));
    match app_id {
        Some(id) if chrome && (id == "Chrome" || id.starts_with("Chrome.UserData.")) => {
            format!("path:{}", path_key(path))
        }
        Some(id) => format!("aumid:{id}"),
        None => format!("path:{}", path_key(path)),
    }
}

pub(crate) fn app_user_model_id(hwnd: HWND) -> Option<String> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        let value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let text = PropVariantToStringAlloc(&value).ok()?;
        let id = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const c_void));
        id.filter(|value| !value.is_empty())
    }
}

pub(crate) fn app_display_name(app_id: &str) -> Option<String> {
    unsafe {
        let path = format!("shell:AppsFolder\\{app_id}");
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let text = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const c_void));
        text.filter(|value| !value.is_empty())
    }
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_ascii_lowercase()
}

pub(crate) fn fallback_name(target: &Target) -> String {
    target
        .process_path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("Application")
        .to_string()
}
