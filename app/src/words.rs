//! Numbers and lists the way people read them.

pub fn number(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) { text.push(','); }
        text.push(digit);
    }
    text
}

/// "1 photo", "2 photos"
pub fn count(count: usize, noun: &str) -> String { format!("{} {noun}{}", number(count), if count == 1 { "" } else { "s" }) }

pub fn join<const N: usize>(parts: [Option<String>; N]) -> String { parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ") }

pub fn size(bytes: u64) -> String {
    let of = |unit: u32| bytes as f64 / (1u64 << unit) as f64;
    match bytes {
        b if b >= 1 << 40 => format!("{:.1} TB", of(40)),
        b if b >= 1 << 30 => format!("{:.1} GB", of(30)),
        b if b >= 10 << 20 => format!("{:.0} MB", of(20)),
        b if b >= 1 << 20 => format!("{:.1} MB", of(20)),
        b => format!("{} KB", (b >> 10).max(1)),
    }
}

/// At most one digit after the point, and only if there is something to say.
pub fn tenth(value: f64) -> String {
    let round = (value * 10.0).round() / 10.0;
    if round.fract() == 0.0 { format!("{:.0}", round + 0.0) } else { format!("{round:.1}") }
}

/// For finding things: capital letters don't matter, and neither do the dots of the Turkish i.
pub fn fold(text: &str) -> String { text.to_lowercase().chars().filter(|&letter| letter != '\u{307}').map(|letter| if letter == 'ı' { 'i' } else { letter }).collect() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_can_read_it() {
        assert_eq!((count(1, "photo").as_str(), count(1_234_567, "photo").as_str(), count(0, "file").as_str()), ("1 photo", "1,234,567 photos", "0 files"));
        assert_eq!([500, 200 << 10, 5 << 20, 25 << 20, 3 << 30].map(size).join("|"), "1 KB|200 KB|5.0 MB|25 MB|3.0 GB");
        assert_eq!([2.8, 23.0, 0.0, -0.04, 1.25].map(tenth).join("|"), "2.8|23|0|0|1.3");
        assert_eq!(join([Some("a".into()), None, Some(String::new()), Some("b".into())]), "a, b");
        assert_eq!((fold("IŞIK İzmir").as_str(), fold("ışık izmir").as_str()), ("işik izmir", "işik izmir"));
    }
}
