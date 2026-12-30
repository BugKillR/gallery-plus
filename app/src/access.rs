//! What screen readers get to know about the app's window, and what they can do in it.

use crate::app::{Act, Bar, Focus, Tile};
use crate::window::{Shell, with};
use kit::Rect;
use kit::access::{Deed, Host, Thing, gather, key};
use kit::windows::Win32::Foundation::{LPARAM, WPARAM};
use kit::windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub struct Screen;

/// Places that only hold others, and aren't things themselves.
fn is_ground(act: &Act) -> bool { matches!(act, Act::Sheet | Act::Stage | Act::Pane(_) | Act::AskPage | Act::MenuPage | Act::Track(_) | Act::Thumb(_) | Act::Edge(_) | Act::FilmBar | Act::InfoPicture) }

fn things(shell: &Shell) -> Vec<Thing> {
    let app = &shell.app;
    // Behind a question or a menu, nothing can be reached.
    let first = app.zones.iter().rposition(|zone| matches!(zone.act, Act::AskPage | Act::MenuPage)).unwrap_or(0);
    let zones: Vec<_> = app.zones[first..].iter().filter(|zone| !is_ground(&zone.act) && zone.rect.w > 0.0 && zone.rect.h > 0.0).collect();
    let mut found = gather(&shell.canvas, &zones, |text| app.menu.is_none() && app.ask.as_ref().is_none_or(|ask| text == ask.title || text == ask.detail || text == ask.progress() || ask.wrong.as_deref() == Some(text)));
    for (thing, zone) in found.iter_mut().zip(&zones) { thing.in_tree = matches!(zone.act, Act::Node(_)); }
    found
}

/// What the thing with this key stands for.
fn act(shell: &Shell, thing: i32) -> Option<Act> { shell.app.zones.iter().rfind(|zone| zone.enabled && key(&zone.act) == thing).map(|zone| zone.act.clone()) }

/// The window goes on once whoever called is done.
fn wake(shell: &mut Shell) { shell.app.dirty = true; unsafe { let _ = PostMessageW(Some(shell.app.window), WM_APP, WPARAM(0), LPARAM(0)); } }

impl Host for Screen {
    fn things(&self) -> Vec<Thing> { with(|shell| things(shell)).unwrap_or_default() }

    fn focused(&self) -> Option<i32> {
        with(|shell| {
            let app = &shell.app;
            let act = match &app.focus {
                Focus::Zone(act) => act.clone(),
                Focus::Search => Act::Search,
                Focus::Ask => Act::AskField,
                Focus::Sheet => match (&app.menu, app.current) { (Some(menu), _) => Act::Menu(menu.chosen?), (None, Some(tile)) if !app.large.open => Act::Tile(tile), _ => return None },
            };
            app.zone(&act).map(|zone| key(&zone.act))
        }).flatten()
    }

    fn size(&self) -> Option<(Rect, f32)> { with(|shell| (shell.canvas.area(), shell.canvas.scale)) }

    fn act(&self, thing: i32, deed: Deed) -> bool {
        with(|shell| {
            let act = act(shell, thing)?;
            let app = &mut shell.app;
            match (deed, act) {
                (Deed::Focus, act) => { if let Act::Tile(tile) = act { app.choose(tile, true); } app.focus_on(act); }
                // Choosing a photo only shows what is known about it. Opening it large is what running it does.
                (Deed::Choose, Act::Tile(tile)) => app.choose(tile, true),
                (Deed::Add | Deed::Remove, Act::Tile(Tile::Photo(photo))) => if app.photos[photo].selected != (deed == Deed::Add) { app.toggle(photo); },
                (Deed::Type(text), act) => app.type_in(&act, text),
                (Deed::Slide(to), Act::Volume) => app.set_volume(to),
                (Deed::Slide(to), Act::Seek) => app.seek(to),
                (Deed::Slide(to), Act::CutZoom) => app.slide_cutting(to),
                (Deed::Run | Deed::Choose, act) => app.run(act),
                _ => {}
            }
            wake(shell);
            Some(())
        }).flatten().is_some()
    }

    fn words(&self, thing: i32) -> Option<String> {
        with(|shell| Some(match act(shell, thing)? { Act::Search => shell.app.search.text().to_owned(), Act::AskField => shell.app.ask.as_ref()?.field.as_ref()?.shown().into_owned(), _ => return None })).flatten()
    }

    fn part(&self, thing: i32) -> Option<f64> {
        with(|shell| Some(match act(shell, thing)? { Act::Volume => if shell.app.data.muted { 0.0 } else { shell.app.data.volume as f64 }, Act::Seek => { let film = shell.app.large.film.as_ref()?; film.position() / film.length().max(0.1) }, Act::CutZoom => shell.app.ask.as_ref()?.cutting.as_ref()?.part() as f64, _ => return None })).flatten()
    }

    fn listen(&self) { with(|shell| if shell.canvas.said.borrow().is_none() { *shell.canvas.said.borrow_mut() = Some(Vec::new()); wake(shell); }); }
}

