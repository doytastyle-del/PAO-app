// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Săn hàng win's page in the launch screen's projects panel.
//!
//! Slint draws the window itself and has no web view, so the page is the
//! system's: a WKWebView laid over the window's own view at the panel's
//! place, which the panel reports as it moves and changes size
//! (`SanHangPage` in start.slint), and hidden whenever it is not to be
//! seen (`san-hang-visible` in app.slint) - the editor up, a sheet open,
//! the window too narrow for the panel. It is made the first time it is
//! shown and kept for the run, so going back to the projects and again
//! finds the page where it was left. It stays hidden until its page has
//! loaded, so the panel's own words show while the server starts, and a
//! notice saying it could not start is not covered.
//!
//! What the page asks of a browser, the window does:
//!
//! - Links to Facebook, TikTok, Douyin and 1688 open in a window of PAO's,
//!   signed in as that platform's scanner is (`san_hang_browser`), and the
//!   panel keeps its page.
//! - A download goes to Downloads, and the Downloads stack in the Dock
//!   says so as it does for a browser's.
//! - `alert` and `confirm` ask in the system's dialog.
//! - ⌘C, ⌘V, ⌘X, ⌘A, ⌘Z and ⇧⌘Z edit what is typed in the page: the window
//!   has no Edit menu to send them.
//! - A file dragged over the page is not taken, where a web view would
//!   load it in place of the page.
//!
//! A press on the window outside the page gives the keyboard back to the
//! window (`take_keys_back`): the window's view does not take it itself.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

use block2::{Block, RcBlock};
use objc2::encode::{Encode, Encoding};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, Bool, NSObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel};
use objc2_foundation::{NSString, NSURL};
use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Window as WinitWindow;

use crate::host::Shell;
use crate::i18n::t;
use crate::ui::{App, SanHangPage, Theme};

// WKWebView and its kin, which nothing else in the window links.
#[link(name = "WebKit", kind = "framework")]
unsafe extern "C" {}

