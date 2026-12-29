//! Windows shortcuts (.lnk).

use kit::windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ};
use kit::windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use kit::windows::core::{HSTRING, Interface, Result};
use std::path::{Path, PathBuf};

pub fn create(file: &Path, target: &Path, about: &str) -> Result<()> {
    // SAFETY, here and below: plain calls on live objects with texts that outlive them.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target))?;
        if let Some(folder) = target.parent() { link.SetWorkingDirectory(&HSTRING::from(folder))?; }
        link.SetIconLocation(&HSTRING::from(target), 0)?;
        link.SetDescription(&HSTRING::from(about))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(file), true)
    }
}

/// The program a shortcut opens. None if there is no such shortcut.
pub fn target(file: &Path) -> Option<PathBuf> {
    if !file.is_file() { return None; }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(file), STGM_READ).ok()?;
        let mut path = [0u16; 1024];
        link.GetPath(&mut path, std::ptr::null_mut(), 0).ok()?;
        let end = path.iter().position(|&unit| unit == 0)?;
        (end > 0).then(|| PathBuf::from(String::from_utf16_lossy(&path[..end])))
    }
}
