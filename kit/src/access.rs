//! What a screen reader such as Narrator gets to know about a window, and what it can do in it. The windows draw
//! themselves, so nobody else could tell. Everything is made from the places that can be clicked and the words that were written.

#![allow(non_upper_case_globals)]

use crate::canvas::{Canvas, Rect};
use crate::ui::{Role, Zone};
use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::core::{BOOL, BSTR, ComObject, Error, HRESULT, IUnknown, Interface, PCWSTR, Result, implement};
use windows_core::IUnknownImpl;

/// One thing in the window. What is only text has no id.
#[derive(Clone, Debug)]
pub struct Thing { pub key: i32, pub id: String, pub rect: Rect, pub name: String, pub tip: String, pub role: Role, pub on: Option<bool>, pub enabled: bool, pub focus: bool, pub in_tree: bool }

/// What a screen reader can do with a thing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Deed<'a> { Run, Focus, Choose, Add, Remove, Type(&'a str), Slide(f32) }

/// The window, as far as this is concerned. It may be busy, and then answers with nothing.
pub trait Host: Sync {
    /// As one reads: from top to bottom in each part of the window, which are drawn one after the other.
    fn things(&self) -> Vec<Thing>;
    /// The thing the keyboard is on.
    fn focused(&self) -> Option<i32>;
    /// The size of the window's inside, and how much larger than usual it is drawn.
    fn size(&self) -> Option<(Rect, f32)>;
    /// False if there is no such thing any more. What follows from it should happen once the call is over, as a question must not keep the caller waiting.
    fn act(&self, key: i32, deed: Deed) -> bool;
    /// The words in a field.
    fn words(&self, key: i32) -> Option<String>;
    /// How far a slider is, from 0 to 1.
    fn part(&self, key: i32) -> Option<f64>;
    /// From now on, the window has to remember what it writes.
    fn listen(&self);
}

pub fn key(of: &impl std::fmt::Debug) -> i32 { let mut hasher = DefaultHasher::new(); format!("{of:?}").hash(&mut hasher); hasher.finish() as i32 & i32::MAX }

/// Makes things of the places that can be clicked, and of the texts that aren't on one of them.
pub fn gather<A: std::fmt::Debug>(canvas: &Canvas, zones: &[&Zone<A>], is_read: impl Fn(&str) -> bool) -> Vec<Thing> {
    let mut found: Vec<Thing> = zones.iter().map(|zone| Thing {
        key: key(&zone.act), id: format!("{:?}", zone.act), rect: zone.rect, name: zone.name.clone(), tip: zone.tip.clone(), role: zone.role, on: zone.on, enabled: zone.enabled, focus: zone.focus, in_tree: false,
    }).collect();
    let all = canvas.area();
    for (text, rect) in canvas.said.borrow().iter().flatten() {
        let (x, y) = (rect.x + rect.w.min(8.0) / 2.0, rect.center().1);
        // What stands on a button is its name already.
        if !all.contains(x, y) || zones.iter().any(|zone| zone.rect.contains(x, y)) || !is_read(text) { continue; }
        found.push(Thing { key: key(&(text, rect.x as i32, rect.y as i32)), id: String::new(), rect: *rect, name: text.clone(), tip: String::new(), role: Role::Text, on: None, enabled: true, focus: false, in_tree: false });
    }
    found
}

thread_local! {
    static HOST: Cell<Option<&'static dyn Host>> = const { Cell::new(None) };
    static ROOT: RefCell<Option<ComObject<Root>>> = const { RefCell::new(None) };
    /// The last focus and message that were announced.
    static TOLD: RefCell<(i32, String)> = const { RefCell::new((0, String::new())) };
}

fn gone() -> Error { Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32)) }
/// Windows' way to say that there is nothing, which isn't a mistake.
fn nothing<T>() -> Result<T> { Err(Error::empty()) }

fn host() -> Result<&'static dyn Host> { HOST.get().ok_or_else(gone) }
fn root() -> Result<ComObject<Root>> { ROOT.with(|root| root.borrow().clone()).ok_or_else(gone) }
fn part(key: i32) -> IRawElementProviderFragment { Part(key).into() }

fn numbers(list: &[i32]) -> *mut SAFEARRAY {
    unsafe {
        let array = SafeArrayCreateVector(VT_I4, 0, list.len() as u32);
        for (at, number) in list.iter().enumerate() { let _ = SafeArrayPutElement(array, &(at as i32), number as *const i32 as *const _); }
        array
    }
}

/// Where the inside of the window is on the screen, and its scale.
fn corner() -> Result<(f64, f64, f64)> {
    let mut at = POINT::default();
    unsafe { let _ = ClientToScreen(root()?.0, &mut at); }
    Ok((at.x as f64, at.y as f64, host()?.size().ok_or_else(gone)?.1 as f64))
}

