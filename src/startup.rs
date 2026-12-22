//! Start with Windows: one value in the person's own part of the registry.
//!
//! The switch in settings always shows what Windows has, so it isn't kept anywhere else.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, Result, w};

use crate::app::IN_TRAY;

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Where Task Manager notes the startup apps someone has switched off.
const APPROVED: PCWSTR =
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
const NAME: PCWSTR = w!("Float");

/// `installer/float.iss` writes the same value.
fn command() -> Option<String> {
    Some(format!("\"{}\" {IN_TRAY}", std::env::current_exe().ok()?.display()))
}

pub fn is_on() -> bool {
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    let to = Some(text.as_mut_ptr().cast());
    let found = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, to, Some(&mut size))
    };
    if found != ERROR_SUCCESS {
        return false;
    }
    let n = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    // Another copy of Float, or one that has since moved, doesn't count.
    command().is_some_and(|c| c.eq_ignore_ascii_case(&String::from_utf16_lossy(&text[..n])))
        && !switched_off()
}

fn switched_off() -> bool {
    let mut state = [0u8; 12];
    let mut size = size_of_val(&state) as u32;
    let to = Some(state.as_mut_ptr().cast());
    let found = unsafe {
        let kind = RRF_RT_REG_BINARY;
        RegGetValueW(HKEY_CURRENT_USER, APPROVED, NAME, kind, None, to, Some(&mut size))
    };
    found == ERROR_SUCCESS && state[0] & 1 == 1
}

pub fn set(on: bool) -> Result<()> {
    unsafe {
        let done = if on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, NAME);
            let text: Vec<u16> =
                command().unwrap_or_default().encode_utf16().chain(Some(0)).collect();
            let data = Some(text.as_ptr().cast());
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, data, text.len() as u32 * 2)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME)
        };
        if done == ERROR_FILE_NOT_FOUND { Ok(()) } else { done.ok() }
    }
}

#[cfg(test)]
mod tests {
    /// Writes to this account's startup list and cleans up after itself, but would drop
    /// a real entry, so it only runs when asked: `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn turns_on_and_off() {
        assert!(!super::is_on());
        super::set(true).unwrap();
        assert!(super::is_on());
        super::set(false).unwrap();
        assert!(!super::is_on());
        super::set(false).unwrap();
    }
}
