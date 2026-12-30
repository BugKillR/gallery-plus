//! Small things only Windows can do.

use std::mem::size_of_val;
use std::path::PathBuf;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, HSTRING, PCWSTR, Result, w};

/// Paints Windows' title bar in the page's black. The app's name is in the window itself, so it isn't repeated above.
pub fn blend_title_bar(window: HWND) {
    let set = |what, value: u32| {
        // Versions of Windows that don't know these simply keep their own title bar.
        // SAFETY: the pointer is to a local of exactly the size given.
        unsafe { let _ = DwmSetWindowAttribute(window, what, (&raw const value).cast(), size_of_val(&value) as u32); }
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    set(DWMWA_CAPTION_COLOR, 0x000A0A0A);
    set(DWMWA_BORDER_COLOR, 0x002E2E2E);
    let no_name_or_icon = WTA_OPTIONS { dwFlags: WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON, dwMask: WTNCA_NODRAWCAPTION | WTNCA_NODRAWICON };
    // SAFETY: as above.
    unsafe { let _ = SetWindowThemeAttribute(window, WTA_NONCLIENT, (&raw const no_name_or_icon).cast(), size_of_val(&no_name_or_icon) as u32); }
}

/// Has to be called once on every thread that talks to Windows' larger parts. Many of them only work on this older kind of thread.
pub fn start_com() { unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE); } }

pub fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: Windows hands over a text that is given back right after it was copied.
    unsafe {
        let text = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok().filter(|path| !path.is_empty()).map(PathBuf::from);
        CoTaskMemFree(Some(text.0 as _));
        path
    }
}

/// Whether the user wants things to move. Some switch that off in Windows.
pub fn moves() -> bool {
    let mut on = windows::core::BOOL(1);
    // SAFETY: the pointer is to a local of the size this question answers with.
    unsafe { let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)); }
    on.as_bool()
}

pub fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: no pointers.
    unsafe { GetKeyState(key.0 as i32) < 0 }
}

pub fn say(owner: Option<HWND>, text: &str, title: &str) {
    // SAFETY: both texts outlive the call.
    unsafe { MessageBoxW(owner, &HSTRING::from(text), &HSTRING::from(title), MB_OK | MB_ICONINFORMATION); }
}

/// The clipboard, open for as long as this is kept.
pub struct Clipboard(());

impl Clipboard {
    /// None while another program is using it.
    pub fn open(window: HWND) -> Option<Clipboard> {
        for attempt in 0..5 {
            if attempt > 0 { std::thread::sleep(std::time::Duration::from_millis(20)); }
            // SAFETY: no pointers.
            if unsafe { OpenClipboard(Some(window)) }.is_ok() { return Some(Clipboard(())); }
        }
        None
    }

    pub fn clear(&self) { unsafe { let _ = EmptyClipboard(); } }

    pub fn put(&self, format: u32, data: &[u8]) -> Result<()> {
        // SAFETY: the memory is as large as what is copied into it. After a success it belongs to Windows.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
            let place = GlobalLock(memory);
            if place.is_null() { let _ = GlobalFree(Some(memory)); return Err(windows::core::Error::from_thread()); }
            std::ptr::copy_nonoverlapping(data.as_ptr(), place.cast(), data.len());
            let _ = GlobalUnlock(memory);
            if let Err(error) = SetClipboardData(format, Some(HANDLE(memory.0))) { let _ = GlobalFree(Some(memory)); return Err(error); }
            Ok(())
        }
    }

    pub fn get(&self, format: u32) -> Option<Vec<u8>> {
        // SAFETY: the memory is only read while it is locked, and no further than it goes.
        unsafe {
            let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
            let place = GlobalLock(memory);
            if place.is_null() { return None; }
            let data = std::slice::from_raw_parts(place.cast::<u8>(), GlobalSize(memory)).to_vec();
            let _ = GlobalUnlock(memory);
            Some(data)
        }
    }

    pub fn has(format: u32) -> bool { unsafe { IsClipboardFormatAvailable(format) }.is_ok() }

    pub fn put_text(&self, text: &str) -> Result<()> {
        let data: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        self.put(CF_UNICODETEXT.0 as u32, &data)
    }

    pub fn text(&self) -> Option<String> {
        let data = self.get(CF_UNICODETEXT.0 as u32)?;
        let words: Vec<u16> = data.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).take_while(|&letter| letter != 0).collect();
        Some(String::from_utf16_lossy(&words))
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) { unsafe { let _ = CloseClipboard(); } }
}