/// The page's panel, as AppKit takes a frame: points, from the top left
/// (winit's view is flipped).
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Point {
    pub(crate) x: f64,
    pub(crate) y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Size {
    pub(crate) width: f64,
    pub(crate) height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Rect {
    pub(crate) origin: Point,
    pub(crate) size: Size,
}

// SAFETY: the layouts above are CGPoint, CGSize and CGRect's on a 64-bit
// Mac: two doubles, two doubles, and the two of them.
unsafe impl Encode for Point {
    const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}
unsafe impl Encode for Size {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}
unsafe impl Encode for Rect {
    const ENCODING: Encoding = Encoding::Struct("CGRect", &[Point::ENCODING, Size::ENCODING]);
}

/// The panel's rounded corners, as start.slint draws the panel.
const CORNER: f64 = 18.0;

// WKNavigationActionPolicy and WKNavigationResponsePolicy.
const CANCEL: isize = 0;
const ALLOW: isize = 1;
const DOWNLOAD: isize = 2;

/// NSAlertFirstButtonReturn.
const FIRST_BUTTON: isize = 1000;

/// Where the page's loading stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Load {
    /// Not asked for yet.
    Idle,
    /// The server is being found or started, or the page is loading.
    Starting,
    /// The page is up.
    Ready,
    /// The server or the page did not come; asked again when next shown.
    Failed,
}

struct Page {
    web: Retained<AnyObject>,
    /// The web view's delegates; it keeps them weakly.
    _delegate: Retained<Delegate>,
    /// The key monitor for the editing shortcuts; see `edit_keys`.
    _keys: Option<Retained<AnyObject>>,
    frame: Rect,
    hidden: bool,
    load: Load,
    /// The colours last handed to the page; see `theme_script`.
    theme: String,
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
    /// The file the last download is going to, for the Dock's notice.
    static DOWNLOADING: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this class
    // has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PAOSanHangDelegate"]
    struct Delegate;

    impl Delegate {
        // ── WKUIDelegate ──

        /// A link meant for a window of its own - the page opens the
        /// posts, videos and shops it lists that way: a window of PAO's.
        #[unsafe(method(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            _web: &AnyObject,
            _configuration: &AnyObject,
            action: &AnyObject,
            _features: &AnyObject,
        ) -> *mut AnyObject {
            if let Some(url) = url_of_action(action) {
                open_in_browser(&url);
            }
            std::ptr::null_mut()
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(
            &self,
            _web: &AnyObject,
            message: &NSString,
            _frame: &AnyObject,
            done: &Block<dyn Fn()>,
        ) {
            ask(message, false);
            done.call(());
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(
            &self,
            _web: &AnyObject,
            message: &NSString,
            _frame: &AnyObject,
            done: &Block<dyn Fn(Bool)>,
        ) {
            let yes = ask(message, true);
            done.call((Bool::new(yes),));
        }

        // ── WKNavigationDelegate ──

        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_action(&self, _web: &AnyObject, action: &AnyObject, decide: &Block<dyn Fn(isize)>) {
            let policy = policy_for(action);
            log::debug!(
                "san hang: {} -> {policy}",
                url_of_action(action).unwrap_or_default()
            );
            decide.call((policy,));
        }

        /// What the page cannot show - a video sent as an attachment -
        /// is a download.
        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(&self, _web: &AnyObject, response: &AnyObject, decide: &Block<dyn Fn(isize)>) {
            // SAFETY: WKNavigationResponse's own getter.
            let showable: bool = unsafe { msg_send![response, canShowMIMEType] };
            decide.call((if showable { ALLOW } else { DOWNLOAD },));
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_became_download(&self, _web: &AnyObject, _action: &AnyObject, download: &AnyObject) {
            self.take_download(download);
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_became_download(&self, _web: &AnyObject, _response: &AnyObject, download: &AnyObject) {
            self.take_download(download);
        }

        /// The page has begun to arrive: shown from here, as a browser
        /// shows it, rather than once its last picture has - pictures
        /// from the web that come slowly, or never, kept it hidden.
        #[unsafe(method(webView:didCommitNavigation:))]
        fn committed(&self, _web: &AnyObject, _navigation: *mut AnyObject) {
            log::debug!("san hang: its page is arriving");
            set_load(Load::Ready);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn loaded(&self, _web: &AnyObject, _navigation: *mut AnyObject) {
            log::info!("san hang: its page is up");
            set_load(Load::Ready);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed_to_load(&self, _web: &AnyObject, _navigation: *mut AnyObject, error: &AnyObject) {
            // A link that became a download, or one sent to the browser,
            // ends its navigation this way too; the page stays.
            if interrupted(error) {
                log::debug!("san hang: a navigation gave way: {}", describe(error));
                return;
            }
            log::warn!("san hang: its page did not load: {}", describe(error));
            // Once the page is up, a later navigation that fails leaves it
            // where it was, as a browser does.
            if !is_ready() {
                set_load(Load::Failed);
                notify(&t("start.sanHangFailed"), true);
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed_midway(&self, _web: &AnyObject, _navigation: *mut AnyObject, error: &AnyObject) {
            log::warn!("san hang: its page stopped loading: {}", describe(error));
        }

        /// The page's process ended - a crash, or the system taking its
        /// memory back: loaded again at once if it is on screen, or when
        /// next shown.
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn ended(&self, _web: &AnyObject) {
            log::warn!("san hang: its page's process ended");
            set_load(Load::Idle);
        }

        // ── WKDownloadDelegate ──

        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn destination(
            &self,
            _download: &AnyObject,
            _response: &AnyObject,
            name: &NSString,
            done: &Block<dyn Fn(*mut NSURL)>,
        ) {
            let path = free_path(&downloads(), &name.to_string());
            log::info!("san hang: downloading {}", path.display());
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
            DOWNLOADING.with(|slot| *slot.borrow_mut() = Some(path));
            done.call((Retained::as_ptr(&url).cast_mut(),));
        }

        #[unsafe(method(downloadDidFinish:))]
        fn download_finished(&self, _download: &AnyObject) {
            if let Some(path) = DOWNLOADING.with(|slot| slot.borrow_mut().take()) {
                log::info!("san hang: downloaded {}", path.display());
                bounce_downloads(&path);
            }
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_failed(&self, _download: &AnyObject, error: &AnyObject, _resume: *mut AnyObject) {
            DOWNLOADING.with(|slot| slot.borrow_mut().take());
            log::warn!("san hang: a download failed: {}", describe(error));
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(());
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }

    fn take_download(&self, download: &AnyObject) {
        // SAFETY: WKDownload's delegate, kept alive by PAGE for the run.
        let _: () = unsafe { msg_send![download, setDelegate: self] };
    }
}

/// Shows, moves or hides the page as the window says it should be. Made,
/// and its server started, the first time it is to be seen; after a
/// failure, tried again the next time it is - not at once, which would
/// try, and say it failed, over and over.
pub fn place(app: &App) {
    let visible = app.get_san_hang_visible();
    let panel = app.global::<SanHangPage>();
    let logical = [
        panel.get_x(),
        panel.get_y(),
        panel.get_width(),
        panel.get_height(),
    ];
    // Slint's logical pixels are AppKit's points unless the interface is
    // scaled (Settings' interface size): physical pixels per logical one
    // over physical pixels per point.
    let backing = app
        .window()
        .with_winit_window(|window| window.scale_factor())
        .unwrap_or(1.0);
    let per_point = f64::from(app.window().scale_factor()) / backing.max(0.1);
    let frame = Rect {
        origin: Point {
            x: f64::from(logical[0]) * per_point,
            y: f64::from(logical[1]) * per_point,
        },
        size: Size {
            width: f64::from(logical[2].max(0.0)) * per_point,
            height: f64::from(logical[3].max(0.0)) * per_point,
        },
    };
    let theme = theme_script(app);
    let made = PAGE.with(|cell| cell.borrow().is_some());
    if !made {
        if !visible {
            return;
        }
        let Some(page) = make(app, theme.clone()) else {
            return;
        };
        PAGE.with(|cell| *cell.borrow_mut() = Some(page));
    }
    let mut load_now = false;
    let mut gave_up_keys = false;
    PAGE.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return;
        };
        let Some(page) = slot.as_mut() else {
            return;
        };
        if !visible && page.load == Load::Failed {
            page.load = Load::Idle;
        }
        if visible && page.load == Load::Idle {
            page.load = Load::Starting;
            load_now = true;
        }
        panel.set_failed(page.load == Load::Failed);
        // The look changed in Settings - shown again as its sheet closes,
        // so the page takes it on before it is seen.
        if theme != page.theme {
            set_theme(&page.web, &theme);
            page.theme = theme;
        }
        if frame != page.frame {
            page.frame = frame;
            // SAFETY: NSView's own setter, on the main thread.
            let _: () = unsafe { msg_send![&page.web, setFrame: frame] };
        }
        let hidden = !(visible && page.load == Load::Ready);
        if hidden != page.hidden {
            log::debug!(
                "san hang: page {} at {:?}",
                if hidden { "hidden" } else { "shown" },
                page.frame
            );
            page.hidden = hidden;
            gave_up_keys = hidden;
            // SAFETY: as above.
            let _: () = unsafe { msg_send![&page.web, setHidden: hidden] };
        }
    });
    if gave_up_keys {
        let _ = app.window().with_winit_window(take_keys_back);
    }
    if load_now {
        start_loading();
    }
}

/// PAO's own colours, for the page to paint itself in: Săn hàng win's
/// stylesheet maps them onto its own (`html[data-pao]` in app.css). The
/// launch screen's ladder - the panel the page sits in, its cards and
/// fields - its ink and hairlines, and the accent chosen in Settings, so
/// the page reads as the panel it fills, in the dark look or the light.
fn theme_script(app: &App) -> String {
    let theme = app.global::<Theme>();
    let colours = [
        ("page", theme.get_launch_page()),
        ("panel", theme.get_launch_panel()),
        ("well", theme.get_launch_well()),
        ("raised", theme.get_launch_raised()),
        ("field", theme.get_launch_field()),
        ("field-active", theme.get_launch_field_active()),
        ("line", theme.get_line()),
        ("line-strong", theme.get_line_strong()),
        ("fg", theme.get_fg()),
        ("fg-muted", theme.get_fg_muted()),
        ("fg-dim", theme.get_fg_dim()),
        ("fg-hot", theme.get_fg_hot()),
        ("accent", theme.get_accent()),
        ("accent-soft", theme.get_accent_soft()),
        ("on-accent", theme.get_on_accent()),
        ("warn", theme.get_warn()),
        ("danger", theme.get_danger()),
        ("danger-soft", theme.get_danger_soft()),
    ];
    let look = if theme.get_dark() { "dark" } else { "light" };
    let mut script = format!("(function(h){{h.dataset.pao='{look}';var s=h.style;");
    for (name, colour) in colours {
        script.push_str(&format!("s.setProperty('--pao-{name}','{}');", css(colour)));
    }
    script.push_str("})(document.documentElement);");
    script
}

fn css(colour: slint::Color) -> String {
    format!(
        "rgba({}, {}, {}, {:.3})",
        colour.red(),
        colour.green(),
        colour.blue(),
        f32::from(colour.alpha()) / 255.0
    )
}

/// `source`, run in the page as its document starts, before anything of
/// it is drawn: on every load, its own reloads included.
fn user_script(source: &str) -> Retained<AnyObject> {
    let source = NSString::from_str(source);
    // WKUserScriptInjectionTimeAtDocumentStart.
    const AT_START: isize = 0;
    // SAFETY: WKUserScript's own initialiser, on the main thread.
    unsafe {
        let script: Allocated<AnyObject> = msg_send![class!(WKUserScript), alloc];
        msg_send![script, initWithSource: &*source, injectionTime: AT_START, forMainFrameOnly: true]
    }
}

/// New colours for the page: run now, and kept for its next loads.
fn set_theme(web: &AnyObject, script: &str) {
    // SAFETY: WKWebView's, its configuration's and its content controller's
    // own methods, on the main thread. The configuration it returns is a
    // copy, but its content controller is the web view's own.
    unsafe {
        let configuration: Retained<AnyObject> = msg_send![web, configuration];
        let scripts: Retained<AnyObject> = msg_send![&configuration, userContentController];
        let _: () = msg_send![&scripts, removeAllUserScripts];
        let _: () = msg_send![&scripts, addUserScript: &*user_script(script)];
        let source = NSString::from_str(script);
        let done: Option<&Block<dyn Fn(*mut AnyObject, *mut AnyObject)>> = None;
        let _: () = msg_send![web, evaluateJavaScript: &*source, completionHandler: done];
    }
}

/// The web view, made hidden over the window's view.
fn make(app: &App, theme: String) -> Option<Page> {
    let mtm = MainThreadMarker::new()?;
    let view = content_view_of(app)?;
    let delegate = Delegate::new(mtm);
    // SAFETY: WebKit's and AppKit's own constructors and setters, on the
    // main thread; the view is the window's, alive while the window is,
    // and the delegate is kept alive with the web view in PAGE.
    let web = unsafe {
        let configuration: Retained<AnyObject> = msg_send![class!(WKWebViewConfiguration), new];
        let name = NSString::from_str("PAO");
        let _: () = msg_send![&configuration, setApplicationNameForUserAgent: &*name];
        let scripts: Retained<AnyObject> = msg_send![&configuration, userContentController];
        let _: () = msg_send![&scripts, addUserScript: &*user_script(&theme)];
        let web: Allocated<AnyObject> = msg_send![class!(WKWebView), alloc];
        let web: Retained<AnyObject> =
            msg_send![web, initWithFrame: Rect::default(), configuration: &*configuration];
        let _: () = msg_send![&web, setUIDelegate: &*delegate];
        let _: () = msg_send![&web, setNavigationDelegate: &*delegate];
        let _: () = msg_send![&web, unregisterDraggedTypes];
        let _: () = msg_send![&web, setWantsLayer: true];
        let layer: Option<Retained<AnyObject>> = msg_send![&web, layer];
        if let Some(layer) = layer {
            let _: () = msg_send![&layer, setCornerRadius: CORNER];
            let _: () = msg_send![&layer, setMasksToBounds: true];
        }
        let _: () = msg_send![&web, setHidden: true];
        let _: () = msg_send![view, addSubview: &*web];
        web
    };
    log::info!("san hang: its page is set over the launch screen's projects panel");
    Some(Page {
        _keys: edit_keys(&web),
        web,
        _delegate: delegate,
        frame: Rect::default(),
        hidden: true,
        load: Load::Idle,
        theme,
    })
}

/// Finds or starts the server, then asks for the page.
fn start_loading() {
    crate::san_hang::ensure_server(|outcome| {
        let _ = slint::invoke_from_event_loop(move || match outcome {
            Ok(()) => load_page(),
            Err(reason) => {
                log::warn!("san hang: could not start it: {reason}");
                set_load(Load::Failed);
                notify(&t("start.sanHangFailed"), true);
            }
        });
    });
}

fn load_page() {
    PAGE.with(|cell| {
        let Ok(slot) = cell.try_borrow() else {
            log::warn!("san hang: its page was busy as it was to load");
            return;
        };
        let Some(page) = slot.as_ref() else {
            return;
        };
        let Some(url) = NSURL::URLWithString(&NSString::from_str(crate::san_hang::PAGE)) else {
            return;
        };
        log::debug!("san hang: loading {}", crate::san_hang::PAGE);
        // SAFETY: NSURLRequest's constructor and WKWebView's loader, on
        // the main thread.
        unsafe {
            let request: Retained<AnyObject> =
                msg_send![class!(NSURLRequest), requestWithURL: &*url];
            let _: Option<Retained<AnyObject>> = msg_send![&page.web, loadRequest: &*request];
        }
    });
}

/// Records where loading stands and places the page again: a page that
/// has loaded is shown, if it is to be seen.
fn set_load(load: Load) {
    let changed = PAGE.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return false;
        };
        match slot.as_mut() {
            Some(page) if page.load != load => {
                page.load = load;
                true
            }
            _ => false,
        }
    });
    if changed {
        Shell::with(|_, app| place(&app));
    }
}

/// The window's own view, which winit draws in and the page is laid over.
fn content_view_of(app: &App) -> Option<&'static AnyObject> {
    app.window()
        .with_winit_window(ns_view_of)
        .flatten()
        // SAFETY: the window's view lives as long as the window, which is
        // the run's: the page is laid over it once and never moved.
        .map(|view| unsafe { &*view })
}

fn ns_view_of(window: &WinitWindow) -> Option<*mut AnyObject> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr().cast()),
        _ => None,
    }
}

