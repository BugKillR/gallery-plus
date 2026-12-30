//! The window itself: what Windows tells it goes to the app, and what the app wants done outside of it happens here.

use crate::access;
use crate::app::{Act, AfterEvent, App, Scope, Tile};
use crate::data::Data;
use crate::desk::Post;
use crate::draw;
use crate::files::{Effect, Goal, effect_of, unpack};
use crate::input::{Button, Grab, Held};
use crate::shell::Place;
use crate::update;
use crate::words::count;
use kit::canvas::Graphics;
use kit::system::{blend_title_bar, choose_folder, is_down, moves, open, open_with, opens_with_us, say};
use kit::ui::Role;
use kit::windows::Win32::Foundation::*;
use kit::windows::Win32::Graphics::Gdi::{GetMonitorInfoW, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow, ScreenToClient, ValidateRect};
use kit::windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use kit::windows::Win32::System::DataExchange::COPYDATASTRUCT;
use kit::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use kit::windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use kit::windows::Win32::System::Ole::*;
use kit::windows::Win32::System::Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, SetThreadExecutionState};
use kit::windows::Win32::System::Threading::{GetStartupInfoW, STARTF_USEPOSITION, STARTUPINFOW};
use kit::windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use kit::windows::Win32::UI::Accessibility::UiaRootObjectId;
use kit::windows::Win32::UI::Controls::WM_MOUSELEAVE;
use kit::windows::Win32::UI::HiDpi::GetDpiForWindow;
use kit::windows::Win32::UI::Input::Ime::*;
use kit::windows::Win32::UI::Input::KeyboardAndMouse::*;
use kit::windows::Win32::UI::Shell::{BHID_DataObject, CLSID_DragDropHelper, IDropTargetHelper, IShellItemArray, SHCreateShellItemArrayFromIDLists, SHDoDragDrop};
use kit::windows::Win32::UI::WindowsAndMessaging::*;
use kit::windows::core::{HSTRING, PCWSTR, Ref, Result, implement, w};
use kit::Canvas;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

const NAME: PCWSTR = w!("GalleryPlus");
const TIMER: usize = 1;

pub struct Shell { pub app: App, pub canvas: Canvas, title: String, clicks: (u32, Instant, (f32, f32), Option<Button>), tracked: bool, broken: u32,
    /// Where the window was before it filled the screen, and whether the screen may not go dark.
    before: Option<WINDOWPLACEMENT>, awake: bool,
    /// Whether the app holds on to the mouse. While the window is moved or resized, Windows does, and must not be disturbed.
    caught: bool }

/// Marks what one window of the app tells another one: which photo to open.
const OPEN: usize = 0x47_50_31;

thread_local! { static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) }; }

/// Works with the app. None while something else already does, which only happens when Windows calls back in the middle of it.
pub fn with<R>(work: impl FnOnce(&mut Shell) -> R) -> Option<R> { SHELL.with(|shell| shell.try_borrow_mut().ok()?.as_mut().map(work)) }

impl Shell {
    /// Draws, and starts the graphics card again if it was taken away, for example by an update of its driver.
    fn paint(&mut self) {
        let done = draw::paint(&mut self.app, &mut self.canvas).and_then(|()| self.canvas.show());
        let Err(error) = done else { self.broken = 0; return };
        self.app.data.log(&format!("Drawing failed: {} {}", error.code(), error.message()));
        self.broken += 1;
        self.app.dirty = self.broken < 5;
        let (window, scale) = (self.app.window, self.canvas.scale);
        // What was on the old one is gone.
        self.app.lose_pictures();
        if let Ok(canvas) = Graphics::open().and_then(|graphics| Canvas::new(graphics, Some(window), client_size(window), scale)) { self.canvas = canvas; }
    }

    fn place(&self, lparam: LPARAM) -> (f32, f32) { (lparam.0 as i16 as f32 / self.canvas.scale, (lparam.0 >> 16) as i16 as f32 / self.canvas.scale) }

    fn press(&mut self, button: Button, lparam: LPARAM) {
        let (x, y) = self.place(lparam);
        let (before, when, at, which) = self.clicks;
        let (time, w) = unsafe { (Duration::from_millis(GetDoubleClickTime() as u64), GetSystemMetrics(SM_CXDOUBLECLK) as f32) };
        let again = which == Some(button) && when.elapsed() < time && (x - at.0).abs() <= w && (y - at.1).abs() <= w;
        let clicks = if again { before + 1 } else { 1 };
        self.clicks = (clicks, Instant::now(), (x, y), Some(button));
        if self.app.mouse_down(x, y, button, clicks, held(), Some(&self.canvas)) { unsafe { SetCapture(self.app.window); } self.caught = true; }
    }