/// Puts words on the clipboard. False while another program is using it.
pub fn copy_text(window: HWND, text: &str) -> bool {
    let Some(clipboard) = Clipboard::open(window) else { return false };
    clipboard.clear();
    clipboard.put_text(text).is_ok()
}

/// A path for Windows, which has to be told when one is longer than it was once allowed to be.
pub fn wide(path: &str) -> HSTRING {
    if path.len() < 240 || path.starts_with(r"\\?\") { return HSTRING::from(path); }
    HSTRING::from(match path.strip_prefix(r"\\") { Some(share) => format!(r"\\?\UNC\{share}"), None => format!(r"\\?\{path}") })
}

/// Opens a file in the program Windows uses for it, or a folder in File Explorer. False if there is none.
pub fn open(path: &str) -> bool {
    // SAFETY: the text outlives the call. A number above 32 means that it worked.
    unsafe { ShellExecuteW(None, w!("open"), &wide(path), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL).0 as usize > 32 }
}

/// Whether Windows opens this kind of file with the program that is running.
pub fn opens_with_us(path: &str) -> bool {
    let Some(kind) = std::path::Path::new(path).extension().and_then(|kind| kind.to_str()) else { return false };
    let (mut app, mut length) = ([0u16; 1024], 1024);
    // SAFETY: the texts outlive the call, and the length is that of the buffer.
    let found = unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, &wide(&format!(".{kind}")), PCWSTR::null(), Some(crate::windows::core::PWSTR(app.as_mut_ptr())), &mut length) };
    let app = String::from_utf16_lossy(&app[..(length as usize).saturating_sub(1).min(app.len())]);
    found.is_ok() && std::env::current_exe().is_ok_and(|own| own.to_string_lossy().eq_ignore_ascii_case(&app))
}

/// Lets the user choose which program opens a file.
pub fn open_with(path: &str) -> bool {
    // SAFETY: as above.
    unsafe { ShellExecuteW(None, w!("openas"), &wide(path), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL).0 as usize > 32 }
}

/// Lets the user choose a folder. None if they changed their mind.
pub fn choose_folder(owner: HWND, title: &str, start: Option<&str>) -> Option<String> {
    // SAFETY: plain calls on live objects. The text is given back after it was copied.
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetOptions(dialog.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
        let _ = dialog.SetTitle(&HSTRING::from(title));
        if let Some(start) = start && let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start), None) { let _ = dialog.SetFolder(&item); }
        dialog.Show(Some(owner)).ok()?;
        let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as _));
        path
    }
}

/// What went wrong, for people.
pub fn why(error: &std::io::Error) -> String {
    match error.raw_os_error() {
        Some(2 | 3) => "It is no longer there.".into(),
        Some(5) => "Windows doesn't allow it.".into(),
        Some(19) => "The drive is write-protected.".into(),
        Some(21 | 1167) => "The drive isn't connected.".into(),
        Some(32 | 33) => "Another program is using it.".into(),
        Some(39 | 112) => "The drive is full.".into(),
        Some(80 | 183) => "Something with this name is already there.".into(),
        Some(206) => "The name would be too long.".into(),
        Some(code) => { let text = error.to_string(); text.strip_suffix(&format!(" (os error {code})")).unwrap_or(&text).to_owned() }
        None => error.to_string(),
    }
}