/// Gives the keyboard back to the window's view when the page has it. The
/// window calls this on every press it gets, which are the ones outside
/// the page: winit's view does not take the keyboard on a press itself,
/// so after a click in the page the window's own fields stayed deaf.
pub fn take_keys_back(window: &WinitWindow) {
    let made = PAGE.with(|cell| {
        cell.try_borrow()
            .map(|slot| slot.is_some())
            .unwrap_or(false)
    });
    if !made {
        return;
    }
    let Some(view) = ns_view_of(window) else {
        return;
    };
    // SAFETY: NSView's and NSWindow's own getters and setter, on the main
    // thread, with the window's view.
    unsafe {
        let view: &AnyObject = &*view;
        let host: Option<Retained<AnyObject>> = msg_send![view, window];
        let Some(host) = host else {
            return;
        };
        let first: *mut AnyObject = msg_send![&host, firstResponder];
        if !std::ptr::eq(first, view) {
            let _: Bool = msg_send![&host, makeFirstResponder: view];
        }
    }
}

/// The editing shortcuts, sent to the page while it has the keyboard. The
/// window has no Edit menu, which is where AppKit finds them otherwise.
fn edit_keys(web: &Retained<AnyObject>) -> Option<Retained<AnyObject>> {
    let page = web.clone();
    let handler = RcBlock::new(move |event: NonNull<AnyObject>| -> *mut AnyObject {
        // SAFETY: the event AppKit hands its monitors, on the main thread.
        let event_ref = unsafe { event.as_ref() };
        if in_page_window(event_ref, &page)
            && let Some(action) = edit_action(event_ref)
            && let Some(keys) = page_keys(&page)
        {
            // Straight to what has the keyboard, and up its responder
            // chain: sent to no one in particular, AppKit looks in the key
            // window, which the window need not be as the key arrives.
            // SAFETY: NSResponder's own dispatch, on the main thread.
            let sent: Bool = unsafe {
                let none: Option<&AnyObject> = None;
                msg_send![&keys, tryToPerform: action, with: none]
            };
            log::debug!("san hang: {action:?} sent to the page: {}", sent.as_bool());
            if sent.as_bool() {
                return std::ptr::null_mut();
            }
        }
        event.as_ptr()
    });
    // NSEventMaskKeyDown.
    const KEY_DOWN: u64 = 1 << 10;
    // SAFETY: NSEvent's own registration; the block is copied by it, and the
    // monitor it answers is kept with the page.
    unsafe {
        msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: KEY_DOWN, handler: &*handler]
    }
}