    /// The mouse pointer for what is below it.
    fn cursor(&self) -> PCWSTR {
        // Windows' own signs for scrolling by itself, which have no names.
        const SCROLL: [u16; 3] = [32652, 32655, 32656];
        if let Some(auto) = &self.app.auto { return PCWSTR(SCROLL[if auto.speed == 0.0 { 0 } else if auto.speed < 0.0 { 1 } else { 2 }] as usize as *const u16); }
        if matches!(self.app.grab, Some(Grab::Stage)) { return if self.app.large.dragging { IDC_SIZEALL } else { IDC_ARROW }; }
        if matches!(self.app.grab, Some(Grab::Cutout(..))) || self.app.grab.is_none() && self.app.hot == Some(Act::Cutout) { return IDC_SIZEALL; }
        if matches!(self.app.grab, Some(Grab::Edge(..))) || self.app.grab.is_none() && matches!(self.app.hot, Some(Act::Edge(_))) { return IDC_SIZEWE; }
        match self.app.hot.as_ref().and_then(|act| self.app.zone(act)) { Some(zone) if zone.role == Role::Field => IDC_IBEAM, Some(zone) if zone.hand => IDC_HAND, _ => IDC_ARROW }
    }

    fn show_cursor(&self) { unsafe {
        if self.app.quiet { SetCursor(None); return; }
        if let Ok(cursor) = LoadCursorW(None, self.cursor()).or_else(|_| LoadCursorW(None, IDC_SIZENS)) { SetCursor(Some(cursor)); } } }
}

fn held() -> Held { Held { ctrl: is_down(VK_CONTROL), shift: is_down(VK_SHIFT), alt: is_down(VK_MENU) } }

fn client_size(window: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    unsafe { let _ = GetClientRect(window, &mut r); }
    (r.right.max(1) as u32, r.bottom.max(1) as u32)
}

pub fn run(data: Data, folder: Option<String>) -> Result<()> {
    let graphics = Graphics::start();
    let post = Post::default();
    let mut app = App::new(data, post.clone());
    app.start(folder);
    // SAFETY, for all of the window's code: plain calls with pointers to locals that outlive them, from the thread that owns the window.
    unsafe {
        OleInitialize(None)?;
        let module: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(on_message), hInstance: module, lpszClassName: NAME, hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: icon(module, SM_CXICON), hIconSm: icon(module, SM_CXSMICON), ..Default::default()
        };
        RegisterClassExW(&class);
        let window = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, NAME, w!("Gallery+"), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, 0, 100, 100, None, None, Some(module), None)?;
        blend_title_bar(window);
        let scale = GetDpiForWindow(window) as f32 / 96.0;
        // Whoever starts the app may say where it goes and how it is shown, as with any window. Otherwise it is in the middle of the main screen.
        let mut wish = STARTUPINFOW::default();
        GetStartupInfoW(&mut wish);
        let start = if wish.dwFlags.contains(STARTF_USEPOSITION) { POINT { x: wish.dwX as i32, y: wish.dwY as i32 } } else { POINT::default() };
        let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromPoint(start, MONITOR_DEFAULTTOPRIMARY), &mut about);
        let work = about.rcWork;
        let (all_w, all_h) = ((work.right - work.left) as f32, (work.bottom - work.top) as f32);
        let (w, h) = ((1440.0 * scale).min(all_w * 0.95) as i32, (880.0 * scale).min(all_h * 0.95) as i32);
        let _ = SetWindowPos(window, None, work.left + (all_w as i32 - w) / 2, work.top + (all_h as i32 - h) / 2, w, h, SWP_NOZORDER | SWP_NOACTIVATE);

        app.window = window;
        post.aim(window);
        let graphics = graphics.join().unwrap_or_else(|_| Graphics::open())?;
        let canvas = Canvas::new(graphics, Some(window), client_size(window), scale)?;
        SHELL.with(|shell| *shell.borrow_mut() = Some(Shell { app, canvas, title: String::new(), clicks: (0, Instant::now(), (0.0, 0.0), None), tracked: false, broken: 0, before: None, awake: false, caught: false }));

        // Waits a moment for the folder, so that the window doesn't open empty.
        while with(|shell| { shell.app.pump(); shell.app.tick(); shell.app.is_holding() }) == Some(true) { MsgWaitForMultipleObjects(None, false, 5, QS_ALLINPUT); }
        let target: IDropTarget = Dropping { files: RefCell::default(), helper: CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok() }.into();
        let _ = RegisterDragDrop(window, &target);
        with(Shell::paint);
        let _ = ShowWindow(window, SW_SHOWDEFAULT);
        settle(window);
        // Not when Windows was only asked to open a photo.
        if update::is_installed() { with(|shell| if !shell.app.is_visit() { shell.app.look_for_update(); }); }

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        SHELL.with(|shell| shell.borrow_mut().take());
        OleUninitialize();
    }
    Ok(())
}

