// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};

use windows::UI::Shell::{ITaskbarManagerDesktopAppSupportStatics, TaskbarManager};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    IPersistFile,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, IShellLinkW, KF_FLAG_CREATE, SHCNE_CREATE,
    SHCNE_DELETE, SHCNE_ID, SHCNF_PATHW, SHChangeNotify, SHGetKnownFolderPath, SetCurrentProcessExplicitAppUserModelID,
    ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, Result, factory, h};
use windows_future::{AsyncStatus, IAsyncOperation};

const APP_ID: &HSTRING = h!("DiscordPhoenix");
const SHORTCUT: &str = "Discord Phoenix.lnk";

pub fn claim_single_instance(title: &str) -> bool {
    unsafe {
        let mutex: Result<HANDLE> = CreateMutexW(None, true, h!("PhoenixPacker"));
        if mutex.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(window) = FindWindowW(PCWSTR::null(), &HSTRING::from(title)) {
                let _ = SetForegroundWindow(window);
            }
            return false;
        }
        let _ = SetCurrentProcessExplicitAppUserModelID(APP_ID);
    }
    true
}

fn known_folder(id: &GUID) -> Result<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None)?;
        let path = raw.to_hstring().to_os_string();
        CoTaskMemFree(Some(raw.0.cast::<c_void>()));
        Ok(path.into())
    }
}

pub fn local_app_data() -> Result<PathBuf> {
    known_folder(&FOLDERID_LocalAppData)
}

pub fn free_space(folder: &Path) -> Option<u64> {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

struct Com(bool);

impl Com {
    fn new() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn notify(event: SHCNE_ID, path: &Path) {
    unsafe { SHChangeNotify(event, SHCNF_PATHW, Some(HSTRING::from(path).as_ptr().cast()), None) };
}

fn create_shortcut(exe: &Path, shortcut: &Path) -> Result<()> {
    let target = HSTRING::from(exe);
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&target)?;
        link.SetIconLocation(&target, 0)?;
        link.SetDescription(h!("Discord Phoenix"))?;
        if let Some(folder) = exe.parent() {
            link.SetWorkingDirectory(&HSTRING::from(folder))?;
        }
        let properties: IPropertyStore = link.cast()?;
        properties.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(APP_ID.to_string().as_str()))?;
        properties.Commit()?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(shortcut), true)?;
    }
    notify(SHCNE_CREATE, shortcut);
    Ok(())
}

pub fn create_shortcuts(exe: &Path) -> Result<()> {
    let _com = Com::new();
    let menu = known_folder(&FOLDERID_Programs).and_then(|folder| create_shortcut(exe, &folder.join(SHORTCUT)));
    let desktop = known_folder(&FOLDERID_Desktop).and_then(|folder| create_shortcut(exe, &folder.join(SHORTCUT)));
    menu.and(desktop)
}

pub fn remove_shortcuts() {
    for id in [FOLDERID_Programs, FOLDERID_Desktop] {
        let Ok(folder) = known_folder(&id) else { continue };
        let shortcut = folder.join(SHORTCUT);
        if fs::remove_file(&shortcut).is_ok() {
            notify(SHCNE_DELETE, &shortcut);
        }
    }
}

#[derive(Default)]
pub enum TaskbarPin {
    #[default]
    Idle,
    Asking(IAsyncOperation<bool>),
    Pinned,
    Declined,
    Unavailable,
}

impl TaskbarPin {
    pub fn request() -> Self {
        fn ask() -> Result<Option<IAsyncOperation<bool>>> {
            factory::<TaskbarManager, ITaskbarManagerDesktopAppSupportStatics>()?;
            let manager = TaskbarManager::GetDefault()?;
            if !manager.IsSupported()? || !manager.IsPinningAllowed()? {
                return Ok(None);
            }
            manager.RequestPinCurrentAppAsync().map(Some)
        }
        match ask() {
            Ok(Some(operation)) => Self::Asking(operation),
            _ => Self::Unavailable,
        }
    }

    pub fn update(&mut self) {
        let Self::Asking(operation) = self else { return };
        *self = match operation.Status() {
            Ok(AsyncStatus::Started) => return,
            Ok(AsyncStatus::Completed) => match operation.GetResults() {
                Ok(true) => Self::Pinned,
                Ok(false) => Self::Declined,
                Err(_) => Self::Unavailable,
            },
            _ => Self::Unavailable,
        };
    }
}