/// Whether a key press came to the page's own window: one typed in another
/// window of PAO's - a sign-in window's field - is that window's.
fn in_page_window(event: &AnyObject, web: &AnyObject) -> bool {
    // SAFETY: NSEvent's and NSView's own getters, on the main thread.
    unsafe {
        let window: *mut AnyObject = msg_send![event, window];
        let own: *mut AnyObject = msg_send![web, window];
        !window.is_null() && std::ptr::eq(window, own)
    }
}

/// The editing action a key press is a shortcut for, if any.
pub(crate) fn edit_action(event: &AnyObject) -> Option<Sel> {
    // NSEventModifierFlagShift, Control, Option, Command.
    const SHIFT: u64 = 1 << 17;
    const CONTROL: u64 = 1 << 18;
    const OPTION: u64 = 1 << 19;
    const COMMAND: u64 = 1 << 20;
    // SAFETY: NSEvent's own getters, on a key event.
    let (flags, key) = unsafe {
        let flags: u64 = msg_send![event, modifierFlags];
        let key: Option<Retained<NSString>> = msg_send![event, charactersIgnoringModifiers];
        (flags, key?.to_string().to_lowercase())
    };
    if flags & COMMAND == 0 || flags & (CONTROL | OPTION) != 0 {
        return None;
    }
    log::trace!("san hang: ⌘{key} pressed (flags {flags:#x})");
    let shift = flags & SHIFT != 0;
    Some(match (key.as_str(), shift) {
        ("c", false) => sel!(copy:),
        ("v", false) => sel!(paste:),
        ("x", false) => sel!(cut:),
        ("a", false) => sel!(selectAll:),
        ("z", false) => sel!(undo:),
        ("z", true) => sel!(redo:),
        _ => return None,
    })
}