unsafe fn icon(module: HINSTANCE, size: SYSTEM_METRICS_INDEX) -> HICON {
    unsafe {
        let size = GetSystemMetrics(size);
        LoadImageW(Some(module), PCWSTR(1 as *const u16), IMAGE_ICON, size, size, LR_DEFAULTCOLOR).map(|icon| HICON(icon.0)).unwrap_or_default()
    }
}

/// Lets a window that is open already show a photo, with the same data. False if there is none that takes it.
pub fn hand_over(data: &str, photo: &str) -> bool {
    let text: Vec<u16> = format!("{data}\0{photo}").encode_utf16().collect();
    let load = COPYDATASTRUCT { dwData: OPEN, cbData: (text.len() * 2) as u32, lpData: text.as_ptr() as *mut _ };
    let mut last = None;
    // SAFETY: the text outlives the calls, which wait for their answers.
    unsafe {
        while let Ok(window) = FindWindowExW(None, last, NAME, None) {
            last = Some(window);
            // Only who was just clicked may bring a window to the front, and passes that on here.
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            let _ = AllowSetForegroundWindow(process);
            let mut taken = 0;
            SendMessageTimeoutW(window, WM_COPYDATA, WPARAM(0), LPARAM(&load as *const _ as isize), SMTO_ABORTIFHUNG, 1000, Some(&mut taken));
            if taken == 1 { return true; }
        }
    }
    false
}

/// Another start of the app has a photo to open. False if this isn't the right window for it.
fn take_over(window: HWND, lparam: LPARAM) -> bool {
    // SAFETY: Windows hands over a copy that lasts as long as the message, with its true size.
    let text = unsafe {
        let Some(load) = (lparam.0 as *const COPYDATASTRUCT).as_ref().filter(|load| load.dwData == OPEN && !load.lpData.is_null() && load.cbData < 1 << 17) else { return false };
        String::from_utf16_lossy(std::slice::from_raw_parts(load.lpData as *const u16, load.cbData as usize / 2))
    };
    let Some((data, photo)) = text.split_once('\0') else { return false };
    if with(|shell| crate::media::is_same(data, &shell.app.data.folder) && shell.app.open_photo(photo)) != Some(true) { return false; }
    unsafe { if IsIconic(window).as_bool() { let _ = ShowWindow(window, SW_RESTORE); } let _ = SetForegroundWindow(window); }
    true
}

/// Fills the whole screen that the window is on, or puts it back where it was.
fn fill_screen(window: HWND, full: bool) {
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_STYLE);
        if full {
            let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(window, &mut place);
            let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut about);
            with(|shell| shell.before = Some(place));
            SetWindowLongPtrW(window, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW.0 as isize));
            let r = about.rcMonitor;
            let _ = SetWindowPos(window, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
        } else if let Some(place) = with(|shell| shell.before.take()).flatten() {
            SetWindowLongPtrW(window, GWL_STYLE, style | WS_OVERLAPPEDWINDOW.0 as isize);
            let _ = SetWindowPlacement(window, &place);
            let _ = SetWindowPos(window, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
        }
    }
}

/// After every message: what the app wants outside of itself, and when it has to be drawn or woken again.
fn settle(window: HWND) {
    let full = with(|shell| (shell.app.full != shell.before.is_some()).then_some(shell.app.full)).flatten();
    if let Some(full) = full { fill_screen(window, full); }
    let Some((after, next, title)) = with(|shell| {
        let app = &mut shell.app;
        // Nobody touches the mouse while watching, and the screen stays on anyway.
        let awake = app.slides || app.large.is_playing();
        if awake != shell.awake { shell.awake = awake; unsafe { SetThreadExecutionState(if awake { ES_CONTINUOUS | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS }); } }
        let title = match app.title() { name if name.is_empty() => "Gallery+".to_owned(), name => format!("{name} - Gallery+") };
        let changed = shell.title != title;
        if changed { shell.title.clone_from(&title); }
        unsafe {
            if app.dirty || app.moving { let _ = InvalidateRect(Some(window), None, false); }
            if shell.caught && app.auto.is_none() && app.grab.is_none() { shell.caught = false; if GetCapture() == window { let _ = ReleaseCapture(); } }
        }
        (std::mem::take(&mut app.after), app.next_timer(), changed.then_some(title))
    }) else { return };
    unsafe {
        if let Some(title) = title { let _ = SetWindowTextW(window, &HSTRING::from(title)); }
        match next {
            Some(at) => { SetTimer(Some(window), TIMER, (at.saturating_duration_since(Instant::now()).as_millis() as u32 + 1).max(1), None); }
            None => { let _ = KillTimer(Some(window), TIMER); }
        }
    }
    access::tell();
    for event in after { outside(window, event); }
}

