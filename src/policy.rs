//! Changing the default output, which Windows has no public way to do.
//!
//! `IPolicyConfig` is undocumented, though the sound settings and many audio tools
//! rely on it. All of it stays in this file: if a Windows update removes it,
//! `available` turns false and only the output button is disabled.

use std::sync::OnceLock;

use windows::Win32::Media::Audio::{eConsole, eMultimedia};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{GUID, HRESULT, PCWSTR, Result, interface};
use windows_core::IUnknown;

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

// Only `set_default_endpoint` is ever called. The others hold its place in the table.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self) -> HRESULT;
    fn get_device_format(&self) -> HRESULT;
    fn reset_device_format(&self) -> HRESULT;
    fn set_device_format(&self) -> HRESULT;
    fn get_processing_period(&self) -> HRESULT;
    fn set_processing_period(&self) -> HRESULT;
    fn get_share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn get_property_value(&self) -> HRESULT;
    fn set_property_value(&self) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
}

fn create() -> Result<IPolicyConfig> {
    unsafe { CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL) }
}

pub fn available() -> bool {
    static YES: OnceLock<bool> = OnceLock::new();
    *YES.get_or_init(|| create().is_ok())
}

/// `id` must end with a zero.
pub fn set_default(id: &[u16]) -> Result<()> {
    assert_eq!(id.last(), Some(&0));
    let policy = create()?;
    // The device used for calls is a separate choice in Windows, so leave it alone.
    for role in [eConsole, eMultimedia] {
        unsafe { policy.set_default_endpoint(PCWSTR(id.as_ptr()), role.0).ok()? };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    /// Selects the output that is already selected, so nothing changes.
    /// Needs a sound device: `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn windows_still_accepts_the_undocumented_call() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        let audio = crate::audio::Audio::new(0, |_, _| {}).unwrap();
        assert!(super::available());
        let current = audio.current().unwrap();
        super::set_default(&current).unwrap();
        assert_eq!(audio.current().unwrap(), current);
    }
}
