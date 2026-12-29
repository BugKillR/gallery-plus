//! What Windows does for the app: its own thumbnails, the Recycle Bin, File Explorer and folder choosers.

use crate::media::exists;
use kit::Pixels;
use kit::system::start_com;
use kit::windows::Win32::Foundation::{HWND, SIZE};
use kit::windows::Win32::Graphics::Gdi::*;
use kit::windows::Win32::System::Com::*;
use kit::windows::Win32::UI::Shell::Common::ITEMIDLIST;
use kit::windows::Win32::UI::Shell::*;
use kit::windows::core::{HSTRING, Result};
use std::mem::size_of;

/// The thumbnail File Explorer would show, already turned upright and at least about this large. Windows keeps these,
/// so a folder that was seen before is there at once. None if Windows has none for this kind of file.
pub fn thumbnail(path: &str, size: u32) -> Option<Pixels> {
    // SAFETY: the bitmap is given back after its points were copied.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let bitmap = item.GetImage(SIZE { cx: size as i32, cy: size as i32 }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let picture = points(bitmap);
        let _ = DeleteObject(bitmap.into());
        picture
    }
}

unsafe fn points(bitmap: HBITMAP) -> Option<Pixels> {
    // SAFETY: the buffer has room for every row that is asked for.
    unsafe {
        let mut about = BITMAP::default();
        if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut about).cast())) == 0 || about.bmWidth <= 0 || about.bmHeight == 0 { return None; }
        let (w, h) = (about.bmWidth as u32, about.bmHeight.unsigned_abs());
        let mut data = vec![0u8; w as usize * h as usize * 4];
        // Rows from top to bottom.
        let mut wanted = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let screen = GetDC(None);
        let rows = GetDIBits(screen, bitmap, 0, h, Some(data.as_mut_ptr().cast()), &mut wanted, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
        if rows as u32 != h { return None; }
        // Pictures without transparency often come with that part left empty.
        if data.iter().skip(3).step_by(4).all(|&alpha| alpha == 0) { for alpha in data.iter_mut().skip(3).step_by(4) { *alpha = 255; } }
        Some(Pixels { w, h, data })
    }
}

/// Moves files and folders to the Recycle Bin. Where there is none, as on most memory sticks, Windows itself asks before anything
/// is deleted for good. Returns what is really gone. Has to run on a thread of its own.
pub fn recycle(paths: &[String], owner: HWND) -> Vec<String> {
    let work = || -> Result<()> {
        // SAFETY: plain calls on live objects.
        unsafe {
            let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            work.SetOperationFlags(FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE)?;
            work.SetOwnerWindow(owner)?;
            let mut any = false;
            for path in paths {
                let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(path), None) else { continue };
                any |= work.DeleteItem(&item, None).is_ok();
            }
            // Reports a refusal as an error, but which files went is what counts.
            if any { work.PerformOperations()?; }
            Ok(())
        }
    };
    let _ = work();
    paths.iter().filter(|path| !exists(path)).cloned().collect()
}

/// A path the way File Explorer's own parts want it.
pub struct Place(pub *mut ITEMIDLIST);

impl Place {
    pub fn of(path: &str) -> Option<Place> {
        let mut list = std::ptr::null_mut();
        // SAFETY: the pointer is to a local, and what it gets is given back below.
        unsafe { SHParseDisplayName(&HSTRING::from(path), None, &mut list, 0, None).ok()?; }
        Some(Place(list))
    }
}

impl Drop for Place { fn drop(&mut self) { unsafe { CoTaskMemFree(Some(self.0 as _)); } } }

/// Opens File Explorer with the file chosen.
pub fn reveal(path: &str) {
    let path = path.to_owned();
    std::thread::spawn(move || {
        start_com();
        if let Some(place) = Place::of(&path) { unsafe { let _ = SHOpenFolderAndSelectItems(place.0, None, 0); } }
    });
}