/// Things that take over for a while. The app isn't in use meanwhile, so that it goes on working behind them.
fn outside(window: HWND, event: AfterEvent) {
    match event {
        AfterEvent::ChooseFolder => {
            let start = with(|shell| shell.app.folder.clone());
            if let Some(folder) = choose_folder(window, "Choose a folder with photos", start.as_deref()) { with(|shell| shell.app.open_folder(&folder, None)); }
        }
        AfterEvent::ChoosePeople => {
            let start = with(|shell| shell.app.folder.clone());
            if let Some(folder) = choose_folder(window, "Choose a folder to look for people in", start.as_deref()) { with(|shell| shell.app.add_people_folder(folder)); }
        }
        AfterEvent::SendTo { shots, moving } => {
            let start = with(|shell| shell.app.folder.clone());
            let title = format!("Choose where to {} {}", if moving { "move" } else { "copy" }, count(shots.len(), "photo"));
            if let Some(target) = choose_folder(window, &title, start.as_deref()) { with(|shell| shell.app.transfer(shots, &target, moving)); }
        }
        AfterEvent::ChooseApp => { open("ms-settings:defaultapps?registeredAppUser=Gallery%2B"); }
        // If the app is what Windows opens it with, Windows asks for another one.
        AfterEvent::Open(path) => if !(if opens_with_us(&path) { open_with(&path) } else { open(&path) }) { with(|shell| shell.app.finish("Windows couldn't open it.".into(), false)); }
        AfterEvent::Update(setup) => match update::start(&setup) {
            Ok(()) => if with(|shell| shell.app.close()) == Some(true) { unsafe { let _ = DestroyWindow(window); } return; },
            Err(error) => { with(|shell| shell.app.fail_update(&error, "Windows didn't let the update start. You can also download the setup from the app's page on GitHub.")); }
        }
        AfterEvent::Drag { paths, may_move } => {
            if let Err(error) = drag(window, &paths, may_move) { with(|shell| shell.app.data.log(&format!("Dragging failed: {}", error.message()))); }
            with(|shell| { shell.app.target = None; shell.app.dirty = true; });
        }
    }
    settle(window);
}

/// What is carried while dragging, the way File Explorer does it.
fn load(places: &[Place]) -> Result<IDataObject> {
    let list: Vec<_> = places.iter().map(|place| place.0 as *const _).collect();
    unsafe { let items: IShellItemArray = SHCreateShellItemArrayFromIDLists(&list)?; items.BindToHandler(None, &BHID_DataObject) }
}

/// Hands files over to whatever they are dropped on, here or in any other program.
fn drag(window: HWND, paths: &[String], may_move: bool) -> Result<()> {
    let places: Vec<Place> = paths.iter().filter_map(|path| Place::of(path)).collect();
    if places.is_empty() { return Ok(()); }
    unsafe {
        let _ = ReleaseCapture();
        let data = load(&places)?;
        SHDoDragDrop(Some(window), &data, None, if may_move { DROPEFFECT_COPY | DROPEFFECT_MOVE } else { DROPEFFECT_COPY })?;
    }
    Ok(())
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // A mistake in the app is written down, and the window goes on.
    match catch_unwind(AssertUnwindSafe(|| handle(window, message, wparam, lparam))) {
        Ok(Some(result)) => result,
        Ok(None) => unsafe { DefWindowProcW(window, message, wparam, lparam) },
        Err(_) => {
            unsafe { let _ = ValidateRect(Some(window), None); }
            let folder = with(|shell| shell.app.data.folder.clone()).unwrap_or_default();
            say(Some(window), &format!("Something went wrong, and the details are in:\n{folder}\\log.txt"), "Gallery+");
            LRESULT(0)
        }
    }
}