/// After every message: where the keyboard is now, and what the app says about its work.
pub fn tell() {
    kit::access::tell(|| with(|shell| match &shell.app.bar { Bar::Said { text, .. } => text.clone(), _ => shell.app.copied.map(str::to_owned).unwrap_or_default() }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Bench;
    use crate::samples;
    use crate::window::{stand_in, stand_out};
    use kit::access::{begin, close};
    use kit::windows::Win32::Foundation::HWND;
    use kit::windows::Win32::UI::Accessibility::*;
    use kit::windows::core::{BSTR, Interface};

    /// The things a screen reader finds by going from one to the next.
    fn walk(window: HWND) -> Vec<(String, String, IRawElementProviderFragment)> {
        let root: IRawElementProviderFragment = begin(window, &Screen).cast().unwrap();
        let mut all = Vec::new();
        let mut next = unsafe { root.Navigate(NavigateDirection_FirstChild) }.ok();
        while let Some(one) = next {
            let simple: IRawElementProviderSimple = one.cast().unwrap();
            let text = |property| unsafe { BSTR::try_from(&simple.GetPropertyValue(property).unwrap()).unwrap_or_default().to_string() };
            all.push((text(UIA_AutomationIdPropertyId), text(UIA_NamePropertyId), one.clone()));
            next = unsafe { one.Navigate(NavigateDirection_NextSibling) }.ok();
        }
        all
    }

    fn pattern<T: Interface>(window: HWND, id: &str, pattern: UIA_PATTERN_ID) -> T {
        let one = walk(window).into_iter().find(|one| one.0 == id).unwrap_or_else(|| panic!("{id} can't be found")).2;
        unsafe { one.cast::<IRawElementProviderSimple>().unwrap().GetPatternProvider(pattern).unwrap().cast().unwrap() }
    }

    /// Lets the app go on, as its window would.
    fn go_on(window: HWND) -> HWND {
        let mut bench = stand_out();
        bench.settle();
        unsafe { let _ = kit::windows::Win32::UI::WindowsAndMessaging::DestroyWindow(window); }
        stand_in(bench)
    }

    #[test]
    fn a_screen_reader_can_use_everything() {
        let work = samples::scratch("access");
        let home = samples::trip(&work);
        let bench = Bench::open(&work, &home, (1440, 850), 1.0);
        let (photo, other) = (bench.photo("DSCF2146"), bench.photo("DSCF2145"));
        let mut window = stand_in(bench);
        walk(window);
        window = go_on(window);
        let all: Vec<String> = walk(window).into_iter().map(|one| one.1).collect();
        for name in ["This folder", "Search here", "Folder Old town, 3 photos", "DSCF2146, JPEG + RAW, 464 KB, Classic Chrome", "Winter in Kyoto", "Tick photos to work with several at once"] { assert!(all.iter().any(|one| one == name), "{name} is missing in {all:?}"); }
        let mut keys: Vec<i32> = with(|shell| things(shell)).unwrap().iter().map(|thing| thing.key).collect();
        keys.sort();
        assert!(keys.windows(2).all(|two| two[0] != two[1]), "everything has a number of its own");

        let heart = format!("Love({photo})");
        unsafe {
            pattern::<IToggleProvider>(window, &heart, UIA_TogglePatternId).Toggle().unwrap();
            window = go_on(window);
            assert_eq!(pattern::<IToggleProvider>(window, &heart, UIA_TogglePatternId).ToggleState().unwrap(), ToggleState_On);
            let tile: ISelectionItemProvider = pattern(window, &format!("Tile(Photo({other}))"), UIA_SelectionItemPatternId);
            tile.Select().unwrap();
            window = go_on(window);
            assert!(tile.IsSelected().unwrap().as_bool());
            for _ in 0..5 {
                pattern::<IInvokeProvider>(window, "ViewLarge", UIA_InvokePatternId).Invoke().unwrap();
                window = go_on(window);
                pattern::<IInvokeProvider>(window, "Turn(1)", UIA_InvokePatternId).Invoke().unwrap();
                window = go_on(window);
                pattern::<IInvokeProvider>(window, "CloseLarge", UIA_InvokePatternId).Invoke().unwrap();
                window = go_on(window);
            }
            assert_eq!(with(|shell| shell.app.photos[other].turn), Some(1), "five quarter turns are one");
            let search: IValueProvider = pattern(window, "Search", UIA_ValuePatternId);
            search.SetValue(&kit::windows::core::HSTRING::from("velvia")).unwrap();
            window = go_on(window);
            assert_eq!(search.Value().unwrap(), "velvia");
            assert!(walk(window).iter().filter(|one| one.0.starts_with("Tile(Photo")).all(|one| one.1.contains("Velvia")));
            pattern::<IInvokeProvider>(window, "NewFolder", UIA_InvokePatternId).Invoke().unwrap();
            window = go_on(window);
            assert_eq!(walk(window).iter().filter(|one| !one.0.is_empty()).map(|one| one.0.as_str()).collect::<Vec<_>>(), ["AskField", "AskMain", "AskSide"], "behind a question nothing can be reached");
            pattern::<IInvokeProvider>(window, "AskSide", UIA_InvokePatternId).Invoke().unwrap();
        }
        window = go_on(window);
        close(window);
        drop(stand_out());
        unsafe { let _ = kit::windows::Win32::UI::WindowsAndMessaging::DestroyWindow(window); }
    }
}