fn place(r: Rect) -> Result<UiaRect> {
    let (x, y, scale) = corner()?;
    Ok(UiaRect { left: x + r.x as f64 * scale, top: y + r.y as f64 * scale, width: r.w as f64 * scale, height: r.h as f64 * scale })
}

/// Answers a program that asks what is in the window.
pub fn answer(window: HWND, wparam: WPARAM, lparam: LPARAM, host: &'static dyn Host) -> LRESULT {
    let root = begin(window, host);
    unsafe { UiaReturnRawElementProvider(window, wparam, lparam, &root) }
}

/// The window as a screen reader sees it. The checks use it without a screen reader.
pub fn begin(window: HWND, host: &'static dyn Host) -> IRawElementProviderSimple {
    HOST.set(Some(host));
    host.listen();
    ROOT.with(|root| {
        let mut root = root.borrow_mut();
        if root.as_ref().is_none_or(|root| root.0 != window) { *root = Some(ComObject::new(Root(window))); }
        root.as_ref().expect("the one just made").to_interface()
    })
}

/// Tells screen readers where the keyboard is now, and what the window says about its work.
pub fn tell(said: impl FnOnce() -> Option<String>) {
    let (Ok(root), Ok(host)) = (root(), host()) else { return };
    if !unsafe { UiaClientsAreListening() }.as_bool() { return; }
    let (focus, Some(said)) = (host.focused().unwrap_or(0), said()) else { return };
    let (moved, news) = TOLD.with(|told| { let mut told = told.borrow_mut(); let news = (told.0 != focus, told.1 != said); *told = (focus, said.clone()); news });
    let window: IRawElementProviderSimple = root.to_interface();
    unsafe {
        if moved && focus != 0 && let Ok(part) = part(focus).cast::<IRawElementProviderSimple>() { let _ = UiaRaiseAutomationEvent(&part, UIA_AutomationFocusChangedEventId); }
        if news && !said.is_empty() { let _ = UiaRaiseNotificationEvent(&window, NotificationKind_ActionCompleted, NotificationProcessing_MostRecent, &BSTR::from(said), &BSTR::from("GalleryPlus")); }
    }
}

pub fn close(window: HWND) {
    if ROOT.with(|root| root.borrow_mut().take()).is_some() {
        unsafe { UiaReturnRawElementProvider(window, WPARAM(0), LPARAM(0), None); let _ = UiaDisconnectAllProviders(); }
    }
}

// ---- The window ----

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct Root(HWND);

#[allow(non_snake_case)]
impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> { Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading) }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> { nothing() }
    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match property { UIA_AutomationIdPropertyId => "GalleryPlus".into(), UIA_ControlTypePropertyId => UIA_WindowControlTypeId.0.into(), _ => VARIANT::default() })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> { unsafe { UiaHostProviderFromHwnd(self.0) } }
}

#[allow(non_snake_case)]
impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, way: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let all = host()?.things();
        let to = match way { NavigateDirection_FirstChild => all.first(), NavigateDirection_LastChild => all.last(), _ => None };
        to.map_or_else(nothing, |thing| Ok(part(thing.key)))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> { nothing() }
    fn BoundingRectangle(&self) -> Result<UiaRect> { place(host()?.size().ok_or_else(gone)?.0) }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> { nothing() }
    fn SetFocus(&self) -> Result<()> { unsafe { let _ = SetFocus(Some(self.0)); } Ok(()) }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> { Ok(root()?.to_interface()) }
}

#[allow(non_snake_case)]
impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let (left, top, scale) = corner()?;
        let (x, y) = (((x - left) / scale) as f32, ((y - top) / scale) as f32);
        host()?.things().iter().rfind(|thing| thing.rect.contains(x, y)).map_or_else(|| Ok(root()?.to_interface()), |thing| Ok(part(thing.key)))
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> { host()?.focused().map_or_else(nothing, |key| Ok(part(key))) }
}

// ---- One thing in it ----

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IInvokeProvider, IToggleProvider, ISelectionItemProvider, IValueProvider, IRangeValueProvider)]
struct Part(i32);

impl Part {
    fn thing(&self) -> Result<Thing> { host()?.things().into_iter().find(|thing| thing.key == self.0).ok_or_else(gone) }
    fn act(&self, deed: Deed) -> Result<()> { if host()?.act(self.0, deed) { Ok(()) } else { Err(gone()) } }
}