fn handle(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let done = Some(LRESULT(0));
    let mut result = done;
    match message {
        WM_APP => {
            // Something else is using the app right now. What came in would otherwise be forgotten.
            if with(|shell| shell.app.pump()).is_none() { unsafe { let _ = PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0)); } return done; }
        }
        WM_TIMER => { with(|shell| { let quiet = shell.app.quiet; shell.app.tick(); if shell.app.quiet != quiet && shell.app.mouse.is_some() { shell.show_cursor(); } }); }
        WM_COPYDATA => { result = Some(LRESULT(take_over(window, lparam) as isize)); }
        WM_PAINT => {
            unsafe { let _ = ValidateRect(Some(window), None); }
            with(|shell| if shell.app.is_holding() { shell.app.dirty = false; } else { shell.paint(); });
        }
        WM_GETOBJECT if lparam.0 as i32 == UiaRootObjectId => return Some(kit::access::answer(window, wparam, lparam, &access::Screen)),
        WM_ERASEBKGND => return Some(LRESULT(1)),
        WM_SIZE => {
            with(|shell| {
                // Out of sight, the secure folders only stay open for a while.
                let on_screen = wparam.0 as u32 != SIZE_MINIMIZED;
                shell.app.mind_secure(on_screen);
                if !on_screen { return; }
                let size = ((lparam.0 & 0xFFFF) as u32, (lparam.0 >> 16 & 0xFFFF) as u32);
                shell.app.close_menu();
                shell.app.unzoom(false);
                let scale = shell.canvas.scale;
                if shell.canvas.resize(size, scale).is_err() { shell.app.dirty = true; }
                // Right away, so that the window is never seen without its content.
                shell.paint();
            });
        }
        WM_DPICHANGED => {
            with(|shell| { let scale = (wparam.0 & 0xFFFF) as f32 / 96.0; let _ = shell.canvas.resize(client_size(window), scale); shell.app.dirty = true; });
            // SAFETY: Windows hands over the place it suggests.
            let r = unsafe { *(lparam.0 as *const RECT) };
            unsafe { let _ = SetWindowPos(window, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE); }
        }
        WM_GETMINMAXINFO => {
            let scale = unsafe { GetDpiForWindow(window) } as f32 / 96.0;
            // SAFETY: Windows hands over the place for the answer.
            unsafe { (*(lparam.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (860.0 * scale) as i32, y: (560.0 * scale) as i32 }; }
            return done;
        }

        WM_MOUSEMOVE => {
            with(|shell| {
                let (x, y) = shell.place(lparam);
                if !shell.tracked {
                    let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
                    shell.tracked = unsafe { TrackMouseEvent(&mut track) }.is_ok();
                }
                shell.app.mouse_move(x, y, Some(&shell.canvas));
                shell.show_cursor();
            });
        }
        WM_MOUSELEAVE => { with(|shell| { shell.tracked = false; shell.app.mouse_leave(); }); }
        WM_LBUTTONDOWN => { with(|shell| shell.press(Button::Left, lparam)); }
        WM_RBUTTONDOWN => { with(|shell| shell.press(Button::Right, lparam)); }
        WM_MBUTTONDOWN => { with(|shell| { shell.press(Button::Middle, lparam); shell.show_cursor(); }); }
        WM_XBUTTONDOWN => { with(|shell| shell.press(if wparam.0 >> 16 & 0xFFFF == 1 { Button::Back } else { Button::Forward }, lparam)); result = Some(LRESULT(1)); }
        WM_LBUTTONUP => { with(|shell| { let (x, y) = shell.place(lparam); shell.app.mouse_up(x, y, Button::Left); shell.show_cursor(); }); }
        WM_MBUTTONUP => { with(|shell| { let (x, y) = shell.place(lparam); shell.app.mouse_up(x, y, Button::Middle); shell.show_cursor(); }); }
        WM_CAPTURECHANGED => { with(|shell| { shell.caught = false; if shell.app.grab.is_some() || shell.app.auto.is_some() { shell.app.mouse_lost(); } }); }
        WM_MOUSEWHEEL => { with(|shell| { let (x, y) = from_screen(window, lparam, shell.canvas.scale); shell.app.wheel(x, y, (wparam.0 >> 16) as i16 as f32 / 120.0, Held { ctrl: wparam.0 & MK_CONTROL.0 as usize != 0, ..held() }); }); }
        WM_MOUSEHWHEEL => { with(|shell| if shell.app.large.open && shell.app.ask.is_none() { shell.app.tilt((wparam.0 >> 16) as i16 as f32); }); }
        WM_SETCURSOR => {
            if lparam.0 & 0xFFFF != HTCLIENT as isize || with(|shell| shell.show_cursor()).is_none() { return None; }
            return Some(LRESULT(1));
        }

        WM_KEYDOWN | WM_SYSKEYDOWN => { if with(|shell| shell.app.key(VIRTUAL_KEY(wparam.0 as u16), held())) != Some(true) { result = None; } }
        WM_CHAR => { with(|shell| shell.app.letter(wparam.0 as u16)); }
        // Alt alone would otherwise open the window's menu, and the next key would be lost in it.
        WM_SYSCOMMAND if wparam.0 as u32 & 0xFFF0 == SC_KEYMENU && lparam.0 == 0 => return done,
        WM_IME_STARTCOMPOSITION => {
            with(|shell| if let Some((x, y)) = shell.app.caret() { unsafe {
                let at = POINT { x: (x * shell.canvas.scale) as i32, y: (y * shell.canvas.scale) as i32 };
                let context = ImmGetContext(window);
                let _ = ImmSetCompositionWindow(context, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: at, rcArea: RECT::default() });
                let _ = ImmReleaseContext(window, context);
            } });
            return None;
        }

        // A card or memory stick came or went.
        WM_DEVICECHANGE => { with(|shell| shell.app.read_roots()); result = None; }
        WM_SETTINGCHANGE => { with(|shell| shell.app.lively = moves()); result = None; }
        WM_SETFOCUS => { with(|shell| shell.app.come_back()); }
        WM_KILLFOCUS => { with(|shell| { shell.app.close_menu(); shell.app.stop_auto(); }); }
        WM_CLOSE => { if with(|shell| shell.app.close()) == Some(true) { unsafe { let _ = DestroyWindow(window); } return done; } }
        WM_DESTROY => { unsafe { let _ = RevokeDragDrop(window); kit::access::close(window); PostQuitMessage(0); } return done; }
        _ => return None,
    }
    settle(window);
    result
}

