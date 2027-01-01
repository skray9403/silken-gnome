//! Clock text and power actions.
use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID, SYSTEMTIME};
use windows::Win32::Globalization::*;
use windows::Win32::Security::*;
use windows::Win32::System::{Power::SetSuspendState, Shutdown::*, SystemInformation::{GetLocalTime, GetTickCount64}, Threading::*};
use windows::core::*;
use shell_core::calendar::Day;

/// Date and time in the user's regional format, and milliseconds until the next minute.
pub fn clock() -> (String, u32) {
    unsafe {
        let now: SYSTEMTIME = GetLocalTime();
        let (mut t, mut d) = ([0u16; 64], [0u16; 64]);
        GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&now), None, Some(&mut t));
        GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), Some(&now), w!("ddd d MMM"), Some(&mut d), None);
        (format!("{}   {}", crate::text(&d), crate::text(&t)), 60_000 - (now.wSecond as u32 * 1000 + now.wMilliseconds as u32).min(59_999) + 20)
    }
}

/// Today in the local time zone.
pub fn today() -> Day { let n = unsafe { GetLocalTime() }; Day { year: n.wYear.into(), month: n.wMonth.into(), day: n.wDay.into() } }
/// A day as Windows writes it in the user's language. `how` uses Windows' letters, such as "MMMM yyyy".
pub fn written(d: Day, how: &str) -> String {
    let t = SYSTEMTIME { wYear: d.year as u16, wMonth: d.month as u16, wDay: d.day as u16, ..Default::default() };
    let mut b = [0u16; 80];
    unsafe { GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), Some(&t), PCWSTR(crate::wide(how).as_ptr()), Some(&mut b), None); }
    crate::text(&b)
}
/// The day a week starts on for the user, where 0 is Monday, and the shortest names of the days from Monday on.
pub fn week() -> (u32, [String; 7]) {
    let ask = |what| { let mut b = [0u16; 80]; unsafe { GetLocaleInfoEx(PCWSTR::null(), what, Some(&mut b)); } crate::text(&b) };
    (ask(LOCALE_IFIRSTDAYOFWEEK).parse().unwrap_or(0), std::array::from_fn(|i| ask(LOCALE_SSHORTESTDAYNAME1 + i as u32)))
}
/// Milliseconds since Windows started, also while the PC slept. Setting the clock doesn't change it.
pub fn ticks() -> i64 { unsafe { GetTickCount64() as i64 } }
/// The sound that Windows plays for reminders, as chosen in its settings. Silent if the user turned it off there.
pub fn chime() {
    use windows::Win32::Media::Audio::*;
    // Finding and starting it may take a moment.
    let _ = std::thread::Builder::new().name("chime".into()).spawn(|| unsafe { let _ = PlaySoundW(w!("Notification.Reminder"), None, SND_ALIAS | SND_NODEFAULT | SND_SYSTEM | SND_SYNC); });
}

/// Year, month, day, hour, minute and second of a time on the user's clock.
pub(crate) fn local(t: std::time::SystemTime) -> [u32; 6] {
    use windows::Win32::{Foundation::FILETIME, System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime}};
    // Windows counts in tenths of a microsecond from 1601.
    let n = t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_nanos() / 100) as u64) + 116_444_736_000_000_000;
    let (mut a, mut b) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 }, &mut a);
        if SystemTimeToTzSpecificLocalTime(None, &a, &mut b).is_err() { b = a }
    }
    [b.wYear, b.wMonth, b.wDay, b.wHour, b.wMinute, b.wSecond].map(u32::from)
}
/// A time of day on the user's clock, as Windows writes it, from seconds since 1970.
pub fn time_of(seconds: i64) -> String {
    let [year, month, day, hour, minute, _] = local(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds.max(0) as u64)).map(|n| n as u16);
    let mut b = [0u16; 64];
    unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&SYSTEMTIME { wYear: year, wMonth: month, wDay: day, wHour: hour, wMinute: minute, ..Default::default() }), None, Some(&mut b)); }
    crate::text(&b)
}
/// The day that a time in seconds since 1970 falls on.
pub fn day_of(seconds: i64) -> Day { let [year, month, day, ..] = local(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds.max(0) as u64)); Day { year: year as i32, month, day } }

/// Keeps the PC and its screens on for as long as someone holds it. Windows ends it with our program, however that ends.
pub struct Awake(HANDLE);
unsafe impl Send for Awake {}
impl Awake {
    pub fn new() -> Option<Self> {
        use windows::Win32::System::Power::*;
        let mut why = crate::wide("The user keeps this PC awake");
        let r = REASON_CONTEXT { Version: 0, Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING, Reason: REASON_CONTEXT_0 { SimpleReasonString: PWSTR(why.as_mut_ptr()) } };
        unsafe {
            let me = Self(PowerCreateRequest(&r).ok()?);
            [PowerRequestSystemRequired, PowerRequestDisplayRequired].into_iter().all(|k| PowerSetRequest(me.0, k).is_ok()).then_some(me)
        }
    }
}
impl Drop for Awake { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } } }

