//! Signing in at RÚV, for programmes it only shows signed-in viewers outside Iceland.
//!
//! The sign-in happens on RÚV's own page, in a web view. The requests that need it run in that web
//! view too, so the login stays in its storage and never passes through this app.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rune::Waker;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2,
    ICoreWebView2Controller, ICoreWebView2Environment,
};
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    take_pwstr,
};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetSystemMetrics, HICON, IDC_ARROW, IsIconic,
    IsWindowVisible, LoadCursorW, LoadIconW, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_RESTORE, SW_SHOW,
    SetForegroundWindow, ShowWindow, WINDOW_EX_STYLE, WM_CLOSE, WM_SIZE, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, Result, w};

use crate::ruv::{Answer, GET_ADDRESS, HOME, HOST, IS_SIGNED_IN, SIGN_IN, SIGN_OUT};
use crate::settings;

thread_local! {
    /// The web view that fills the sign-in window.
    static FILLING: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct Web {
    controller: RefCell<Option<(ICoreWebView2Controller, ICoreWebView2)>>,
    /// The page to open once the web view is there.
    first: RefCell<String>,
    loading: Cell<bool>,
    /// The last page couldn't be fetched, or there is no web view on this computer.
    failed: Cell<bool>,
}

pub struct Account {
    window: HWND,
    web: Rc<Web>,
    signing_in: bool,
    /// Whether to ask who is signed in once the page has loaded.
    ask: bool,
    /// Addresses wanted while the page was still loading.
    waiting: Vec<String>,
    answers: Rc<RefCell<Vec<Answer>>>,
    waker: Waker,
}

fn fill(window: HWND, controller: &ICoreWebView2Controller) {
    let mut room = RECT::default();
    // SAFETY: a live window and web view, on their own thread.
    unsafe {
        if GetClientRect(window, &mut room).is_ok() {
            let _ = controller.SetBounds(room);
        }
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        // The web view is needed after the viewer closes the window.
        WM_CLOSE => {
            // SAFETY: Windows passes a live window.
            unsafe {
                let _ = ShowWindow(window, SW_HIDE);
            }
            return LRESULT(0);
        }
        WM_SIZE => FILLING.with_borrow(|web| {
            if let Some(web) = web {
                fill(window, web);
            }
        }),
        _ => {}
    }
    // SAFETY: passes on what Windows gave.
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn make_window() -> Result<HWND> {
    // SAFETY: plain window setup, with names that outlive the calls.
    unsafe {
        let module = GetModuleHandleW(None)?;
        let class = w!("ImbakassinnSignIn");
        // Fails when it has been done before, which is fine.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: module.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(module.into()), PCWSTR(1 as _)).unwrap_or(HICON::default()),
            hbrBackground: CreateSolidBrush(COLORREF(0x0014_1212)),
            lpszClassName: class,
            ..Default::default()
        });
        let scale = GetDpiForSystem() as i32;
        let (wide, high) = (500 * scale / 96, 760 * scale / 96);
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Innskráning hjá RÚV"),
            WS_OVERLAPPEDWINDOW,
            (GetSystemMetrics(SM_CXSCREEN) - wide).max(0) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - high).max(0) / 2,
            wide,
            high,
            None,
            None,
            Some(module.into()),
            None,
        )?;
        // Like RÚV's page. Older versions of Windows can't, and then it stays light.
        let dark = BOOL(1);
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of_val(&dark) as u32,
        );
        Ok(window)
    }
}