/// What has the keyboard, when it is in the page: the window's first
/// responder, if that is the web view or a view inside it.
fn page_keys(web: &AnyObject) -> Option<Retained<AnyObject>> {
    // SAFETY: NSView's and NSWindow's own getters, on the main thread.
    unsafe {
        let hidden: bool = msg_send![web, isHidden];
        if hidden {
            return None;
        }
        let host: Option<Retained<AnyObject>> = msg_send![web, window];
        let first: Option<Retained<AnyObject>> = msg_send![&host?, firstResponder];
        let first = first?;
        let is_view: bool = msg_send![&first, isKindOfClass: class!(NSView)];
        if !is_view {
            return None;
        }
        let inside: bool = msg_send![&first, isDescendantOf: web];
        inside.then_some(first)
    }
}

/// What a navigation in the page may do: a download asked for downloads,
/// another site taking the page's place goes to a window of PAO's, and
/// the rest - the page's own links, frames, blobs - goes ahead.
fn policy_for(action: &AnyObject) -> isize {
    // SAFETY: WKNavigationAction's and WKFrameInfo's own getters.
    unsafe {
        let asks: bool = msg_send![action, respondsToSelector: sel!(shouldPerformDownload)];
        if asks {
            let download: bool = msg_send![action, shouldPerformDownload];
            if download {
                return DOWNLOAD;
            }
        }
        let frame: Option<Retained<AnyObject>> = msg_send![action, targetFrame];
        let main = match frame {
            Some(frame) => {
                let main: bool = msg_send![&frame, isMainFrame];
                main
            }
            None => false,
        };
        if main
            && let Some(url) = url_of_action(action)
            && is_elsewhere(&url)
        {
            open_in_browser(&url);
            return CANCEL;
        }
    }
    ALLOW
}

