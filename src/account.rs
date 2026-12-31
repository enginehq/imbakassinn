//! Signing in at RÚV, for programmes it only shows signed-in viewers outside Iceland.
//!
//! The sign-in happens on RÚV's own page, in a web view. The requests that need it run in that web
//! view too, so the login stays in WebKit's storage and never passes through this app.

use std::cell::RefCell;
use std::rc::Rc;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBackingStoreType, NSColor, NSWindow, NSWindowStyleMask};
use objc2_foundation::{
    NSDictionary, NSError, NSPoint, NSRect, NSSize, NSString, NSURL, NSURLRequest,
};
use objc2_web_kit::{WKContentWorld, WKWebView, WKWebViewConfiguration};
use rune::Waker;

const HOST: &str = "www.ruv.is";
/// A page with nothing on it but the answer, on the host the requests have to come from.
const HOME: &str = "https://www.ruv.is/auth/is-authenticated";
const SIGN_IN: &str = "https://www.ruv.is/auth/login?returnTo=https%3A%2F%2Fwww.ruv.is%2Fauth%2Fis-authenticated";
const SIGN_OUT: &str = "https://www.ruv.is/auth/logout?returnTo=https%3A%2F%2Fwww.ruv.is%2Fauth%2Fis-authenticated";

const IS_SIGNED_IN: &str = "
    const r = await fetch('/auth/is-authenticated', { cache: 'no-store' });
    return (await r.json()).isAuthenticated === true ? 'yes' : 'no';";
const GET_ADDRESS: &str = "
    const r = await fetch('/auth/get-url', {
        method: 'POST',
        headers: { 'Content-type': 'application/json' },
        body: JSON.stringify({ url }),
    });
    if (r.status === 401) return '';
    return (await r.json()).tokenized_url || '';";

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    SignedIn(bool),
    /// The viewer's own address for `url`; `None` when RÚV wants a sign-in first.
    Address { url: String, own: Option<String> },
    /// RÚV couldn't be reached to ask for `url`.
    Unreachable { url: String },
}

pub struct Account {
    mtm: MainThreadMarker,
    web: Retained<WKWebView>,
    window: Option<Retained<NSWindow>>,
    /// Whether to ask who is signed in once the page has loaded.
    ask: bool,
    /// Addresses wanted while the page was still loading.
    waiting: Vec<String>,
    answers: Rc<RefCell<Vec<Answer>>>,
    waker: Waker,
}

impl Account {
    /// `None` off the main thread, where WebKit can't be used.
    pub fn new(waker: Waker) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(480.0, 720.0));
        // SAFETY: plain WebKit setup on the main thread. The standard configuration keeps the
        // login between launches.
        let web = unsafe {
            let configuration = WKWebViewConfiguration::new(mtm);
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &configuration)
        };
        let mut account = Self {
            mtm,
            web,
            window: None,
            ask: true,
            waiting: Vec::new(),
            answers: Rc::default(),
            waker,
        };
        account.open(HOME);
        Some(account)
    }

    fn open(&mut self, address: &str) {
        self.ask = true;
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(address)) {
            // SAFETY: main thread, as `self` can't leave it.
            unsafe { self.web.loadRequest(&NSURLRequest::requestWithURL(&url)) };
        }
    }

    /// Opens RÚV's sign-in page in its own window.
    pub fn sign_in(&mut self) {
        if let Some(window) = &self.window {
            window.makeKeyAndOrderFront(None);
            return;
        }
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Resizable;
        // SAFETY: a plain window on the main thread, kept alive by `self.window` and not released
        // by AppKit when the viewer closes it.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(self.mtm),
                self.web.frame(),
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setTitle(&NSString::from_str("Innskráning hjá RÚV"));
        window.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
            0.07, 0.07, 0.08, 1.0,
        )));
        self.web.setAlphaValue(0.0);
        window.setContentView(Some(&self.web));
        window.center();
        window.makeKeyAndOrderFront(None);
        self.window = Some(window);
        self.open(SIGN_IN);
    }

    pub fn sign_out(&mut self) {
        self.open(SIGN_OUT);
    }

    /// Asks RÚV for the viewer's own address for a video.
    pub fn address_for(&mut self, url: &str) {
        self.waiting.push(url.to_owned());
        // Offline earlier, or on some other page: start over from the page the request needs.
        if self.window.is_none() && !self.is_home() {
            self.open(HOME);
        }
    }

    /// Whether the web view rests on RÚV's own page, and not in the middle of a sign-in.
    fn is_home(&self) -> bool {
        // SAFETY: main thread, as `self` can't leave it.
        let url = unsafe { (!self.web.isLoading()).then(|| self.web.URL()) }.flatten();
        url.is_some_and(|u| {
            u.host().is_some_and(|h| h.to_string() == HOST)
                && u.path().is_some_and(|p| p.to_string() == "/auth/is-authenticated")
        })
    }

    pub fn is_signing_in(&self) -> bool {
        self.window.is_some()
    }

    /// Shows the sign-in pages only: RÚV's own page before and after them is bare JSON.
    fn cover(&self) {
        // SAFETY: main thread, as `self` can't leave it.
        let (url, loading) = unsafe { (self.web.URL(), self.web.isLoading()) };
        let elsewhere = url.and_then(|u| u.host()).is_some_and(|h| h.to_string() != HOST);
        if !elsewhere {
            self.web.setAlphaValue(0.0);
        } else if !loading {
            self.web.setAlphaValue(1.0);
        }
    }

    /// Moves things along and hands over what RÚV has answered.
    pub fn poll(&mut self) -> Vec<Answer> {
        self.cover();
        if self.is_home() {
            if let Some(window) = self.window.take() {
                window.setContentView(None);
                window.close();
            }
            if std::mem::take(&mut self.ask) {
                self.run(IS_SIGNED_IN, None, |said| {
                    Answer::SignedIn(said.as_deref() == Some("yes"))
                });
            }
            for url in std::mem::take(&mut self.waiting) {
                let asked = url.clone();
                self.run(GET_ADDRESS, Some(&url), move |said| match said {
                    Some(own) => {
                        let own = own.starts_with("https://").then_some(own);
                        Answer::Address { url: asked.clone(), own }
                    }
                    None => Answer::Unreachable { url: asked.clone() },
                });
            }
        } else if self.window.as_ref().is_some_and(|w| !w.isVisible() && !w.isMiniaturized()) {
            // Closed before signing in.
            self.window = None;
            self.open(HOME);
        }
        self.answers.take()
    }

    fn run(&self, code: &str, url: Option<&str>, answer: impl Fn(Option<String>) -> Answer + 'static) {
        let answers = self.answers.clone();
        let waker = self.waker.clone();
        let done = RcBlock::new(move |value: *mut AnyObject, _: *mut NSError| {
            // SAFETY: WebKit passes a live object or null.
            let said = unsafe { value.as_ref() }
                .and_then(|v| v.downcast_ref::<NSString>())
                .map(|s| s.to_string());
            answers.borrow_mut().push(answer(said));
            waker();
        });
        let arguments = url.map(|url| {
            let url: Retained<AnyObject> = NSString::from_str(url).into();
            NSDictionary::from_retained_objects(&[&*NSString::from_str("url")], &[url])
        });
        // SAFETY: main thread; the arguments are a string to string dictionary, and WebKit copies
        // the block.
        unsafe {
            self.web.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(code),
                arguments.as_deref(),
                None,
                &WKContentWorld::defaultClientWorld(self.mtm),
                Some(&done),
            );
        }
    }
}
