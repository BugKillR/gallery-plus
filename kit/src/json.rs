//! Just enough JSON for small files of settings.

use std::fmt::Write;

#[derive(Clone, PartialEq, Debug)]
pub enum Json { Null, Bool(bool), Number(f64), Whole(i64), Text(String), List(Vec<Json>), Object(Vec<(String, Json)>) }

impl Json {
    pub fn get(&self, name: &str) -> &Json {
        match self { Json::Object(parts) => parts.iter().find(|(key, _)| key == name).map_or(&Json::Null, |(_, value)| value), _ => &Json::Null }
    }
    pub fn text(&self) -> Option<&str> { if let Json::Text(text) = self { Some(text) } else { None } }
    pub fn whole(&self) -> Option<i64> { match self { Json::Whole(number) => Some(*number), Json::Number(number) => Some(*number as i64), _ => None } }
    pub fn list(&self) -> Option<&[Json]> { if let Json::List(list) = self { Some(list) } else { None } }

    /// None if it isn't JSON from the first letter to the last.
    pub fn read(text: &str) -> Option<Json> {
        let mut reader = Reader { rest: text.trim_start_matches('\u{FEFF}').as_bytes(), depth: 0 };
        let value = reader.value()?;
        reader.space();
        reader.rest.is_empty().then_some(value)
    }

    /// With line breaks, so that people can read it too.
    pub fn write(&self) -> String { let mut out = String::new(); self.put(&mut out, 0); out }

    fn put(&self, out: &mut String, depth: usize) {
        let line = |out: &mut String, depth: usize| { out.push('\n'); for _ in 0..depth { out.push_str("  "); } };
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(yes) => { let _ = write!(out, "{yes}"); }
            Json::Whole(number) => { let _ = write!(out, "{number}"); }
            Json::Number(number) => { let _ = write!(out, "{number}"); }
            Json::Text(text) => quote(out, text),
            Json::List(list) if list.is_empty() => out.push_str("[]"),
            Json::List(list) => {
                out.push('[');
                for (i, value) in list.iter().enumerate() { if i > 0 { out.push(','); } line(out, depth + 1); value.put(out, depth + 1); }
                line(out, depth);
                out.push(']');
            }
            Json::Object(parts) => {
                out.push('{');
                for (i, (name, value)) in parts.iter().enumerate() { if i > 0 { out.push(','); } line(out, depth + 1); quote(out, name); out.push_str(": "); value.put(out, depth + 1); }
                line(out, depth);
                out.push('}');
            }
        }
    }
}

fn quote(out: &mut String, text: &str) {
    out.push('"');
    for letter in text.chars() {
        match letter {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if (other as u32) < 32 => { let _ = write!(out, "\\u{:04x}", other as u32); }
            other => out.push(other),
        }
    }
    out.push('"');
}

struct Reader<'a> { rest: &'a [u8], depth: usize }

impl Reader<'_> {
    fn space(&mut self) { while let [b' ' | b'\t' | b'\r' | b'\n', rest @ ..] = self.rest { self.rest = rest; } }

    fn take(&mut self, word: &str) -> Option<()> { self.rest = self.rest.strip_prefix(word.as_bytes())?; Some(()) }

    fn value(&mut self) -> Option<Json> {
        self.space();
        match self.rest.first()? {
            b'n' => self.take("null").map(|()| Json::Null),
            b't' => self.take("true").map(|()| Json::Bool(true)),
            b'f' => self.take("false").map(|()| Json::Bool(false)),
            b'"' => self.text().map(Json::Text),
            b'[' => self.inside("[", b']', |reader| reader.value()).map(Json::List),
            b'{' => self.inside("{", b'}', |reader| {
                reader.space();
                let name = reader.text()?;
                reader.space();
                reader.take(":")?;
                Some((name, reader.value()?))
            }).map(Json::Object),
            _ => {
                let end = self.rest.iter().position(|c| !matches!(c, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')).unwrap_or(self.rest.len());
                let number = str::from_utf8(&self.rest[..end]).ok()?;
                let value = number.parse().map(Json::Whole).or_else(|_| number.parse().map(Json::Number)).ok()?;
                self.rest = &self.rest[end..];
                Some(value)
            }
        }
    }

    fn inside<T>(&mut self, open: &str, close: u8, mut one: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        self.take(open)?;
        self.depth += 1;
        if self.depth > 64 { return None; }
        let mut list = Vec::new();
        self.space();
        if self.rest.first() != Some(&close) {
            loop {
                list.push(one(self)?);
                self.space();
                if self.rest.first() != Some(&b',') { break; }
                self.rest = &self.rest[1..];
            }
        }
        if self.rest.first() != Some(&close) { return None; }
        self.rest = &self.rest[1..];
        self.depth -= 1;
        Some(list)
    }

    fn text(&mut self) -> Option<String> {
        self.take("\"")?;
        let mut out = Vec::new();
        loop {
            let (&letter, rest) = self.rest.split_first()?;
            self.rest = rest;
            match letter {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let (&mark, rest) = self.rest.split_first()?;
                    self.rest = rest;
                    let plain = match mark { b'n' => '\n', b'r' => '\r', b't' => '\t', b'b' => '\u{8}', b'f' => '\u{C}', b'u' => self.code()?, b'"' | b'\\' | b'/' => mark as char, _ => return None };
                    out.extend_from_slice(plain.encode_utf8(&mut [0; 4]).as_bytes());
                }
                other => out.push(other),
            }
        }
    }

    /// A letter by its number. Those outside the first 65536 come in two halves.
    fn code(&mut self) -> Option<char> {
        let mut half = || {
            let (digits, rest) = self.rest.split_at_checked(4)?;
            self.rest = rest;
            u16::from_str_radix(str::from_utf8(digits).ok()?, 16).ok()
        };
        let first = half()?;
        if !(0xD800..0xDC00).contains(&first) { return Some(char::from_u32(first as u32).unwrap_or('\u{FFFD}')); }
        self.take("\\u")?;
        let (digits, rest) = self.rest.split_at_checked(4)?;
        self.rest = rest;
        let second = u16::from_str_radix(str::from_utf8(digits).ok()?, 16).ok()?;
        char::decode_utf16([first, second]).next()?.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_it_writes() {
        let value = Json::Object(vec![
            ("Files".into(), Json::List(vec![Json::Text("C:\\ışık\\写真 \"1\"\n.jpg".into()), Json::Text("\u{1F4F7}".into())])),
            ("Size".into(), Json::Whole(9_007_199_254_740_993)), ("Rate".into(), Json::Number(0.5)), ("None".into(), Json::Null), ("Empty".into(), Json::List(vec![])), ("On".into(), Json::Bool(true)),
        ]);
        assert_eq!(Json::read(&value.write()), Some(value));
    }

    #[test]
    fn reads_what_the_first_version_wrote() {
        let value = Json::read("[\r\n  {\r\n    \"Files\": [\r\n      \"C:\\\\Foto\\\\\\u0131\\u015F\\u0131k\\uD83D\\uDCF7.jpg\"\r\n    ],\r\n    \"Size\": 12\r\n  }\r\n]").unwrap();
        assert_eq!(value.list().unwrap()[0].get("Files").list().unwrap()[0].text(), Some("C:\\Foto\\ışık\u{1F4F7}.jpg"));
        assert_eq!(value.list().unwrap()[0].get("Size").whole(), Some(12));
        for broken in ["", "[1,", "{\"a\" 1}", "[1] x", "\"\\u12\"", "\"\\uD83D\"", "nul", &"[".repeat(100)] { assert_eq!(Json::read(broken), None, "{broken}"); }
    }
}