fn from_screen(window: HWND, lparam: LPARAM, scale: f32) -> (f32, f32) {
    let mut at = POINT { x: lparam.0 as i16 as i32, y: (lparam.0 >> 16) as i16 as i32 };
    unsafe { let _ = ScreenToClient(window, &mut at); }
    (at.x as f32 / scale, at.y as f32 / scale)
}

// ---- Dropping ----

#[implement(IDropTarget)]
struct Dropping { files: RefCell<Vec<String>>, helper: Option<IDropTargetHelper> }

/// The files that something being dragged stands for.
fn files_in(data: &IDataObject) -> Vec<String> {
    let kind = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    unsafe {
        let Ok(mut given) = data.GetData(&kind) else { return Vec::new() };
        let memory = given.u.hGlobal;
        let start = GlobalLock(memory) as *const u8;
        let files = if start.is_null() { Vec::new() } else { unpack(std::slice::from_raw_parts(start, GlobalSize(memory))) };
        let _ = GlobalUnlock(memory);
        ReleaseStgMedium(&mut given);
        files
    }
}

/// What would happen here: the folder or album that takes the files, and how. Marks it, too.
pub fn drop_at(app: &mut App, x: f32, y: f32, files: &[String], ctrl: bool, shift: bool, may_move: bool) -> (Effect, Goal) {
    let act = app.hit(x, y).map(|zone| zone.act.clone()).filter(|_| app.job.is_none() && app.ask.is_none() && app.menu.is_none());
    let folder = act.as_ref().and_then(|act| app.folder_of(act)).filter(|folder| !app.data.veil.hides(folder));
    let onto_sheet = matches!(act, Some(Act::Sheet | Act::Tile(Tile::Photo(_)) | Act::Tick(_) | Act::Love(_)));
    let album = match act { Some(Act::Scope(Scope::Album(id))) => Some(id), _ => match app.scope { Scope::Album(id) if onto_sheet => Some(id), _ => None } };
    let (effect, target) = match (album.and_then(|id| app.data.album(id)), folder) {
        // The files stay where they are, so nothing may be moved. What is in there already needs nothing.
        (Some(album), _) => (if files.iter().all(|file| album.photos.has(file)) { Effect::None } else { Effect::Copy }, Goal::Album(album.id)),
        (None, Some(folder)) => (effect_of(files, &folder, ctrl, shift, may_move), Goal::Folder(folder)),
        (None, None) if onto_sheet && !app.scope.is_gathered() => (effect_of(files, &app.folder, ctrl, shift, may_move), Goal::Folder(app.folder.clone())),
        _ => (Effect::None, Goal::Nothing),
    };
    let mark = act.filter(|_| effect != Effect::None && !onto_sheet).map(|act| if let Act::Expand(id) = act { Act::Node(id) } else { act });
    if app.target != mark { app.target = mark; app.dirty = true; }
    (effect, target)
}

