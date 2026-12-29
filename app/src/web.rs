//! Fetches a file from the internet, the way Windows is set up to reach it.

use kit::windows::Win32::Networking::WinHttp::*;
use kit::windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use kit::windows::core::{HSTRING, PCWSTR, w};
use std::ffi::c_void;
use std::io::{self, ErrorKind};
use std::sync::atomic::{AtomicBool, Ordering};

/// How long the internet may stay silent before it counts as gone, in milliseconds.
const PATIENCE: i32 = 30_000;

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> io::Result<Handle> { if handle.is_null() { Err(io::Error::last_os_error()) } else { Ok(Handle(handle)) } }
}

// SAFETY: only what Windows handed over is closed, and only once.
impl Drop for Handle { fn drop(&mut self) { unsafe { let _ = WinHttpCloseHandle(self.0); } } }

/// Splits an address into whether it is encrypted, the server, its port and the rest. Without encryption only this PC itself is asked, which the checks do.
fn parts(address: &str) -> Option<(bool, &str, u16, String)> {
    let (secure, rest) = match address.strip_prefix("https://") { Some(rest) => (true, rest), None => (false, address.strip_prefix("http://").filter(|rest| rest.starts_with("127.0.0.1:"))?) };
    let (server, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (name, port) = match server.split_once(':') { Some((name, port)) => (name, port.parse().ok()?), None => (server, 443) };
    (!name.is_empty()).then(|| (secure, name, port, format!("/{path}")))
}

/// Gives back everything at an address, but gives up if it is more than `most`. Progress is told how many bytes are there.
pub fn get(address: &str, most: usize, cancel: &AtomicBool, progress: &dyn Fn(usize)) -> io::Result<Vec<u8>> {
    let (secure, server, port, path) = parts(address).ok_or(ErrorKind::InvalidInput)?;
    let failed = |error: kit::windows::core::Error| io::Error::from_raw_os_error(error.code().0 & 0xFFFF);
    // SAFETY: every text and buffer outlives the call it is given to, and buffers are as long as Windows is told.
    unsafe {
        // GitHub answers nobody without a name.
        let name = HSTRING::from(concat!("GalleryPlus/", env!("CARGO_PKG_VERSION")));
        let session = Handle::new(WinHttpOpen(&name, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, PATIENCE, PATIENCE, PATIENCE, PATIENCE).map_err(failed)?;
        let connection = Handle::new(WinHttpConnect(session.0, &HSTRING::from(server), port, 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = Handle::new(WinHttpOpenRequest(connection.0, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(failed)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(failed)?;
        let (mut status, mut length) = (0u32, 4u32);
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&raw mut status).cast()), &mut length, std::ptr::null_mut()).map_err(failed)?;
        if status != 200 { return Err(io::Error::other(format!("The server answered with {status}."))); }
        let (mut all, mut part) = (Vec::new(), vec![0u8; 1 << 16]);
        loop {
            if cancel.load(Ordering::Relaxed) { return Err(ErrorKind::Interrupted.into()); }
            let mut read = 0;
            WinHttpReadData(request.0, part.as_mut_ptr().cast(), part.len() as u32, &mut read).map_err(failed)?;
            if read == 0 { return Ok(all); }
            all.extend_from_slice(&part[..read as usize]);
            if all.len() > most { return Err(ErrorKind::InvalidData.into()); }
            progress(all.len());
        }
    }
}

/// The checksum that GitHub shows beside a file.
pub fn sha256(data: &[u8]) -> io::Result<String> {
    let mut sum = [0u8; 32];
    // SAFETY: both places are as long as Windows is told.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut sum) }.ok().map_err(|error| io::Error::other(error.message()))?;
    Ok(sum.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_checksums() {
        assert_eq!(parts("https://api.github.com/repos/latest"), Some((true, "api.github.com", 443, "/repos/latest".into())));
        assert_eq!(parts("http://127.0.0.1:8080/a?b"), Some((false, "127.0.0.1", 8080, "/a?b".into())));
        for wrong in ["http://github.com/a", "http://127.0.0.1.example.com/a", "ftp://a/b", "https://", "C:\\a", ""] { assert_eq!(parts(wrong), None, "{wrong}"); }
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