/// Whether a link leads off the page's own server, to the web.
fn is_elsewhere(url: &str) -> bool {
    let web = url.starts_with("http://") || url.starts_with("https://");
    let own = ["http://127.0.0.1:3200", "http://localhost:3200"]
        .iter()
        .any(|own| url.starts_with(own));
    web && !own
}

fn url_of_action(action: &AnyObject) -> Option<String> {
    // SAFETY: WKNavigationAction's, NSURLRequest's and NSURL's getters.
    unsafe {
        let request: Option<Retained<AnyObject>> = msg_send![action, request];
        let url: Option<Retained<NSURL>> = msg_send![&request?, URL];
        Some(url?.absoluteString()?.to_string())
    }
}

/// A link to the web: in a window of PAO's, signed in as that platform's
/// scanner is (`san_hang_browser`), Chrome being no longer needed.
fn open_in_browser(url: &str) {
    crate::san_hang_browser::open_link(url);
}

/// Asks in the system's dialog: an alert's one button, or a confirm's two.
pub(crate) fn ask(message: &NSString, confirm: bool) -> bool {
    // SAFETY: NSAlert's own constructor and methods, on the main thread.
    unsafe {
        let alert: Retained<AnyObject> = msg_send![class!(NSAlert), new];
        let _: () = msg_send![&alert, setMessageText: &*NSString::from_str(&t("start.sanHang"))];
        let _: () = msg_send![&alert, setInformativeText: message];
        let ok = NSString::from_str(&t("start.sanHangOk"));
        let _: Option<Retained<AnyObject>> = msg_send![&alert, addButtonWithTitle: &*ok];
        if confirm {
            let cancel = NSString::from_str(&t("common.cancel"));
            let _: Option<Retained<AnyObject>> = msg_send![&alert, addButtonWithTitle: &*cancel];
        }
        let answer: isize = msg_send![&alert, runModal];
        answer == FIRST_BUTTON
    }
}

