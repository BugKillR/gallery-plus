//! Icons, drawn as lines on a field of 24 by 24. Shapes from Lucide.

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum Icon { Grid, Import, Folder, Left, Right, Close, Play, Pause, Heart, Up, Search, Pin, Drive, Picture, Desktop, OpenFolder, Film, Tick, TurnLeft, TurnRight, Sound, Quiet, Album, Plus, Full, Small, Slides, People, Person, Lock, Unseen }

impl Icon {
    pub(crate) fn path(self) -> &'static str {
        match self {
            Icon::Grid => "M4,3H9A1,1 0 0 1 10,4V9A1,1 0 0 1 9,10H4A1,1 0 0 1 3,9V4A1,1 0 0 1 4,3Z M15,3H20A1,1 0 0 1 21,4V9A1,1 0 0 1 20,10H15A1,1 0 0 1 14,9V4A1,1 0 0 1 15,3Z M15,14H20A1,1 0 0 1 21,15V20A1,1 0 0 1 20,21H15A1,1 0 0 1 14,20V15A1,1 0 0 1 15,14Z M4,14H9A1,1 0 0 1 10,15V20A1,1 0 0 1 9,21H4A1,1 0 0 1 3,20V15A1,1 0 0 1 4,14Z",
            Icon::Import => "M12,17V3 M6,11L12,17L18,11 M19,21H5",
            Icon::Folder => "M20,20A2,2 0 0 0 22,18V8A2,2 0 0 0 20,6H12.1A2,2 0 0 1 10.41,5.1L9.6,3.9A2,2 0 0 0 7.93,3H4A2,2 0 0 0 2,5V18A2,2 0 0 0 4,20Z",
            Icon::Left => "M15,18L9,12L15,6",
            Icon::Right => "M9,18L15,12L9,6",
            Icon::Close => "M6,6L18,18 M18,6L6,18",
            Icon::Play => "M7,4L20,12L7,20Z",
            Icon::Pause => "M7,5V19 M17,5V19",
            Icon::Heart => "M19,14C20.49,12.54 22,10.79 22,8.5A5.5,5.5 0 0 0 16.5,3C14.74,3 13.5,3.5 12,5C10.5,3.5 9.26,3 7.5,3A5.5,5.5 0 0 0 2,8.5C2,10.8 3.5,12.55 5,14L12,21Z",
            Icon::Up => "M12,19V5 M5,12L12,5L19,12",
            Icon::Search => "M21,21L16.65,16.65 M3,11A8,8 0 1 1 19,11A8,8 0 1 1 3,11Z",
            Icon::Pin => "M12,17V22 M9,10.76A2,2 0 0 1 7.89,12.55L6.11,13.45A2,2 0 0 0 5,15.24V16A1,1 0 0 0 6,17H18A1,1 0 0 0 19,16V15.24A2,2 0 0 0 17.89,13.45L16.11,12.55A2,2 0 0 1 15,10.76V7A1,1 0 0 1 16,6A2,2 0 0 0 16,2H8A2,2 0 0 0 8,6A1,1 0 0 1 9,7Z",
            Icon::Drive => "M22,12H2 M5.45,5.11L2,12V18A2,2 0 0 0 4,20H20A2,2 0 0 0 22,18V12L18.55,5.11A2,2 0 0 0 16.76,4H7.24A2,2 0 0 0 5.45,5.11Z M6,16H6.01 M10,16H10.01",
            Icon::Picture => "M5,3H19A2,2 0 0 1 21,5V19A2,2 0 0 1 19,21H5A2,2 0 0 1 3,19V5A2,2 0 0 1 5,3Z M7,9A2,2 0 1 1 11,9A2,2 0 1 1 7,9Z M21,15L17.9,11.9A2,2 0 0 0 15.1,11.9L6,21",
            Icon::Desktop => "M4,3H20A2,2 0 0 1 22,5V15A2,2 0 0 1 20,17H4A2,2 0 0 1 2,15V5A2,2 0 0 1 4,3Z M8,21H16 M12,17V21",
            Icon::OpenFolder => "M6,14L7.5,11.1A2,2 0 0 1 9.24,10H20A2,2 0 0 1 21.94,12.5L20.4,18.5A2,2 0 0 1 18.45,20H4A2,2 0 0 1 2,18V5A2,2 0 0 1 4,3H7.9A2,2 0 0 1 9.59,3.9L10.4,5.1A2,2 0 0 0 12.07,6H18A2,2 0 0 1 20,8V10",
            Icon::Film => "M5,3H19A2,2 0 0 1 21,5V19A2,2 0 0 1 19,21H5A2,2 0 0 1 3,19V5A2,2 0 0 1 5,3Z M7,3V21 M17,3V21 M3,7.5H7 M3,12H21 M3,16.5H7 M17,7.5H21 M17,16.5H21",
            Icon::TurnLeft => "M3,12A9,9 0 1 0 12,3A9.75,9.75 0 0 0 5.26,5.74L3,8 M3,3V8H8",
            Icon::TurnRight => "M21,12A9,9 0 1 1 12,3A9.75,9.75 0 0 1 18.74,5.74L21,8 M21,3V8H16",
            Icon::Sound => "M11,5L6.5,9H3A1,1 0 0 0 2,10V14A1,1 0 0 0 3,15H6.5L11,19Z M15.5,9A4.5,4.5 0 0 1 15.5,15 M18.5,6A9,9 0 0 1 18.5,18",
            Icon::Quiet => "M11,5L6.5,9H3A1,1 0 0 0 2,10V14A1,1 0 0 0 3,15H6.5L11,19Z M22,9L16,15 M16,9L22,15",
            Icon::Album => "M18,22H4A2,2 0 0 1 2,20V6 M22,13L20.7,11.7A2.41,2.41 0 0 0 17.3,11.7L11,18 M10,8A2,2 0 1 1 14,8A2,2 0 1 1 10,8Z M8,2H20A2,2 0 0 1 22,4V16A2,2 0 0 1 20,18H8A2,2 0 0 1 6,16V4A2,2 0 0 1 8,2Z",
            Icon::Plus => "M5,12H19 M12,5V19",
            Icon::Full => "M8,3H5A2,2 0 0 0 3,5V8 M21,8V5A2,2 0 0 0 19,3H16 M3,16V19A2,2 0 0 0 5,21H8 M16,21H19A2,2 0 0 0 21,19V16",
            Icon::Small => "M8,3V6A2,2 0 0 1 6,8H3 M21,8H18A2,2 0 0 1 16,6V3 M3,16H6A2,2 0 0 1 8,18V21 M16,21V18A2,2 0 0 1 18,16H21",
            Icon::Slides => "M2,3H22 M21,3V14A2,2 0 0 1 19,16H5A2,2 0 0 1 3,14V3 M7,21L12,16L17,21",
            Icon::People => "M16,21V19A4,4 0 0 0 12,15H6A4,4 0 0 0 2,19V21 M5,7A4,4 0 1 1 13,7A4,4 0 1 1 5,7Z M22,21V19A4,4 0 0 0 19,15.13 M16,3.13A4,4 0 0 1 16,10.88",
            Icon::Person => "M19,21V19A4,4 0 0 0 15,15H9A4,4 0 0 0 5,19V21 M8,7A4,4 0 1 1 16,7A4,4 0 1 1 8,7Z",
            Icon::Lock => "M5,11H19A2,2 0 0 1 21,13V20A2,2 0 0 1 19,22H5A2,2 0 0 1 3,20V13A2,2 0 0 1 5,11Z M7,11V7A5,5 0 0 1 17,7V11",
            Icon::Unseen => "M9.88,9.88A3,3 0 1 0 14.12,14.12 M10.73,5.08A10.43,10.43 0 0 1 12,5C19,5 22,12 22,12A13.16,13.16 0 0 1 20.33,14.68 M6.61,6.61A13.526,13.526 0 0 0 2,12C2,12 5,19 12,19A9.74,9.74 0 0 0 17.39,17.39 M2,2L22,22",
            Icon::Tick => "M4.7,12.4L10,17.6L19.3,7",
        }
    }
}