impl Dropping_Impl {
    fn over(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> (Effect, Goal) {
        // SAFETY: Windows hands over the place for the answer.
        let may = unsafe { *effect };
        let found = with(|shell| {
            let mut point = POINT { x: at.x, y: at.y };
            unsafe { let _ = ScreenToClient(shell.app.window, &mut point); }
            let scale = shell.canvas.scale;
            drop_at(&mut shell.app, point.x as f32 / scale, point.y as f32 / scale, &self.files.borrow(), keys.0 & MK_CONTROL.0 != 0, keys.0 & MK_SHIFT.0 != 0, may.contains(DROPEFFECT_MOVE))
        }).unwrap_or((Effect::None, Goal::Nothing));
        unsafe { *effect = match found.0 { Effect::None => DROPEFFECT_NONE, Effect::Copy => DROPEFFECT_COPY, Effect::Move => DROPEFFECT_MOVE }; }
        if let Some(window) = with(|shell| shell.app.window) { settle(window); }
        found
    }
}

fn plain(at: &POINTL) -> POINT { POINT { x: at.x, y: at.y } }

#[allow(non_snake_case)]
impl IDropTarget_Impl for Dropping_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        *self.files.borrow_mut() = data.as_ref().map(files_in).unwrap_or_default();
        self.over(keys, at, effect);
        if let (Some(helper), Some(data), Some(window)) = (&self.helper, data.as_ref(), with(|shell| shell.app.window)) { unsafe { let _ = helper.DragEnter(window, data, &plain(at), *effect); } }
        Ok(())
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.over(keys, at, effect);
        if let Some(helper) = &self.helper { unsafe { let _ = helper.DragOver(&plain(at), *effect); } }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(helper) = &self.helper { unsafe { let _ = helper.DragLeave(); } }
        self.files.borrow_mut().clear();
        if let Some(window) = with(|shell| { shell.app.target = None; shell.app.dirty = true; shell.app.window }) { settle(window); }
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let (what, target) = self.over(keys, at, effect);
        unsafe {
            if let (Some(helper), Some(data)) = (&self.helper, data.as_ref()) { let _ = helper.Drop(data, &plain(at), *effect); }
            // Answering "moved" would tell the other program to delete its files, while this one is still busy moving them.
            if what == Effect::Move { *effect = DROPEFFECT_NONE; }
        }
        let files = std::mem::take(&mut *self.files.borrow_mut());
        if let Some(window) = with(|shell| { shell.app.take_drop(files, target, what); shell.app.window }) { settle(window); }
        Ok(())
    }
}

/// Puts the app into a window that is never shown, so that the checks can use it the way Windows does.
#[cfg(test)]
pub fn stand_in(bench: crate::checks::Bench) -> HWND {
    let window = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("Checks"), WINDOW_STYLE(0), 0, 0, 1440, 850, Some(HWND_MESSAGE), None, None, None).unwrap() };
    let crate::checks::Bench { mut app, canvas } = bench;
    app.window = window;
    SHELL.with(|shell| *shell.borrow_mut() = Some(Shell { app, canvas, title: String::new(), clicks: (0, Instant::now(), (0.0, 0.0), None), tracked: false, broken: 0, before: None, awake: false, caught: false }));
    window
}