impl Web {
    /// Starts the web view, which takes a moment.
    fn start(self: &Rc<Self>, window: HWND, waker: &Waker) -> Result<()> {
        let folder = settings::folder().map(|f| f.join("WebView")).unwrap_or_default();
        let (web, waker) = (self.clone(), waker.clone());
        let give_up = move |web: &Web, waker: &Waker| {
            web.failed.set(true);
            web.loading.set(false);
            waker();
        };
        let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |result, environment: Option<ICoreWebView2Environment>| {
                let Some(environment) = environment.filter(|_| result.is_ok()) else {
                    give_up(&web, &waker);
                    return Ok(());
                };
                let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                    move |result, controller: Option<ICoreWebView2Controller>| {
                        let ready = controller
                            .filter(|_| result.is_ok())
                            .is_some_and(|c| web.ready(window, c, &waker).is_ok());
                        if !ready {
                            give_up(&web, &waker);
                        }
                        Ok(())
                    },
                ));
                // SAFETY: a live window on this thread.
                unsafe { environment.CreateCoreWebView2Controller(window, &handler) }
            },
        ));
        // SAFETY: the names outlive the call.
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(None, &HSTRING::from(folder.as_os_str()), None, &made)
        }
    }

    fn ready(self: &Rc<Self>, window: HWND, controller: ICoreWebView2Controller, waker: &Waker) -> Result<()> {
        // SAFETY: live objects on their own thread. The handlers hold the web view weakly.
        unsafe {
            let view = controller.CoreWebView2()?;
            controller.SetIsVisible(false)?;
            fill(window, &controller);
            let mut token = 0;
            let web = Rc::downgrade(self);
            view.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, _| {
                    if let Some(web) = web.upgrade() {
                        web.loading.set(true);
                        web.failed.set(false);
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            let (web, waker) = (Rc::downgrade(self), waker.clone());
            view.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, done| {
                    let mut fine = BOOL(0);
                    if let Some(done) = done {
                        done.IsSuccess(&mut fine)?;
                    }
                    if let Some(web) = web.upgrade() {
                        web.loading.set(false);
                        web.failed.set(!fine.as_bool());
                    }
                    waker();
                    Ok(())
                })),
                &mut token,
            )?;
            view.Navigate(&HSTRING::from(self.first.borrow().as_str()))?;
            FILLING.set(Some(controller.clone()));
            *self.controller.borrow_mut() = Some((controller, view));
        }
        Ok(())
    }

    fn open(&self, address: &str) {
        self.loading.set(true);
        self.failed.set(false);
        match &*self.controller.borrow() {
            // SAFETY: a live web view on its own thread, and the address outlives the call.
            Some((_, view)) => unsafe {
                let _ = view.Navigate(&HSTRING::from(address));
            },
            None => address.clone_into(&mut self.first.borrow_mut()),
        }
    }

    fn address(&self) -> String {
        let controller = self.controller.borrow();
        let Some((_, view)) = &*controller else { return String::new() };
        let mut address = PWSTR::null();
        // SAFETY: a live web view, which hands over the text it makes.
        unsafe {
            if view.Source(&mut address).is_err() {
                return String::new();
            }
        }
        take_pwstr(address)
    }
}

impl Account {
    /// `None` when there can't be a web view.
    pub fn new(waker: Waker) -> Option<Self> {
        let window = make_window().ok()?;
        let account = Self {
            window,
            web: Rc::default(),
            signing_in: false,
            ask: true,
            waiting: Vec::new(),
            answers: Rc::default(),
            waker,
        };
        account.web.open(HOME);
        account.web.start(window, &account.waker).ok()?;
        Some(account)
    }

    fn open(&mut self, address: &str) {
        self.ask = true;
        self.web.open(address);
    }

    /// Opens RÚV's sign-in page in its own window.
    pub fn sign_in(&mut self) {
        // SAFETY: a live window on its own thread.
        unsafe {
            let how = if IsIconic(self.window).as_bool() { SW_RESTORE } else { SW_SHOW };
            let _ = ShowWindow(self.window, how);
            let _ = SetForegroundWindow(self.window);
        }
        if !std::mem::replace(&mut self.signing_in, true) {
            self.open(SIGN_IN);
        }
    }

    pub fn sign_out(&mut self) {
        self.open(SIGN_OUT);
    }

    /// Asks RÚV for the viewer's own address for a video.
    pub fn address_for(&mut self, url: &str) {
        self.waiting.push(url.to_owned());
        // Offline earlier, or on some other page: start over from the page the request needs.
        if !self.signing_in && !self.web.loading.get() && !self.is_home() {
            self.open(HOME);
        }
    }

