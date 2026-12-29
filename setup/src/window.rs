//! The setup's window.

use crate::page::{Act, Page, SIZE, Wish, too_old};
use kit::access::{self, Deed, Host, Thing, gather, key};
use kit::canvas::Graphics;
use kit::system::{blend_title_bar, choose_folder, is_down};
use kit::windows::Win32::Foundation::*;
use kit::windows::Win32::Graphics::Gdi::{GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, ValidateRect};
use kit::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use kit::windows::Win32::System::SystemInformation::{GetVersionExW, OSVERSIONINFOW};
use kit::windows::Win32::UI::Accessibility::UiaRootObjectId;
use kit::windows::Win32::UI::Controls::WM_MOUSELEAVE;
use kit::windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use kit::windows::Win32::UI::Input::KeyboardAndMouse::*;
use kit::windows::Win32::UI::WindowsAndMessaging::*;
use kit::windows::core::{PCWSTR, Result, w};
use kit::{Canvas, Rect};
use std::cell::RefCell;

const NAME: PCWSTR = w!("GalleryPlusSetup");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0);

pub struct Shell { pub page: Page, pub canvas: Canvas, pub window: HWND }

thread_local! { static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) }; }

fn with<R>(work: impl FnOnce(&mut Shell) -> R) -> Option<R> { SHELL.with(|shell| shell.try_borrow_mut().ok()?.as_mut().map(work)) }

impl Shell {
    fn paint(&mut self) {
        if self.page.paint(&mut self.canvas).and_then(|()| self.canvas.show()).is_ok() { return; }
        // The graphics card was taken away, for example by an update of its driver.
        let (size, scale) = (inside(self.canvas.scale), self.canvas.scale);
        if let Ok(canvas) = Graphics::open().and_then(|graphics| Canvas::new(graphics, Some(self.window), size, scale)) { self.canvas = canvas; self.page.dirty = true; }
    }
}

fn inside(scale: f32) -> (u32, u32) { ((SIZE.0 * scale).round() as u32, (SIZE.1 * scale).round() as u32) }

fn outside(scale: f32) -> (i32, i32) {
    let (w, h) = inside(scale);
    let mut r = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
    // SAFETY, for all of the window's code: plain calls with pointers to locals that outlive them, from the thread that owns the window.
    unsafe { let _ = AdjustWindowRectExForDpi(&mut r, STYLE, false, WS_EX_NOREDIRECTIONBITMAP, (scale * 96.0) as u32); }
    (r.right - r.left, r.bottom - r.top)
}

fn is_too_old() -> bool {
    let mut about = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    unsafe { GetVersionExW(&mut about).is_ok() && (about.dwMajorVersion, about.dwBuildNumber) < (10, 19041) }
}

pub fn run(page: Page) -> Result<()> {
    let page = if is_too_old() { too_old(page.installation) } else { page };
    unsafe {
        let module: HINSTANCE = GetModuleHandleW(None)?.into();
        let icon = |size| { let size = GetSystemMetrics(size); LoadImageW(Some(module), PCWSTR(1 as *const u16), IMAGE_ICON, size, size, LR_DEFAULTCOLOR).map(|icon| HICON(icon.0)).unwrap_or_default() };
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(on_message), hInstance: module, lpszClassName: NAME, hCursor: LoadCursorW(None, IDC_ARROW)?, hIcon: icon(SM_CXICON), hIconSm: icon(SM_CXSMICON), ..Default::default()
        };
        RegisterClassExW(&class);
        let window = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, NAME, w!("Gallery+ Setup"), STYLE, CW_USEDEFAULT, 0, 100, 100, None, None, Some(module), None)?;
        blend_title_bar(window);
        let scale = GetDpiForWindow(window) as f32 / 96.0;
        let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY), &mut about);
        let (work, (w, h)) = (about.rcWork, outside(scale));
        let _ = SetWindowPos(window, None, (work.left + work.right - w) / 2, (work.top + work.bottom - h) / 2, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        let canvas = Canvas::new(Graphics::open()?, Some(window), inside(scale), scale)?;
        SHELL.with(|shell| *shell.borrow_mut() = Some(Shell { page, canvas, window }));
        with(Shell::paint);
        let _ = ShowWindow(window, SW_SHOWDEFAULT);
        // An update is at work already.
        settle(window);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() { let _ = TranslateMessage(&message); DispatchMessageW(&message); }
        SHELL.with(|shell| shell.borrow_mut().take());
    }
    Ok(())
}

