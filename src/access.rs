//! The one permission the FPS counter needs: membership of Performance Log Users.
//!
//! Windows lets only that group and administrators listen to event tracing. When someone
//! turns FPS on, Float starts a copy of itself as administrator that adds them to the
//! group and ends. Windows notices at the next sign-in. Float itself never runs as
//! administrator.

use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::NetManagement::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{BOOL, Error, HSTRING, PCWSTR, PWSTR, Result, w};

const LOG_USERS: PCWSTR = w!("S-1-5-32-559");
const ADMINS: PCWSTR = w!("S-1-5-32-544");
/// How the copy that runs as administrator is told what to do.
pub const FLAG: &str = "--allow-fps";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Ready,
    /// Allowed, once they have signed out and back in.
    AfterSignIn,
    Missing,
}

/// A security id made from its text form.
struct Sid(PSID);

impl Sid {
    fn new(text: PCWSTR) -> Result<Self> {
        let mut sid = PSID::default();
        unsafe { ConvertStringSidToSidW(text, &mut sid)? };
        Ok(Self(sid))
    }
}

impl Drop for Sid {
    fn drop(&mut self) {
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

pub fn now() -> Access {
    // Lets the probe take pictures of each state.
    match std::env::var("FLOAT_FPS_ACCESS").as_deref() {
        Ok("missing") => return Access::Missing,
        Ok("after sign-in") => return Access::AfterSignIn,
        _ => {}
    }
    if in_token(LOG_USERS) || in_token(ADMINS) {
        Access::Ready
    } else if is_member().unwrap_or(false) {
        Access::AfterSignIn
    } else {
        Access::Missing
    }
}

/// Whether this run of Float has the rights of a group.
fn in_token(group: PCWSTR) -> bool {
    let mut yes = BOOL(0);
    let Ok(sid) = Sid::new(group) else { return false };
    unsafe { CheckTokenMembership(None, sid.0, &mut yes) }.is_ok() && yes.as_bool()
}

/// Run `f` on the id of the person Float is running for.
fn with_me<R>(f: impl FnOnce(PSID) -> R) -> Result<R> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        // Big enough for the longest id, and aligned for the struct in front of it.
        let mut buffer = [0u64; 32];
        let (to, size) = (Some(buffer.as_mut_ptr().cast()), size_of_val(&buffer) as u32);
        let got = GetTokenInformation(token, TokenUser, to, size, &mut 0);
        let _ = CloseHandle(token);
        got?;
        Ok(f((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid))
    }
}

/// The group's name, which is different in each language of Windows.
fn group_name() -> Result<Vec<u16>> {
    let sid = Sid::new(LOG_USERS)?;
    let (mut name, mut domain) = (vec![0u16; 256], [0u16; 256]);
    let (mut n, mut d) = (256, 256);
    let mut kind = SID_NAME_USE::default();
    unsafe {
        LookupAccountSidW(
            None,
            sid.0,
            Some(PWSTR(name.as_mut_ptr())),
            &mut n,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut d,
            &mut kind,
        )?;
    }
    Ok(name)
}

fn is_member() -> Result<bool> {
    let group = group_name()?;
    unsafe {
        let (mut list, mut count, mut total) = (std::ptr::null_mut(), 0, 0);
        let name = PCWSTR(group.as_ptr());
        let done = NetLocalGroupGetMembers(
            None,
            name,
            0,
            &mut list,
            u32::MAX,
            &mut count,
            &mut total,
            None,
        );
        WIN32_ERROR(done).ok()?;
        let all = match count {
            0 => &[][..],
            n => std::slice::from_raw_parts(list.cast::<LOCALGROUP_MEMBERS_INFO_0>(), n as usize),
        };
        let found = with_me(|me| all.iter().any(|m| EqualSid(m.lgrmi0_sid, me).is_ok()));
        NetApiBufferFree(Some(list.cast()));
        found
    }
}

/// Have Windows ask for an administrator's OK, then add this person to the group.
/// Returns once that is done or turned down. Shows a prompt, so don't hold the app.
pub fn ask() -> Result<()> {
    unsafe {
        let me = with_me(|sid| {
            let mut text = PWSTR::null();
            ConvertSidToStringSidW(sid, &mut text)?;
            let out = String::from_utf16_lossy(text.as_wide());
            LocalFree(Some(HLOCAL(text.0.cast())));
            Ok::<_, Error>(out)
        })??;
        let exe = std::env::current_exe().map_err(|_| Error::from(ERROR_FILE_NOT_FOUND))?;
        let exe = HSTRING::from(exe.as_os_str());
        // The prompt may be answered with another account, so say who this is for.
        let args = HSTRING::from(format!("{FLAG} {me}"));
        let mut run = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut run)?;
        let mut code = 1;
        WaitForSingleObject(run.hProcess, 15_000);
        let got = GetExitCodeProcess(run.hProcess, &mut code);
        let _ = CloseHandle(run.hProcess);
        got?;
        WIN32_ERROR(code).ok()
    }
}

/// The part that runs as administrator. Returns a Windows error code.
pub fn grant(person: &str) -> i32 {
    let add = || {
        let sid = Sid::new(PCWSTR(HSTRING::from(person).as_ptr()))?;
        let group = group_name()?;
        let who = LOCALGROUP_MEMBERS_INFO_0 { lgrmi0_sid: sid.0 };
        let done = unsafe {
            NetLocalGroupAddMembers(None, PCWSTR(group.as_ptr()), 0, (&raw const who).cast(), 1)
        };
        // Being in there already is just as good.
        if done == ERROR_MEMBER_IN_ALIAS.0 { Ok(()) } else { WIN32_ERROR(done).ok() }
    };
    match add() {
        Ok(()) => 0,
        Err(e) => WIN32_ERROR::from_error(&e).map_or(1, |e| e.0 as i32),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_group_and_this_person() {
        assert!(group_name().unwrap()[0] != 0);
        assert!(with_me(|sid| unsafe { IsValidSid(sid) }.as_bool()).unwrap());
        assert!(is_member().is_ok());
    }

    #[test]
    fn nonsense_is_turned_down() {
        assert_ne!(grant("not an id"), 0);
    }
}