/// The one that the user turned on, in the notch or in the Control Center. Both show the same.
static AWAKE: std::sync::Mutex<Option<Awake>> = std::sync::Mutex::new(None);
pub fn stays_awake() -> bool { AWAKE.lock().unwrap_or_else(|e| e.into_inner()).is_some() }
pub fn stay_awake(on: bool) { let mut a = AWAKE.lock().unwrap_or_else(|e| e.into_inner()); if on != a.is_some() { *a = if on { Awake::new() } else { None } } }

/// Milliseconds since 1970, in universal time.
pub fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power { Lock, Sleep, SignOut, Restart, ShutDown }

/// Apps with unsaved work can still stop signing out, a restart or a shutdown.
pub fn power(p: Power) -> Result<()> {
    unsafe {
        if p == Power::Lock { return LockWorkStation() }
        if p == Power::SignOut { return ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_FLAG_PLANNED) }
        allow_shutdown()?;
        match p {
            Power::Sleep => if SetSuspendState(false, false, false) { Ok(()) } else { Err(Error::from_thread()) },
            Power::Restart => ExitWindowsEx(EWX_REBOOT, SHTDN_REASON_FLAG_PLANNED),
            _ => ExitWindowsEx(EWX_POWEROFF, SHTDN_REASON_FLAG_PLANNED),
        }
    }
}
unsafe fn allow_shutdown() -> Result<()> {
    unsafe {
        let (mut token, mut id) = (HANDLE::default(), LUID::default());
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)?;
        let done = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut id).and_then(|_| {
            let p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED }] };
            AdjustTokenPrivileges(token, false, Some(&p), 0, None, None)
        });
        let _ = CloseHandle(token);
        done
    }
}

/// Days since 30 December 1899 in universal time, which is how the file index counts.
pub fn days() -> f64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64()) / 86400. + 25569. }

/// Seconds since 1970, in universal time.
pub fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

/// The Windows version, such as "10.0.26100".
pub fn windows() -> String {
    let mut v = windows::Win32::System::SystemInformation::OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<windows::Win32::System::SystemInformation::OSVERSIONINFOW>() as u32, ..Default::default() };
    unsafe { let _ = windows::Wdk::System::SystemServices::RtlGetVersion(&mut v); }
    format!("{}.{}.{}", v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber)
}

/// The user's full name, or else the name of the account.
pub(crate) fn person() -> Option<String> {
    use windows::Win32::{NetworkManagement::NetManagement::*, System::WindowsProgramming::GetUserNameW};
    unsafe {
        let (mut b, mut n) = ([0u16; 257], 257);
        GetUserNameW(Some(PWSTR(b.as_mut_ptr())), &mut n).ok()?;
        let mut info = std::ptr::null_mut();
        let full = (NetUserGetInfo(PCWSTR::null(), PCWSTR(b.as_ptr()), 10, &mut info) == NERR_Success).then(|| (*(info as *const USER_INFO_10)).usri10_full_name.to_string().ok()).flatten();
        if !info.is_null() { NetApiBufferFree(Some(info as _)); }
        full.or_else(|| Some(crate::text(&b))).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).or_else(|| Some(crate::text(&b)))
    }
}

/// Milliseconds since Windows created this process.
pub fn age() -> u64 {
    use windows::Win32::{Foundation::FILETIME, System::SystemInformation::GetSystemTimePreciseAsFileTime};
    let (mut born, mut a, mut b, mut c) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), &mut born, &mut a, &mut b, &mut c);
        n(GetSystemTimePreciseAsFileTime()).saturating_sub(n(born)) / 10_000
    }
}

/// Virtual desktop actions triggered from the GNOME-style Overview workspace strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desktop { Previous, Next, New }

/// Switches to the previous/next Windows virtual desktop or creates a new one via Win+Ctrl shortcuts.
pub fn desktop(action: Desktop) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
        VK_CONTROL, VK_D, VK_LEFT, VK_LWIN, VK_RIGHT,
    };
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                ..Default::default()
            },
        },
    };
    let vk = match action {
        Desktop::Previous => VK_LEFT,
        Desktop::Next => VK_RIGHT,
        Desktop::New => VK_D,
    };
    let inputs = [
        key(VK_LWIN, false),
        key(VK_CONTROL, false),
        key(vk, false),
        key(vk, true),
        key(VK_CONTROL, true),
        key(VK_LWIN, true),
    ];
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32); }
}
