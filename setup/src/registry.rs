//! The few things the setup writes into the user's part of the registry.

use kit::windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use kit::windows::Win32::System::Registry::*;
use kit::windows::core::{HSTRING, PCWSTR};
use std::io;

pub enum Value<'a> { Text(&'a str), Number(u32) }

fn done(result: WIN32_ERROR) -> io::Result<()> { if result.0 == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(result.0 as i32)) } }

pub fn text(key: &str, name: &str) -> Option<String> {
    let (key, name, mut size) = (HSTRING::from(key), HSTRING::from(name), 0);
    // SAFETY, here and below: every pointer is to something that outlives the call, together with its true size.
    unsafe {
        done(RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, None, Some(&mut size))).ok()?;
        let mut text = vec![0u16; size as usize / 2 + 1];
        size = text.len() as u32 * 2;
        done(RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size))).ok()?;
        text.truncate(text.iter().position(|&unit| unit == 0).unwrap_or(text.len()));
        String::from_utf16(&text).ok()
    }
}

/// Makes the key if it isn't there yet.
pub fn write(key: &str, values: &[(&str, Value)]) -> io::Result<()> {
    let mut open = HKEY::default();
    unsafe {
        done(RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(key), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut open, None))?;
        let all = values.iter().try_for_each(|(name, value)| {
            let (kind, data): (_, Vec<u8>) = match value {
                Value::Text(text) => (REG_SZ, text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()),
                Value::Number(number) => (REG_DWORD, number.to_le_bytes().into()),
            };
            done(RegSetValueExW(open, &HSTRING::from(*name), None, kind, Some(&data)))
        });
        let _ = RegCloseKey(open);
        all
    }
}

/// Takes a single value away. It may be gone already.
pub fn delete_value(key: &str, name: &str) -> io::Result<()> {
    let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
    if result == ERROR_FILE_NOT_FOUND { Ok(()) } else { done(result) }
}

/// Takes the key away with everything in it. It may be gone already.
pub fn delete(key: &str) -> io::Result<()> {
    let result = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
    if result == ERROR_FILE_NOT_FOUND { Ok(()) } else { done(result) }
}