/// A piece of a drawn line. Everything is measured from the field's corner.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Stroke {
    Move(f32, f32),
    Line(f32, f32),
    Curve([f32; 6]),
    Arc { radius: f32, large: bool, clockwise: bool, to: (f32, f32) },
    Close,
}

/// Reads the part of the SVG path language that the icons use: M, L, H, V, C, A and Z with absolute places.
pub(crate) fn strokes(path: &str) -> Vec<Stroke> {
    let mut found = Vec::new();
    let mut at = (0.0f32, 0.0f32);
    let mut rest = path.trim_start();
    while let Some(letter) = rest.chars().next() {
        let end = rest[1..].find(|c: char| c.is_ascii_alphabetic()).map_or(rest.len(), |next| next + 1);
        let numbers: Vec<f32> = rest[1..end].split([' ', ',']).filter(|part| !part.is_empty()).map(|part| part.parse().expect("a number in an icon")).collect();
        rest = &rest[end..];
        match (letter, numbers.as_slice()) {
            ('M', &[x, y]) => { at = (x, y); found.push(Stroke::Move(x, y)); }
            ('L', &[x, y]) => { at = (x, y); found.push(Stroke::Line(x, y)); }
            ('H', &[x]) => { at.0 = x; found.push(Stroke::Line(at.0, at.1)); }
            ('V', &[y]) => { at.1 = y; found.push(Stroke::Line(at.0, at.1)); }
            ('C', &[a, b, c, d, x, y]) => { at = (x, y); found.push(Stroke::Curve([a, b, c, d, x, y])); }
            ('A', &[radius, _, _, large, clockwise, x, y]) => { at = (x, y); found.push(Stroke::Arc { radius, large: large != 0.0, clockwise: clockwise != 0.0, to: at }); }
            ('Z', &[]) => found.push(Stroke::Close),
            _ => panic!("an icon uses {letter} in a way this doesn't know"),
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_can_be_read() {
        for icon in [Icon::Grid, Icon::Import, Icon::Folder, Icon::Left, Icon::Right, Icon::Close, Icon::Play, Icon::Pause, Icon::Heart, Icon::Up, Icon::Search, Icon::Pin, Icon::Drive, Icon::Picture, Icon::Desktop, Icon::OpenFolder, Icon::Film, Icon::Tick, Icon::TurnLeft, Icon::TurnRight, Icon::Sound, Icon::Quiet, Icon::Album, Icon::Plus, Icon::Full, Icon::Small, Icon::Slides, Icon::People, Icon::Person, Icon::Lock, Icon::Unseen] {
            assert!(matches!(strokes(icon.path())[0], Stroke::Move(..)), "{icon:?} starts somewhere");
        }
        assert_eq!(strokes("M12,17V3 M6,11L12,17"), [Stroke::Move(12.0, 17.0), Stroke::Line(12.0, 3.0), Stroke::Move(6.0, 11.0), Stroke::Line(12.0, 17.0)]);
    }
}
