//! Moments, counted as Windows does for files: tenths of a microsecond since 1601, in universal time.

use kit::windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use kit::windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use kit::windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx};

pub type Ticks = i64;

const SECOND: i64 = 10_000_000;
const DAY: i64 = 86_400 * SECOND;
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// A moment on the clock and calendar on the wall.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
pub struct Moment { pub year: i32, pub month: u32, pub day: u32, pub hour: u32, pub minute: u32, pub second: u32 }

impl Moment {
    pub fn time(&self) -> String { format!("{:02}:{:02}", self.hour, self.minute) }
    pub fn date(&self) -> String { format!("{} {} {}", self.day, MONTHS[(self.month.clamp(1, 12) - 1) as usize], self.year) }
    pub fn date_and_time(&self) -> String { format!("{}, {}", self.date(), self.time()) }
    pub fn long_date(&self) -> String { format!("{}, {}", DAYS[(days_from(self.year, self.month, self.day) + 4).rem_euclid(7) as usize], self.date()) }
    pub fn same_day(&self, other: &Moment) -> bool { (self.year, self.month, self.day) == (other.year, other.month, other.day) }
}

pub fn now() -> Ticks { let time = unsafe { GetSystemTimeAsFileTime() }; join(time) }

fn join(time: FILETIME) -> Ticks { ((time.dwHighDateTime as i64) << 32) | time.dwLowDateTime as i64 }

/// The time on this PC's clock back then, with the summer time of that year.
pub fn local(ticks: Ticks) -> Moment {
    let time = FILETIME { dwHighDateTime: (ticks >> 32) as u32, dwLowDateTime: ticks as u32 };
    let (mut world, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all pointers are to locals.
    unsafe {
        if FileTimeToSystemTime(&time, &mut world).is_err() { return Moment::default(); }
        if SystemTimeToTzSpecificLocalTimeEx(None, &world, &mut here).is_err() { here = world; }
    }
    Moment { year: here.wYear as i32, month: here.wMonth as u32, day: here.wDay as u32, hour: here.wHour as u32, minute: here.wMinute as u32, second: here.wSecond as u32 }
}

/// Days since 1 January 1970.
fn days_from(year: i32, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year as i64 - 1 } else { year as i64 };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * (month as i64 + if month > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn date_of(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days - era * 146_097;
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let (day, month) = (of_year - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    (year + era * 400 + (month <= 2) as i64, month, day)
}

/// From 1601 to 1970.
const EPOCH: i64 = 134_774;

/// As in "2026-12-24T16:05:09.1234567Z".
pub fn write(ticks: Ticks) -> String {
    let (days, rest) = (ticks.div_euclid(DAY), ticks.rem_euclid(DAY));
    let (year, month, day) = date_of(days - EPOCH);
    let (seconds, part) = (rest / SECOND, rest % SECOND);
    let mut text = format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
    if part > 0 { text.push('.'); text.push_str(format!("{part:07}").trim_end_matches('0')); }
    text.push('Z');
    text
}

pub fn read(text: &str) -> Option<Ticks> {
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day, hour, minute, second) = (number(0, 4)?, number(5, 7)?, number(8, 10)?, number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let part = text.get(19..)?.trim_end_matches('Z');
    let part = match part.strip_prefix('.') { Some(digits) => format!("{digits:0<7}").get(..7)?.parse::<i64>().ok()?, None => 0 };
    ((1..=12).contains(&month) && (1..=31).contains(&day)).then(|| (days_from(year as i32, month as u32, day as u32) + EPOCH) * DAY + (hour * 3600 + minute * 60 + second) * SECOND + part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        for text in ["2026-12-24T16:05:09.1234567Z", "2026-12-20T09:00:00Z", "2024-02-29T23:59:59.5Z", "1601-01-01T00:00:00Z", "2000-03-01T00:00:00.0000001Z"] { assert_eq!(write(read(text).unwrap()), text); }
        assert_eq!(read("1970-01-01T00:00:00Z"), Some(116_444_736_000_000_000));
        assert_eq!(read("yesterday"), None);
        let moment = Moment { year: 2026, month: 12, day: 24, hour: 6, minute: 5, second: 0 };
        assert_eq!((moment.long_date().as_str(), moment.date_and_time().as_str()), ("Thursday, 24 December 2026", "24 December 2026, 06:05"));
        assert!((now() - read("2026-01-01T00:00:00Z").unwrap()) > 0);
    }
}
