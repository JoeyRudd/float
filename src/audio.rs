//! Speaker and microphone levels, and switching between outputs.

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::core::{GUID, PCWSTR, Result, implement};

use crate::policy;

/// Marks changes Float makes itself, so it can tell them from everyone else's.
const OURS: GUID = GUID::from_u128(0x6f0c1b0e_5d0a_4c53_9a0e_7f10a7f1d001);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Change {
    Output,
    Mic,
    /// A device was plugged in, removed or made the default.
    Devices,
}

/// Called on a Windows audio thread, so it should only pass the news on.
pub type Tell = fn(isize, Change);

#[implement(IAudioEndpointVolumeCallback)]
struct OnLevel(isize, Tell, Change);

impl IAudioEndpointVolumeCallback_Impl for OnLevel_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        if !data.is_null() && unsafe { (*data).guidEventContext } != OURS {
            (self.1)(self.0, self.2);
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct OnDevices(isize, Tell);

impl IMMNotificationClient_Impl for OnDevices_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        (self.1)(self.0, Change::Devices);
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        (self.1)(self.0, Change::Devices);
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

struct Endpoint {
    level: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Endpoint {
    fn new(device: &IMMDevice, hwnd: isize, tell: Tell, what: Change) -> Result<Self> {
        unsafe {
            let level: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let callback: IAudioEndpointVolumeCallback = OnLevel(hwnd, tell, what).into();
            level.RegisterControlChangeNotify(&callback)?;
            Ok(Self { level, callback })
        }
    }

    fn muted(&self) -> bool {
        unsafe { self.level.GetMute() }.is_ok_and(|m| m.as_bool())
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = unsafe { self.level.UnregisterControlChangeNotify(&self.callback) };
    }
}

pub struct Audio {
    devices: IMMDeviceEnumerator,
    watcher: IMMNotificationClient,
    hwnd: isize,
    tell: Tell,
    output: Option<Endpoint>,
    mic: Option<Endpoint>,
}

/// What the notch needs to know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Levels {
    /// 0..=100, or 0 when muted. `None` without an output device.
    pub volume: Option<i32>,
    /// `None` without a microphone.
    pub mic_muted: Option<bool>,
    pub headphones: bool,
    /// There is another output to switch to.
    pub can_switch: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub id: Vec<u16>,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Headphones,
    Speakers,
    Other,
}

impl Audio {
    pub fn new(hwnd: isize, tell: Tell) -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let watcher: IMMNotificationClient = OnDevices(hwnd, tell).into();
            devices.RegisterEndpointNotificationCallback(&watcher)?;
            let mut a = Self { devices, watcher, hwnd, tell, output: None, mic: None };
            a.reopen();
            Ok(a)
        }
    }

    /// Follow whatever Windows now calls the default devices.
    pub fn reopen(&mut self) {
        let open = |flow, role, what| unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(flow, role).ok()?;
            Endpoint::new(&device, self.hwnd, self.tell, what).ok()
        };
        let (output, mic) = (
            open(eRender, eConsole, Change::Output),
            // The one calls use.
            open(eCapture, eCommunications, Change::Mic),
        );
        self.output = output;
        self.mic = mic;
    }

    pub fn levels(&self) -> Levels {
        let volume = self.output.as_ref().and_then(|o| {
            let v = unsafe { o.level.GetMasterVolumeLevelScalar() }.ok()?;
            Some(if o.muted() { 0 } else { (v * 100.0).round() as i32 })
        });
        let outputs = self.outputs().unwrap_or_default();
        let current = self.current().ok();
        let now = outputs.iter().position(|o| Some(&o.id) == current.as_ref());
        Levels {
            volume,
            mic_muted: self.mic.as_ref().map(Endpoint::muted),
            headphones: now.is_some_and(|i| outputs[i].kind == Kind::Headphones),
            can_switch: policy::available() && now.and_then(|i| other(&outputs, i)).is_some(),
        }
    }

    pub fn set_volume(&self, to: i32) {
        if let Some(o) = &self.output {
            unsafe {
                let _ = o.level.SetMasterVolumeLevelScalar(to as f32 / 100.0, &OURS);
                if to > 0 && o.muted() {
                    let _ = o.level.SetMute(false, &OURS);
                }
            }
        }
    }

    pub fn toggle_mic(&self) {
        if let Some(m) = &self.mic {
            let _ = unsafe { m.level.SetMute(!m.muted(), &OURS) };
        }
    }

    /// Make the other output the default. Windows then reports the change back.
    pub fn switch_output(&self) -> Result<()> {
        let (outputs, current) = (self.outputs()?, self.current()?);
        let next = outputs.iter().position(|o| o.id == current).and_then(|i| other(&outputs, i));
        next.map_or(Ok(()), |i| policy::set_default(&outputs[i].id))
    }

    pub fn current(&self) -> Result<Vec<u16>> {
        unsafe { id(&self.devices.GetDefaultAudioEndpoint(eRender, eConsole)?) }
    }

    pub fn outputs(&self) -> Result<Vec<Output>> {
        unsafe {
            let all = self.devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            (0..all.GetCount()?)
                .map(|i| {
                    let d = all.Item(i)?;
                    let form =
                        d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_AudioEndpoint_FormFactor)?;
                    let kind = match u32::try_from(&form).map(|f| EndpointFormFactor(f as i32)) {
                        Ok(f) if f == Headphones || f == Headset => Kind::Headphones,
                        Ok(f) if f == Speakers => Kind::Speakers,
                        _ => Kind::Other,
                    };
                    Ok(Output { id: id(&d)?, kind })
                })
                .collect()
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        let _ = unsafe { self.devices.UnregisterEndpointNotificationCallback(&self.watcher) };
    }
}

/// A device id with its closing zero.
unsafe fn id(d: &IMMDevice) -> Result<Vec<u16>> {
    unsafe {
        let p = d.GetId()?;
        let mut v = p.as_wide().to_vec();
        v.push(0);
        CoTaskMemFree(Some(p.as_ptr().cast()));
        Ok(v)
    }
}

/// Which output the button goes to: headphones and speakers swap with each other,
/// and anything else, such as a monitor, is only used when that is all there is.
fn other(all: &[Output], now: usize) -> Option<usize> {
    let find = |k: Kind| all.iter().position(|o| o.kind == k).filter(|i| *i != now);
    let first = if all[now].kind == Kind::Headphones { Kind::Speakers } else { Kind::Headphones };
    let second = if first == Kind::Speakers { Kind::Other } else { Kind::Speakers };
    find(first).or_else(|| find(second)).or_else(|| (0..all.len()).find(|i| *i != now))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outputs(kinds: &[Kind]) -> Vec<Output> {
        kinds.iter().enumerate().map(|(i, k)| Output { id: vec![i as u16], kind: *k }).collect()
    }

    #[test]
    fn headphones_and_speakers_swap_past_a_monitor() {
        let all = outputs(&[Kind::Other, Kind::Speakers, Kind::Headphones]);
        assert_eq!(other(&all, 2), Some(1));
        assert_eq!(other(&all, 1), Some(2));
        assert_eq!(other(&all, 0), Some(2));
    }

    #[test]
    fn falls_back_to_whatever_else_there_is() {
        assert_eq!(other(&outputs(&[Kind::Headphones, Kind::Other]), 0), Some(1));
        assert_eq!(other(&outputs(&[Kind::Speakers, Kind::Speakers]), 0), Some(1));
        assert_eq!(other(&outputs(&[Kind::Speakers]), 0), None);
    }
}