    /// Whether the web view rests on RÚV's own page, and not in the middle of a sign-in.
    fn is_home(&self) -> bool {
        !self.web.loading.get() && !self.web.failed.get() && self.web.address().starts_with(HOME)
    }

    pub fn is_signing_in(&self) -> bool {
        self.signing_in
    }

    /// Shows the sign-in pages only: RÚV's own page before and after them is bare JSON.
    fn cover(&self) {
        let here = self.web.address();
        let ruv = here.strip_prefix("https://").is_none_or(|a| a.split('/').next() == Some(HOST));
        let show = self.signing_in && !ruv;
        // Until the first page has come there is nothing to show, and what is there stays.
        if (!show || !self.web.loading.get()) && let Some((controller, _)) = &*self.web.controller.borrow() {
            let mut shown = BOOL(0);
            // SAFETY: a live web view on its own thread, and the place outlives the call.
            unsafe {
                if controller.IsVisible(&mut shown).is_ok() && shown.as_bool() != show {
                    let _ = controller.SetIsVisible(show);
                    if show {
                        let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                    }
                }
            }
        }
    }

    /// Moves things along and hands over what RÚV has answered.
    pub fn poll(&mut self) -> Vec<Answer> {
        self.cover();
        // SAFETY: a live window on its own thread.
        let open = unsafe { IsWindowVisible(self.window) }.as_bool();
        if self.is_home() {
            if std::mem::take(&mut self.signing_in) {
                // SAFETY: as above.
                unsafe {
                    let _ = ShowWindow(self.window, SW_HIDE);
                }
            }
            if std::mem::take(&mut self.ask) {
                self.run(IS_SIGNED_IN, None, |said| Answer::SignedIn(said.as_deref() == Some("yes")));
            }
            for url in std::mem::take(&mut self.waiting) {
                let asked = url.clone();
                self.run(GET_ADDRESS, Some(&url), move |said| match said {
                    Some(own) => {
                        let own = own.starts_with("https://").then_some(own);
                        Answer::Address { url: asked, own }
                    }
                    None => Answer::Unreachable { url: asked },
                });
            }
        } else if self.signing_in && !open {
            // Closed before signing in.
            self.signing_in = false;
            self.open(HOME);
        } else if self.web.failed.get() && !self.signing_in {
            let waiting = std::mem::take(&mut self.waiting);
            self.answers.borrow_mut().extend(waiting.into_iter().map(|url| Answer::Unreachable { url }));
        }
        self.answers.take()
    }

    fn run(&self, code: &str, url: Option<&str>, answer: impl FnOnce(Option<String>) -> Answer + 'static) {
        let call = serde_json::json!({
            "expression": format!("(async (url) => {{{code}}})({})", serde_json::json!(url)),
            "awaitPromise": true,
            "returnByValue": true,
        });
        let (answers, waker) = (self.answers.clone(), self.waker.clone());
        let answer = Cell::new(Some(answer));
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, said: String| {
            let said: serde_json::Value = serde_json::from_str(&said).unwrap_or_default();
            let said = said["result"]["value"].as_str().map(str::to_owned);
            if let Some(answer) = answer.take() {
                answers.borrow_mut().push(answer(said));
            }
            waker();
            Ok(())
        }));
        if let Some((_, view)) = &*self.web.controller.borrow() {
            // SAFETY: a live web view on its own thread, and the texts outlive the call.
            unsafe {
                let _ = view.CallDevToolsProtocolMethod(
                    w!("Runtime.evaluate"),
                    &HSTRING::from(call.to_string()),
                    &done,
                );
            }
        }
    }
}

impl Drop for Account {
    fn drop(&mut self) {
        FILLING.set(None);
        // SAFETY: live objects on their own thread, not used after this.
        unsafe {
            if let Some((controller, _)) = self.web.controller.take() {
                let _ = controller.Close();
            }
            let _ = DestroyWindow(self.window);
        }
    }
}