#[allow(non_snake_case)]
impl IRawElementProviderSimple_Impl for Part_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> { Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading) }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let thing = self.thing()?;
        let has = match pattern {
            UIA_InvokePatternId => !thing.id.is_empty() && matches!(thing.role, Role::Button | Role::Item | Role::Menu),
            UIA_TogglePatternId => thing.role == Role::Tick,
            UIA_SelectionItemPatternId => matches!(thing.role, Role::Item | Role::Choice),
            UIA_ValuePatternId => thing.role == Role::Field,
            UIA_RangeValuePatternId => thing.role == Role::Slider,
            _ => false,
        };
        if has { self.to_object().to_interface::<IInvokeProvider>().cast() } else { nothing() }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let thing = self.thing()?;
        Ok(match property {
            UIA_NamePropertyId => thing.name.as_str().into(),
            UIA_HelpTextPropertyId if thing.tip != thing.name => thing.tip.as_str().into(),
            UIA_ControlTypePropertyId => match thing.role {
                Role::Button => UIA_ButtonControlTypeId, Role::Choice => UIA_RadioButtonControlTypeId, Role::Tick => UIA_CheckBoxControlTypeId, Role::Field => UIA_EditControlTypeId,
                Role::Slider => UIA_SliderControlTypeId, Role::Menu => UIA_MenuItemControlTypeId, Role::Text | Role::None => UIA_TextControlTypeId,
                Role::Item => if thing.in_tree { UIA_TreeItemControlTypeId } else { UIA_ListItemControlTypeId },
            }.0.into(),
            UIA_IsEnabledPropertyId => thing.enabled.into(),
            UIA_IsKeyboardFocusablePropertyId => (thing.focus || thing.role == Role::Item).into(),
            UIA_HasKeyboardFocusPropertyId => (host()?.focused() == Some(self.0)).into(),
            UIA_IsContentElementPropertyId | UIA_IsControlElementPropertyId => true.into(),
            UIA_AutomationIdPropertyId => thing.id.as_str().into(),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> { nothing() }
}

#[allow(non_snake_case)]
impl IRawElementProviderFragment_Impl for Part_Impl {
    fn Navigate(&self, way: NavigateDirection) -> Result<IRawElementProviderFragment> {
        if way == NavigateDirection_Parent { return Ok(root()?.to_interface()); }
        let by = match way { NavigateDirection_NextSibling => 1, NavigateDirection_PreviousSibling => -1, _ => return nothing() };
        let all = host()?.things();
        let at = all.iter().position(|thing| thing.key == self.0).ok_or_else(gone)?;
        at.checked_add_signed(by).and_then(|at| all.get(at)).map_or_else(nothing, |thing| Ok(part(thing.key)))
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> { Ok(numbers(&[UiaAppendRuntimeId as i32, self.0])) }
    fn BoundingRectangle(&self) -> Result<UiaRect> { place(self.thing()?.rect) }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> { nothing() }
    fn SetFocus(&self) -> Result<()> { self.act(Deed::Focus) }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> { Ok(root()?.to_interface()) }
}

#[allow(non_snake_case)]
impl IInvokeProvider_Impl for Part_Impl { fn Invoke(&self) -> Result<()> { self.act(Deed::Run) } }

#[allow(non_snake_case)]
impl IToggleProvider_Impl for Part_Impl {
    fn Toggle(&self) -> Result<()> { self.act(Deed::Run) }
    fn ToggleState(&self) -> Result<ToggleState> { Ok(if self.thing()?.on == Some(true) { ToggleState_On } else { ToggleState_Off }) }
}

#[allow(non_snake_case)]
impl ISelectionItemProvider_Impl for Part_Impl {
    // Choosing a photo only shows what is known about it. Opening it large is what invoking it does.
    fn Select(&self) -> Result<()> { self.act(Deed::Choose) }
    fn AddToSelection(&self) -> Result<()> { self.act(Deed::Add) }
    fn RemoveFromSelection(&self) -> Result<()> { self.act(Deed::Remove) }
    fn IsSelected(&self) -> Result<BOOL> { Ok((self.thing()?.on == Some(true)).into()) }
    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> { nothing() }
}

#[allow(non_snake_case)]
impl IValueProvider_Impl for Part_Impl {
    fn SetValue(&self, value: &PCWSTR) -> Result<()> { self.act(Deed::Type(&unsafe { value.to_string() }.unwrap_or_default())) }
    fn Value(&self) -> Result<BSTR> { Ok(host()?.words(self.0).ok_or_else(gone)?.into()) }
    fn IsReadOnly(&self) -> Result<BOOL> { Ok(false.into()) }
}

#[allow(non_snake_case)]
impl IRangeValueProvider_Impl for Part_Impl {
    fn SetValue(&self, value: f64) -> Result<()> { self.act(Deed::Slide((value / 100.0).clamp(0.0, 1.0) as f32)) }
    fn Value(&self) -> Result<f64> { Ok((host()?.part(self.0).ok_or_else(gone)? * 100.0).round()) }
    fn IsReadOnly(&self) -> Result<BOOL> { Ok(false.into()) }
    fn Maximum(&self) -> Result<f64> { Ok(100.0) }
    fn Minimum(&self) -> Result<f64> { Ok(0.0) }
    fn LargeChange(&self) -> Result<f64> { Ok(10.0) }
    fn SmallChange(&self) -> Result<f64> { Ok(5.0) }
}
