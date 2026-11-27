// SPDX-License-Identifier: AGPL-3.0-or-later

//! Read the current user's fixed proxy, without evaluating PAC or changing Windows.

use std::io;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};

// Deliberately no Debug: a system setting is not suitable for a diagnostic log.
pub struct Settings {
    pub enabled: bool,
    pub server: String,
    pub has_pac: bool,
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

pub fn read() -> io::Result<Settings> {
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
    let number = wide("ProxyEnable");
    let mut enabled: u32 = 0;
    let mut bytes = std::mem::size_of::<u32>() as u32;
    // SAFETY: the key/name are NUL terminated; the output points to four valid
    // bytes, and the flag restricts the value to a DWORD. RegGetValue is read-only.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER, key.as_ptr(), number.as_ptr(), RRF_RT_REG_DWORD,
            std::ptr::null_mut(), (&mut enabled as *mut u32).cast(), &mut bytes,
        )
    };
    check_status(status)?;
    let server = string(&key, "ProxyServer")?;
    let has_pac = !string(&key, "AutoConfigURL")?.trim().is_empty();
    Ok(Settings { enabled: enabled != 0, server, has_pac })
}

fn check_status(status: u32) -> io::Result<()> {
    match status {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        other => Err(io::Error::from_raw_os_error(other as i32)),
    }
}

fn string(key: &[u16], name: &str) -> io::Result<String> {
    let name = wide(name);
    let mut buffer = [0u16; 4096];
    let mut bytes = std::mem::size_of_val(&buffer) as u32;
    // SAFETY: bounded writable UTF-16 buffer, NUL-terminated names, string type
    // only. Oversized or invalid types return an error rather than allocating.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ,
            std::ptr::null_mut(), buffer.as_mut_ptr().cast(), &mut bytes,
        )
    };
    check_status(status)?;
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16(&buffer[..end])
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid system proxy encoding"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn current_user_settings_are_read_only_and_bounded() {
        let first = super::read().expect("current user's Internet Settings can be read");
        let second = super::read().expect("reading does not modify the settings");
        assert!(first.server.len() <= 16_384);
        assert!(first.enabled == second.enabled && first.server == second.server && first.has_pac == second.has_pac);
    }
}
