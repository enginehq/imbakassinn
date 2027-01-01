//! Reminders through Windows' own notifications, which it shows by its own clock, so they come even
//! when the app is closed. A press opens an address of the app's own, `imbakassinn:`, and a second
//! copy started that way tells the one already running.

use std::path::Path;
use std::sync::{Mutex, PoisonError};

use chrono::Utc;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::DateTime;
use windows::UI::Notifications::{
    NotificationSetting, ScheduledToastNotification, ToastNotification, ToastNotificationManager, ToastNotifier,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE,
    IsIconic, RegisterClassW, SW_RESTORE, SendMessageW, SetForegroundWindow, ShowWindow, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_COPYDATA, WNDCLASSW,
};
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::player::find_window;
use crate::settings::{self, Reminder};

/// What Windows knows the app by.
const ID: PCWSTR = w!("is.imbakassinn.app");
const LISTENER: PCWSTR = w!("ImbakassinnListener");
const PRESS: &str = "imbakassinn:reminder/";
/// Between 1601, which Windows counts from, and 1970.
const SINCE_1601: i64 = 11_644_473_600;

static PRESSED: Mutex<Option<String>> = Mutex::new(None);

fn press(text: &str) {
    if let Some(id) = text.strip_prefix(PRESS) {
        *PRESSED.lock().unwrap_or_else(PoisonError::into_inner) = Some(id.trim_end_matches('/').to_owned());
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message != WM_COPYDATA {
        // SAFETY: passes on what Windows gave.
        return unsafe { DefWindowProcW(window, message, w, l) };
    }
    // SAFETY: with this message Windows passes a live description of bytes it keeps until it returns.
    unsafe {
        let data = &*(l.0 as *const COPYDATASTRUCT);
        if !data.lpData.is_null() {
            let text = std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize);
            press(&String::from_utf8_lossy(text));
        }
        if let Some(app) = find_window() {
            if IsIconic(app).as_bool() {
                let _ = ShowWindow(app, SW_RESTORE);
            }
            let _ = SetForegroundWindow(app);
        }
    }
    LRESULT(1)
}

/// Passes `text` to a copy of the app that is running already, and shows its window.
fn tell_running(text: &str) -> bool {
    // SAFETY: the names and the text outlive the calls.
    unsafe {
        let Ok(other) = FindWindowExW(Some(HWND_MESSAGE), None, LISTENER, None) else { return false };
        let mut process = 0;
        GetWindowThreadProcessId(other, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        let data = COPYDATASTRUCT { dwData: 0, cbData: text.len() as u32, lpData: text.as_ptr() as _ };
        SendMessageW(other, WM_COPYDATA, None, Some(LPARAM(&raw const data as isize))).0 == 1
    }
}

fn register(key: &str, name: PCWSTR, value: &str) -> Result<()> {
    let value: Vec<u16> = value.encode_utf16().chain([0]).collect();
    // SAFETY: the value is as long as it says, and outlives the call.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(format!("Software\\Classes\\{key}")),
            name,
            REG_SZ.0,
            Some(value.as_ptr().cast()),
            (value.len() * 2) as u32,
        )
    }
    .ok()
}

/// Tells Windows the app's name and icon, and what opens its addresses.
fn introduce(program: &Path) -> Result<()> {
    let app = "AppUserModelId\\is.imbakassinn.app";
    register(app, w!("DisplayName"), "Imbakassinn")?;
    if let Some(folder) = settings::folder() {
        let icon = folder.join("icon.png");
        if std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&icon, crate::ICON)).is_ok() {
            register(app, w!("IconUri"), &icon.to_string_lossy())?;
        }
    }
    register("imbakassinn", PCWSTR::null(), "URL:Imbakassinn")?;
    register("imbakassinn", w!("URL Protocol"), "")?;
    register("imbakassinn\\shell\\open\\command", PCWSTR::null(), &format!("\"{}\" \"%1\"", program.display()))
}

/// Before the app starts, so that the press which opened it is heard too. Ends this copy of the app
/// if another is running.
pub fn listen() {
    let text = std::env::args().nth(1).unwrap_or_default();
    if !text.is_empty() && !text.starts_with("imbakassinn:") {
        // Rune's own arguments, for pictures of the app.
        return;
    }
    if tell_running(&text) {
        std::process::exit(0);
    }
    press(&text);
    // SAFETY: plain window setup, with names that outlive the calls.
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(ID);
        if let Ok(module) = GetModuleHandleW(None) {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(on_message),
                hInstance: module.into(),
                lpszClassName: LISTENER,
                ..Default::default()
            });
            let _ = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                LISTENER,
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(module.into()),
                None,
            );
        }
    }
    if let Ok(program) = std::env::current_exe()
        && let Err(e) = introduce(&program)
    {
        eprintln!("no reminders: {e}");
    }
}

/// The id of a reminder the viewer pressed, once.
pub fn take_pressed() -> Option<String> {
    PRESSED.lock().unwrap_or_else(PoisonError::into_inner).take()
}

fn notifier() -> Result<ToastNotifier> {
    // SAFETY: a constant text.
    ToastNotificationManager::CreateToastNotifierWithId(&unsafe { ID.to_hstring() })
}

/// Whether notifications are turned off for the app.
pub fn refused() -> bool {
    notifier().and_then(|n| n.Setting()).is_ok_and(|s| s != NotificationSetting::Enabled)
}

/// Windows drops what is scheduled by an app it has never shown anything from, without a word. So the
/// first time it gets a notification that doesn't pop up, and is taken away again.
fn be_known(notifier: &ToastNotifier) -> Result<()> {
    if notifier.Setting().is_ok() {
        return Ok(());
    }
    let words = XmlDocument::new()?;
    words.LoadXml(&HSTRING::from("<toast><visual><binding template=\"ToastGeneric\"><text>Imbakassinn</text></binding></visual></toast>"))?;
    let toast = ToastNotification::CreateToastNotification(&words)?;
    toast.SetSuppressPopup(true)?;
    notifier.Show(&toast)?;
    // SAFETY: a constant text.
    ToastNotificationManager::History()?.ClearWithId(&unsafe { ID.to_hstring() })
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn add(reminder: &Reminder) {
    if reminder.start <= Utc::now() {
        return;
    }
    let added = || -> Result<()> {
        let words = XmlDocument::new()?;
        words.LoadXml(&HSTRING::from(format!(
            "<toast activationType=\"protocol\" launch=\"{PRESS}{}\"><visual><binding template=\"ToastGeneric\">\
             <text>{}</text><text>Er að byrja á {}</text></binding></visual></toast>",
            reminder.id(),
            escaped(&reminder.title),
            reminder.channel.name(),
        )))?;
        let at = DateTime { UniversalTime: (reminder.start.timestamp() + SINCE_1601) * 10_000_000 };
        let toast = ScheduledToastNotification::CreateScheduledToastNotification(&words, at)?;
        toast.SetTag(&HSTRING::from(reminder.id()))?;
        let notifier = notifier()?;
        be_known(&notifier)?;
        notifier.AddToSchedule(&toast)
    };
    if let Err(e) = added() {
        eprintln!("no reminder: {e}");
    }
}

pub fn remove(reminder: &Reminder) {
    let removed = || -> Result<()> {
        let notifier = notifier()?;
        for toast in notifier.GetScheduledToastNotifications()? {
            if toast.Tag()? == reminder.id().as_str() {
                notifier.RemoveFromSchedule(&toast)?;
            }
        }
        Ok(())
    };
    let _ = removed();
}