fn downloads() -> PathBuf {
    std::env::var_os("HOME")
        .map(|home| Path::new(&home).join("Downloads"))
        .unwrap_or_else(std::env::temp_dir)
}

/// `name` in `folder`, or "name (2).ext" and on, whichever is free. The
/// name is the page's suggestion: only its last part is taken.
fn free_path(folder: &Path, name: &str) -> PathBuf {
    let name = Path::new(name)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "video.mp4".to_owned());
    let first = folder.join(&name);
    if !first.exists() {
        return first;
    }
    let path = Path::new(&name);
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|number| folder.join(format!("{stem} ({number}){extension}")))
        .find(|candidate| !candidate.exists())
        .unwrap_or(first)
}

/// The Downloads stack in the Dock bounces for a finished download, as it
/// does for a browser's.
fn bounce_downloads(path: &Path) {
    let name = NSString::from_str("com.apple.DownloadFileFinished");
    let file = NSString::from_str(&path.to_string_lossy());
    // SAFETY: the distributed notification centre's own method.
    unsafe {
        let center: Retained<AnyObject> =
            msg_send![class!(NSDistributedNotificationCenter), defaultCenter];
        let _: () = msg_send![&center, postNotificationName: &*name, object: &*file];
    }
}

fn is_ready() -> bool {
    PAGE.with(|cell| {
        cell.try_borrow()
            .is_ok_and(|slot| slot.as_ref().is_some_and(|page| page.load == Load::Ready))
    })
}

/// Whether a navigation was cut short by the page's own choice rather than
/// failed: cancelled (`NSURLErrorCancelled`), or turned into a download
/// (`WebKitErrorFrameLoadInterruptedByPolicyChange`).
pub(crate) fn interrupted(error: &AnyObject) -> bool {
    // SAFETY: NSError's own getters.
    let (domain, code) = unsafe {
        let domain: Option<Retained<NSString>> = msg_send![error, domain];
        let code: isize = msg_send![error, code];
        (
            domain.map(|domain| domain.to_string()).unwrap_or_default(),
            code,
        )
    };
    (domain == "NSURLErrorDomain" && code == -999) || (domain == "WebKitErrorDomain" && code == 102)
}

pub(crate) fn describe(error: &AnyObject) -> String {
    // SAFETY: NSError's own getter.
    let text: Option<Retained<NSString>> = unsafe { msg_send![error, localizedDescription] };
    text.map(|text| text.to_string()).unwrap_or_default()
}

/// A notice in the window's toast. Seen while the page is hidden: the
/// toast sits where the page would cover it.
fn notify(message: &str, failed: bool) {
    Shell::with(|shell, app| {
        if let Ok(mut studio) = shell.studio.try_borrow_mut() {
            studio.notify(message, failed);
            studio.publish_status(&app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_web_off_its_own_server_is_elsewhere() {
        assert!(is_elsewhere("https://www.facebook.com/ads/library/?id=1"));
        assert!(is_elsewhere("http://detail.1688.com/offer/1.html"));
        assert!(!is_elsewhere("http://127.0.0.1:3200/#video"));
        assert!(!is_elsewhere("http://localhost:3200/api/video/1"));
        assert!(!is_elsewhere("blob:http://127.0.0.1:3200/abc"));
        assert!(!is_elsewhere("about:blank"));
    }

    #[test]
    fn a_download_takes_a_free_name() {
        let folder = std::env::temp_dir().join(format!("pao-san-hang-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(free_path(&folder, "a.mp4"), folder.join("a.mp4"));
        std::fs::write(folder.join("a.mp4"), b"").unwrap();
        assert_eq!(free_path(&folder, "a.mp4"), folder.join("a (2).mp4"));
        assert_eq!(free_path(&folder, "../../b.mp4"), folder.join("b.mp4"));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