/// Takes it out again.
#[cfg(test)]
pub fn stand_out() -> crate::checks::Bench {
    let Shell { mut app, canvas, .. } = SHELL.with(|shell| shell.borrow_mut().take()).unwrap();
    app.window = HWND::default();
    crate::checks::Bench { app, canvas }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Bench;
    use crate::media::{exists, join};
    use crate::samples;

    #[test]
    fn a_minimized_window_locks_after_a_while() {
        use crate::app::Timer;
        let work = samples::scratch("minimized");
        let ours = join(&samples::trip(&work), "Temples");
        let mut bench = Bench::open(&work, &work, (1440, 850), 1.0);
        bench.app.data.vault.set_pin("2580").unwrap();
        bench.app.data.secure(&ours, true).unwrap();
        bench.app.unlocked = true;
        bench.app.open_folder(&ours, None);
        bench.settle();
        let window = stand_in(bench);
        let left = || with(|shell| shell.app.time_until(Timer::Lock)).unwrap();
        let put_away = || handle(window, WM_SIZE, WPARAM(SIZE_MINIMIZED as usize), LPARAM(0));
        assert_eq!(left(), None);
        put_away();
        assert!(left().is_some_and(|left| (100_000..=120_000).contains(&left)));
        handle(window, WM_SIZE, WPARAM(SIZE_RESTORED as usize), LPARAM(850 << 16 | 1440));
        assert!(left().is_none() && with(|shell| shell.app.unlocked && shell.app.folder == ours).unwrap(), "whoever comes back in time isn't asked");
        put_away();
        with(|shell| shell.app.set(Timer::Lock, 0));
        handle(window, WM_TIMER, WPARAM(TIMER), LPARAM(0));
        assert!(with(|shell| !shell.app.unlocked && shell.app.folder != ours && shell.app.photos.is_empty()).unwrap());
        drop(stand_out());
        unsafe { let _ = DestroyWindow(window); }
    }

    #[test]
    fn windows_can_hold_the_mouse_while_it_moves_the_window() {
        let work = samples::scratch("held");
        let home = samples::trip(&work);
        let bench = Bench::open(&work, &home, (1440, 850), 1.0);
        let photo = bench.photo("DSCF2146");
        let (x, y) = bench.place(&Act::Tile(Tile::Photo(photo))).center();
        let window = stand_in(bench);
        let is_held = || unsafe { GetCapture() } == window;
        // Something new comes in while somebody moves the window.
        unsafe { SetCapture(window); }
        for (message, wparam, lparam) in [(WM_APP, 0, 0), (WM_TIMER, TIMER, 0), (WM_PAINT, 0, 0), (WM_SIZE, SIZE_RESTORED as usize, 850 << 16 | 1440)] {
            handle(window, message, WPARAM(wparam), LPARAM(lparam));
            assert!(is_held(), "message {message}");
        }
        unsafe { let _ = ReleaseCapture(); }
        // What the app holds on to by itself is let go of again.
        let at = LPARAM((y as isize) << 16 | x as isize);
        handle(window, WM_LBUTTONDOWN, WPARAM(0), at);
        assert!(is_held() && with(|shell| shell.app.grab.is_some()).unwrap());
        handle(window, WM_LBUTTONUP, WPARAM(0), at);
        assert!(!is_held());
        drop(stand_out());
        unsafe { let _ = DestroyWindow(window); }
    }

    #[test]
    fn files_are_dropped_as_windows_does_it() {
        let work = samples::scratch("dropping");
        let home = samples::trip(&work);
        unsafe { let _ = OleInitialize(None); }
        let bench = Bench::open(&work, &home, (1440, 850), 1.0);
        let folder = bench.app.folders.iter().position(|folder| folder.entry.name == "Prints").unwrap();
        let (x, y) = bench.place(&Act::Tile(Tile::Folder(folder))).center();
        let photo = bench.photo("DSCF2146");
        let files = bench.app.load_of(photo);
        let window = stand_in(bench);
        let places: Vec<Place> = files.iter().map(|file| Place::of(file).unwrap()).collect();
        let data = load(&places).unwrap();
        assert_eq!(files_in(&data), files, "what is dragged out can be read by whoever gets it");
        // As out of an album or the favorites.
        let mut apart = ["DSCF2146.JPG", "Temples\\DSCF2130.JPG", "Old town\\DSCF2110.JPG", "DSCF2140.JPG"].map(|file| join(&home, file)).to_vec();
        apart.retain(|file| exists(file));
        assert!(apart.len() >= 3);
        let gathered = load(&apart.iter().map(|file| Place::of(file).unwrap()).collect::<Vec<_>>()).unwrap();
        assert_eq!(files_in(&gathered), apart, "also from several folders at once, and in this order");

        let target: IDropTarget = Dropping { files: RefCell::default(), helper: None }.into();
        let mut origin = POINT { x: 0, y: 0 };
        unsafe { let _ = kit::windows::Win32::Graphics::Gdi::ClientToScreen(window, &mut origin); }
        let at = POINTL { x: origin.x + x as i32, y: origin.y + y as i32 };
        let both = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        let mut effect = both;
        unsafe {
            target.DragEnter(&data, MODIFIERKEYS_FLAGS(0), at, &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_MOVE, "on the same drive, files are moved");
            effect = both;
            target.DragOver(MK_CONTROL, at, &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_COPY, "or copied with Ctrl");
            effect = both;
            target.Drop(&data, MODIFIERKEYS_FLAGS(0), at, &mut effect).unwrap();
        }
        assert_eq!(effect, DROPEFFECT_NONE, "the other program must not delete the files, as they are moved here");
        let mut bench = stand_out();
        bench.settle();
        assert!(exists(&join(&home, "Prints\\DSCF2146.JPG")) && exists(&join(&home, "Prints\\DSCF2146.RAF")) && !exists(&files[0]));
        assert_eq!(bench.app.target, None);
        unsafe { let _ = DestroyWindow(window); }
    }
}