/// After every message: what the page wants done, and whether it goes on by itself.
fn settle(window: HWND) {
    let Some((wish, dirty, working)) = with(|shell| (shell.page.wish.take(), shell.page.dirty, shell.page.is_working())) else { return };
    unsafe {
        if dirty { let _ = InvalidateRect(Some(window), None, false); }
        if working { SetTimer(Some(window), 1, 15, None); } else { let _ = KillTimer(Some(window), 1); }
    }
    access::tell(|| with(|shell| shell.page.detail.clone()));
    match wish {
        Some(Wish::ChooseFolder(start)) => {
            let start = start.map(|start| start.display().to_string());
            if let Some(picked) = choose_folder(window, "Choose where to install Gallery+", start.as_deref()) { with(|shell| shell.page.choose(picked.as_ref())); settle(window); }
        }
        // Otherwise the button to open it is still there.
        Some(Wish::Launch) => if with(|shell| shell.page.installation.clone()).is_some_and(|installation| installation.launch()) { unsafe { let _ = DestroyWindow(window); } },
        Some(Wish::Close) => unsafe { let _ = DestroyWindow(window); },
        None => {}
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let place = |shell: &Shell| (lparam.0 as i16 as f32 / shell.canvas.scale, (lparam.0 >> 16) as i16 as f32 / shell.canvas.scale);
    let mut known = true;
    match message {
        WM_PAINT => { unsafe { let _ = ValidateRect(Some(window), None); } with(Shell::paint); }
        WM_ERASEBKGND => return LRESULT(1),
        WM_TIMER => { with(|shell| shell.page.tick()); }
        WM_GETOBJECT if lparam.0 as i32 == UiaRootObjectId => return access::answer(window, wparam, lparam, &Screen),
        WM_DPICHANGED => {
            let scale = (wparam.0 & 0xFFFF) as f32 / 96.0;
            with(|shell| { let _ = shell.canvas.resize(inside(scale), scale); shell.page.dirty = true; });
            // SAFETY: Windows hands over the place it suggests.
            let r = unsafe { *(lparam.0 as *const RECT) };
            unsafe { let _ = SetWindowPos(window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE); }
        }
        WM_MOUSEMOVE => {
            with(|shell| { let at = place(shell); shell.page.mouse_move(Some(at)); });
            unsafe { let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 }); }
        }
        WM_MOUSELEAVE => { with(|shell| shell.page.mouse_move(None)); }
        WM_LBUTTONDOWN => { with(|shell| { let (x, y) = place(shell); shell.page.mouse_down(x, y); }); unsafe { SetCapture(window); } }
        WM_LBUTTONUP => { unsafe { let _ = ReleaseCapture(); } with(|shell| { let (x, y) = place(shell); shell.page.mouse_up(x, y); }); }
        WM_SETCURSOR if lparam.0 & 0xFFFF == HTCLIENT as isize => {
            let hand = with(|shell| shell.page.hot.is_some()) == Some(true);
            unsafe { if let Ok(cursor) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) { SetCursor(Some(cursor)); } }
            return LRESULT(1);
        }
        WM_KEYDOWN => { with(|shell| match VIRTUAL_KEY(wparam.0 as u16) {
            VK_TAB => shell.page.tab(is_down(VK_SHIFT)),
            VK_RETURN => shell.page.enter(),
            VK_SPACE => shell.page.space(),
            VK_ESCAPE => shell.page.close(),
            _ => known = false,
        }); }
        WM_CLOSE => { with(|shell| shell.page.close()); }
        WM_DESTROY => { access::close(window); unsafe { PostQuitMessage(0); } }
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    if !known { return unsafe { DefWindowProcW(window, message, wparam, lparam) }; }
    settle(window);
    LRESULT(0)
}

/// What a screen reader gets to know.
pub struct Screen;

impl Screen {
    fn act_of(&self, shell: &Shell, thing: i32) -> Option<Act> { shell.page.zones.iter().find(|zone| key(&zone.act) == thing).map(|zone| zone.act) }
    fn wake(&self, shell: &mut Shell) { shell.page.dirty = true; unsafe { let _ = PostMessageW(Some(shell.window), WM_TIMER, WPARAM(1), LPARAM(0)); } }
}

impl Host for Screen {
    fn things(&self) -> Vec<Thing> {
        with(|shell| {
            // What the app says comes before what can be answered.
            let mut things = gather(&shell.canvas, &shell.page.zones.iter().collect::<Vec<_>>(), |_| true);
            things.sort_by(|one, other| one.rect.y.total_cmp(&other.rect.y));
            things
        }).unwrap_or_default()
    }
    fn focused(&self) -> Option<i32> { with(|shell| shell.page.focus.filter(|act| shell.page.zones.iter().any(|zone| zone.act == *act)).map(|act| key(&act))).flatten() }
    fn size(&self) -> Option<(Rect, f32)> { with(|shell| (shell.canvas.area(), shell.canvas.scale)) }
    fn act(&self, thing: i32, deed: Deed) -> bool {
        with(|shell| {
            let act = self.act_of(shell, thing)?;
            match deed { Deed::Focus => shell.page.focus = Some(act), Deed::Run | Deed::Choose => shell.page.run(act), _ => {} }
            self.wake(shell);
            Some(())
        }).flatten().is_some()
    }
    fn words(&self, _: i32) -> Option<String> { None }
    fn part(&self, _: i32) -> Option<f64> { None }
    fn listen(&self) { with(|shell| if shell.canvas.said.borrow().is_none() { *shell.canvas.said.borrow_mut() = Some(Vec::new()); self.wake(shell); }); }
}

/// Puts a page into a window that is never shown, so that the checks can use it the way Windows does.
#[cfg(test)]
pub fn hidden(page: Page, canvas: Canvas) -> HWND {
    unsafe {
        let module: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(on_hidden), hInstance: module, lpszClassName: w!("GalleryPlusSetupChecks"), ..Default::default() });
        let window = CreateWindowExW(WINDOW_EX_STYLE(0), w!("GalleryPlusSetupChecks"), w!("Checks"), WINDOW_STYLE(0), 0, 0, 704, 402, Some(HWND_MESSAGE), None, Some(module), None).unwrap();
        SHELL.with(|shell| *shell.borrow_mut() = Some(Shell { page, canvas, window }));
        window
    }
}

/// Like the real one, but it draws right away, as a window that isn't shown never has to.
#[cfg(test)]
unsafe extern "system" fn on_hidden(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let result = unsafe { on_message(window, message, wparam, lparam) };
    if message != WM_DESTROY { with(|shell| if shell.page.dirty { shell.page.paint(&mut shell.canvas).unwrap(); }); }
    result
}

/// Looks at the page in that window.
#[cfg(test)]
pub fn look<R>(work: impl FnOnce(&mut Shell) -> R) -> Option<R> { with(work) }
