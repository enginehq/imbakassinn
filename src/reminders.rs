//! Reminders through macOS's own notifications, so they come even when the app is closed.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::{DynBlock, RcBlock};
use chrono::Utc;
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationPresentationOptions,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSound, UNTimeIntervalNotificationTrigger,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use crate::settings::Reminder;

static REFUSED: AtomicBool = AtomicBool::new(false);
static PRESSED: Mutex<Option<String>> = Mutex::new(None);

define_class!(
    // SAFETY: NSObject asks nothing of its subclasses, and this one holds no data.
    #[unsafe(super(NSObject))]
    #[name = "ImbakassinnReminders"]
    struct Delegate;

    // SAFETY: NSObjectProtocol has no requirements.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the signatures are the protocol's own, and each handler is called once.
    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
            let id = response.notification().request().identifier().to_string();
            *PRESSED.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
            done.call(());
        }
    }
);

/// `None` outside an app bundle, as in tests, where macOS would stop the program.
fn center() -> Option<Retained<UNUserNotificationCenter>> {
    NSBundle::mainBundle().bundleIdentifier()?;
    Some(UNUserNotificationCenter::currentNotificationCenter())
}

/// Before the app starts, so that the press which opened it is heard too.
pub fn listen() {
    let Some(center) = center() else { return };
    // SAFETY: a plain `init`.
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The center doesn't keep its delegate alive, and it is needed until the app quits.
    std::mem::forget(delegate);
}

/// The id of a reminder the viewer pressed, once.
pub fn take_pressed() -> Option<String> {
    PRESSED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Whether notifications are turned off for the app.
pub fn refused() -> bool {
    REFUSED.load(Ordering::Relaxed)
}

pub fn add(reminder: &Reminder) {
    let wait = (reminder.start - Utc::now()).num_milliseconds() as f64 / 1000.0;
    let Some(center) = center().filter(|_| wait > 0.0) else { return };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&reminder.title));
    content.setBody(&NSString::from_str(&format!("Er að byrja á {}", reminder.channel.name())));
    content.setSound(Some(&UNNotificationSound::defaultSound()));
    let trigger = UNTimeIntervalNotificationTrigger::triggerWithTimeInterval_repeats(wait, false);
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&reminder.id()),
        &content,
        Some(&trigger),
    );
    // macOS asks the viewer the first time only.
    let asked = RcBlock::new(|yes: Bool, _: *mut NSError| REFUSED.store(!yes.as_bool(), Ordering::Relaxed));
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &asked,
    );
    center.addNotificationRequest_withCompletionHandler(&request, None);
}

pub fn remove(reminder: &Reminder) {
    if let Some(center) = center() {
        let ids = NSArray::from_retained_slice(&[NSString::from_str(&reminder.id())]);
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
    }
}
