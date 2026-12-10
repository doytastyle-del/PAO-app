// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! The browser Săn hàng win's scanners sign in and read with: PAO's own
//! WebKit, where they drove Chrome through Playwright before.
//!
//! Its scanners are Node programs of its own. They reach this through a
//! Unix socket in its data folder, `du-lieu/pao-trinh-duyet.sock`, one JSON
//! message a line, and its `src/trinh-duyet-pao.js` gives them the little
//! of Playwright's API they use. A message names an operation - open a
//! page, go to an address, run a script in it, press a key, move, press or
//! roll the mouse, take a picture, read or clear the cookies - and is
//! answered by its `id`; what a page's requests bring back, where the page
//! has gone and that its window was closed come unasked, as events. A
//! connection drives the pages it opened, and they close with it.
//!
//! Each platform signs in once, in a window of PAO's, and keeps its session
//! in a WebKit data store of its own, as each had a Chrome profile of its
//! own; a page opened without a profile keeps nothing past its connection.
//!
//! A scanner's page is a web view in a borderless window off every screen,
//! clear and deaf to the mouse should the system ever bring it on. The page
//! has to run as it would before someone's eyes - its timers at full
//! speed, its frames drawn, its videos playing, its document visible and
//! focused - or a feed watched for minutes is watched at a crawl, paused:
//! so the web view is told to judge its visibility from its window alone,
//! not from what covers the window, and the window says it has the
//! keyboard.
//!
//! What a page's requests bring back is read in the page: a script run as
//! its document starts, in the page's own world, wraps `fetch`,
//! `XMLHttpRequest` and JSONP callbacks - keeping their names, lengths and
//! source text, so the page finds what it would - and hands each answer
//! whose address the scanner asked about to a script in a world of PAO's,
//! which the page cannot see, by an event of a name it cannot guess; that
//! one posts it here. Keys and the mouse are the system's own events, sent
//! to the web view, so the page takes them for a person's.
//!
//! Links the Săn hàng page opens to Facebook, TikTok, Douyin and 1688 come
//! here too (`open_link`): a window of PAO's signed in as that platform's
//! scanner is.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::ptr::NonNull;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};

use block2::RcBlock;
use objc2::encode::{Encoding, RefEncode};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, NSObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel};
use objc2_foundation::{NSString, NSURL};
use serde_json::{Value, json};

use crate::san_hang_view::{Point, Rect, Size, ask, describe, edit_action, interrupted};

/// The socket, in Săn hàng win's folder.
const SOCKET: &str = "du-lieu/pao-trinh-duyet.sock";
/// The world PAO's scripts run in, which the page's cannot reach.
const WORLD: &str = "pao-san-hang";
/// A scanner's page, as Playwright's was.
const WIDTH: f64 = 1366.0;
const HEIGHT: f64 = 860.0;
/// A window of PAO's, as Chrome's sign-in window was.
const WINDOW_WIDTH: f64 = 1180.0;
const WINDOW_HEIGHT: f64 = 860.0;
/// Where a hidden page's window stands: off every screen.
const AWAY: f64 = -20000.0;
/// An answer longer than this is not passed on: the scanners read feeds,
/// not files.
const MOST: usize = 8 << 20;

// WKNavigationActionPolicy and WKNavigationResponsePolicy.
const CANCEL: isize = 0;
const ALLOW: isize = 1;
// WKUserScriptInjectionTime.
const AT_START: isize = 0;
const AT_END: isize = 1;
// NSEventType.
const LEFT_DOWN: usize = 1;
const LEFT_UP: usize = 2;
const MOVED: usize = 5;
const KEY_DOWN: usize = 10;
const KEY_UP: usize = 11;
// NSEventModifierFlags.
const SHIFT: usize = 1 << 17;
const CONTROL: usize = 1 << 18;
const OPTION: usize = 1 << 19;
const COMMAND: usize = 1 << 20;
const NUMERIC_PAD: usize = 1 << 21;
const FUNCTION: usize = 1 << 23;

/// The script that reads what the page's requests bring back, in the
/// page's own world; see the module's notes. `__NAME__` is the event PAO's
/// world listens for, `__WATCH__` the addresses asked about, `__MOST__`
/// the longest answer passed on.
const PAGE_SCRIPT: &str = r#"(() => {
  const NAME = __NAME__;
  const WATCH = new RegExp(__WATCH__);
  const MOST = __MOST__;
  // Taken before the page's own scripts run, so a page that replaces them
  // does not see what is handed on.
  const Custom = CustomEvent, dispatch = EventTarget.prototype.dispatchEvent, stringify = JSON.stringify;
  const hand = (o) => {
    try { dispatch.call(document, new Custom(NAME, { detail: stringify(o) })); } catch (e) {}
  };
  // A wrapper reads as what it wraps: its name, length and source text.
  // Methods, not functions, so that, like the browser's own, it has no
  // prototype and cannot be constructed.
  const own = new WeakMap();
  const source = Function.prototype.toString;
  const as = (made, was) => {
    own.set(made, was);
    try {
      Object.defineProperty(made, 'length', { value: was.length });
      Object.defineProperty(made, 'name', { value: was.name });
    } catch (e) {}
    return made;
  };
  Function.prototype.toString = as({ toString() { return source.call(own.get(this) || this); } }.toString, source);
  const sent = (b) => {
    try {
      if (b == null) return null;
      if (typeof b === 'string') return b;
      if (b instanceof URLSearchParams) return String(b);
      if (b instanceof FormData) return String(new URLSearchParams([...b].filter((p) => typeof p[1] === 'string')));
    } catch (e) {}
    return null;
  };
  const full = (u) => { try { return new URL(u, location.href).href; } catch (e) { return String(u); } };
  const fetch0 = window.fetch;
  if (fetch0) window.fetch = as({ fetch(input, init) {
    const promise = fetch0.apply(this, arguments);
    const asked = full(typeof input === 'string' || input instanceof URL ? input : input && input.url);
    if (WATCH.test(asked)) promise.then((res) => {
      const type = res.headers.get('content-type') || '';
      if (/event-stream|image\/|video\/|audio\/|font|octet-stream/.test(type)) return;
      res.clone().text().then((body) => {
        if (body.length <= MOST) hand({ kind: 'fetch', url: res.url || asked, status: res.status, post: sent(init && init.body), body });
      }, () => {});
    }, () => {});
    return promise;
  } }.fetch, fetch0);
  const X = XMLHttpRequest.prototype, open0 = X.open, send0 = X.send, targets = new WeakMap();
  X.open = as({ open(method, url) { targets.set(this, full(url)); return open0.apply(this, arguments); } }.open, open0);
  X.send = as({ send(body) {
    const url = targets.get(this);
    if (url && WATCH.test(url)) {
      const post = sent(body);
      this.addEventListener('load', () => {
        try {
          const type = this.responseType;
          const got = type === '' || type === 'text' ? this.responseText : type === 'json' ? stringify(this.response) : null;
          if (got != null && got.length <= MOST) hand({ kind: 'xhr', url: this.responseURL || url, status: this.status, post, body: got });
        } catch (e) {}
      });
    }
    return send0.apply(this, arguments);
  } }.send, send0);
  new MutationObserver((changes) => {
    for (const change of changes) for (const node of change.addedNodes) {
      if (node.tagName !== 'SCRIPT' || !node.src || !WATCH.test(node.src)) continue;
      let name = null;
      try { name = new URL(node.src).searchParams.get('callback'); } catch (e) {}
      const was = name && window[name];
      if (typeof was !== 'function' || own.has(was)) continue;
      window[name] = as(function () {
        try { hand({ kind: 'script', url: node.src, status: 200, post: null, body: stringify(arguments[0]) }); } catch (e) {}
        return was.apply(this, arguments);
      }, was);
    }
  }).observe(document, { childList: true, subtree: true });
})();"#;

/// The script in PAO's world: passes on what the page's script hands it,
/// and where the page has gone, its own pushes and pops included.
const WORLD_SCRIPT: &str = r#"(() => {
  const post = (o) => { try { window.webkit.messageHandlers.pao.postMessage(JSON.stringify(o)); } catch (e) {} };
  document.addEventListener(__NAME__, (event) => {
    event.stopImmediatePropagation();
    let o;
    try { o = JSON.parse(event.detail); } catch (e) { return; }
    post({
      kind: String(o.kind || ''),
      url: String(o.url || ''),
      status: Number(o.status) || 0,
      post: o.post == null ? null : String(o.post),
      body: String(o.body == null ? '' : o.body),
    });
  }, true);
  let at = '';
  const look = () => { if (location.href !== at) { at = location.href; post({ kind: 'url', url: at }); } };
  look();
  setInterval(look, 400);
})();"#;

/// The document itself, once it has arrived, for a scanner that reads the
/// data a page carries in its HTML (Facebook's Ad Library does).
const DOCUMENT_SCRIPT: &str = r#"(() => {
  if (!new RegExp(__WATCH__).test(location.href)) return;
  let status = 200;
  try { status = performance.getEntriesByType('navigation')[0].responseStatus || 200; } catch (e) {}
  try {
    window.webkit.messageHandlers.pao.postMessage(JSON.stringify({
      kind: 'document', url: location.href, status, post: null,
      body: '<!DOCTYPE html>' + document.documentElement.outerHTML,
    }));
  } catch (e) {}
})();"#;

struct Page {
    /// The connection that opened it; 0 for a link the Săn hàng page
    /// opened, which nobody drives.
    conn: u64,
    web: Retained<AnyObject>,
    window: Retained<AnyObject>,
    /// The web view's delegates and its message handler; the web view
    /// keeps the first two weakly.
    _delegate: Retained<PageDelegate>,
    /// A scanner's page off the screen, as against a window of PAO's.
    hidden: bool,
    /// The `goto` waiting for the page to begin arriving.
    going: Option<u64>,
    /// The event PAO's world listens for.
    secret: String,
}

/// What an operation needs of a page, out of the table, so AppKit is never
/// called with the table borrowed.
struct Parts {
    web: Retained<AnyObject>,
    window: Retained<AnyObject>,
    hidden: bool,
    secret: String,
}

thread_local! {
    static PAGES: RefCell<HashMap<u64, Page>> = RefCell::new(HashMap::new());
    /// The data stores, by profile; a connection's own unnamed one by
    /// "\0" and its number.
    static STORES: RefCell<HashMap<String, Retained<AnyObject>>> = RefCell::new(HashMap::new());
    /// The window a profile's links open in.
    static LINKS: RefCell<HashMap<&'static str, u64>> = RefCell::new(HashMap::new());
    static LAST_PAGE: Cell<u64> = const { Cell::new(0) };
    /// The key monitor for windows of PAO's; see `watch_keys`.
    static KEYS: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Where each connection's lines go out, by connection.
fn writers() -> &'static Mutex<HashMap<u64, Sender<String>>> {
    static WRITERS: OnceLock<Mutex<HashMap<u64, Sender<String>>>> = OnceLock::new();
    WRITERS.get_or_init(Default::default)
}

/// Opens the socket, when this machine has Săn hàng win, and serves it for
/// the run.
pub fn start() {
    let Some(folder) = crate::san_hang::folder() else {
        return;
    };
    let path = folder.join(SOCKET);
    let ran = std::thread::Builder::new()
        .name("san hang browser".into())
        .spawn(move || listen(&path));
    if let Err(error) = ran {
        log::warn!("san hang browser: could not start a thread for its socket: {error}");
    }
}

fn listen(path: &Path) {
    // A socket that answers is another PAO's, which keeps it.
    if UnixStream::connect(path).is_ok() {
        log::info!("san hang browser: another PAO serves {}", path.display());
        return;
    }
    let _ = std::fs::remove_file(path);
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let listener = match UnixListener::bind(path) {
        Ok(listener) => listener,
        Err(error) => {
            log::warn!(
                "san hang browser: could not open {}: {error}",
                path.display()
            );
            return;
        }
    };
    // The person's own programs only: the pages are signed in as them.
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    log::info!("san hang browser: serving {}", path.display());
    let mut last = 0;
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                last += 1;
                serve(last, stream);
            }
            Err(error) => log::warn!("san hang browser: a connection failed: {error}"),
        }
    }
}

/// A connection's two threads: one reads its messages and hands them to
/// the main thread, where WebKit lives; the other writes what is sent to
/// it, so a slow reader never holds the window up.
fn serve(conn: u64, stream: UnixStream) {
    let Ok(writing) = stream.try_clone() else {
        return;
    };
    let (out, lines) = mpsc::channel::<String>();
    if let Ok(mut writers) = writers().lock() {
        writers.insert(conn, out);
    }
    log::debug!("san hang browser: connection {conn} opened");
    let wrote = std::thread::Builder::new()
        .name("san hang browser out".into())
        .spawn(move || {
            let mut writing = BufWriter::new(writing);
            for line in lines {
                let written = writing
                    .write_all(line.as_bytes())
                    .and_then(|()| writing.write_all(b"\n"))
                    .and_then(|()| writing.flush());
                if written.is_err() {
                    break;
                }
            }
        });
    let read = std::thread::Builder::new()
        .name("san hang browser in".into())
        .spawn(move || {
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else {
                    break;
                };
                match serde_json::from_str::<Value>(&line) {
                    Ok(message) => {
                        let _ = slint::invoke_from_event_loop(move || handle(conn, message));
                    }
                    Err(error) => log::debug!("san hang browser: an unreadable message: {error}"),
                }
            }
            if let Ok(mut writers) = writers().lock() {
                writers.remove(&conn);
            }
            log::debug!("san hang browser: connection {conn} closed");
            let _ = slint::invoke_from_event_loop(move || close_connection(conn));
        });
    if wrote.is_err() || read.is_err() {
        log::warn!("san hang browser: could not start a connection's threads");
    }
}

fn send(conn: u64, line: String) {
    if let Ok(writers) = writers().lock()
        && let Some(out) = writers.get(&conn)
    {
        let _ = out.send(line);
    }
}

fn answer(conn: u64, id: u64, outcome: Result<Value, String>) {
    let line = match outcome {
        Ok(value) => json!({ "id": id, "ok": true, "value": value }),
        Err(error) => json!({ "id": id, "ok": false, "error": error }),
    };
    send(conn, line.to_string());
}

fn event(conn: u64, kind: &str, page: u64) {
    send(conn, json!({ "event": kind, "page": page }).to_string());
}

/// One message, on the main thread. The quick operations are answered at
/// once; the ones WebKit answers later, from where it answers.
fn handle(conn: u64, message: Value) {
    let id = message.get("id").and_then(Value::as_u64).unwrap_or(0);
    let op = message
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let page = message.get("page").and_then(Value::as_u64).unwrap_or(0);
    log::trace!("san hang browser: {op} for page {page} from connection {conn}");
    let now = match op {
        "hello" => Some(Ok(json!({ "userAgent": user_agent() }))),
        "open" => Some(open(conn, &message).map(Value::from)),
        "goto" => go(conn, id, page, &message).err().map(Err),
        "eval" => eval(conn, id, page, &message).err().map(Err),
        "watch" => Some(watch(conn, page, &message).map(|()| Value::Null)),
        "key" => Some(key(conn, page, &message).map(|()| Value::Null)),
        "mouse" => Some(mouse(conn, page, &message).map(|()| Value::Null)),
        "title" => Some(title(conn, page)),
        "shot" => shot(conn, id, page, &message).err().map(Err),
        "front" => Some(front(conn, page).map(|()| Value::Null)),
        "close" => {
            if owned(conn, page) {
                close_page(page, false);
            }
            Some(Ok(Value::Null))
        }
        "cookies" => cookies(conn, id, &message).err().map(Err),
        "forget" => forget(conn, id, &message).err().map(Err),
        _ => Some(Err(format!("no such operation: {op}"))),
    };
    if let Some(outcome) = now {
        answer(conn, id, outcome);
    }
}

fn owned(conn: u64, page: u64) -> bool {
    PAGES.with(|pages| {
        pages
            .try_borrow()
            .is_ok_and(|pages| pages.get(&page).is_some_and(|it| it.conn == conn))
    })
}

fn parts(conn: u64, page: u64) -> Result<Parts, String> {
    PAGES.with(|pages| {
        let pages = pages
            .try_borrow()
            .map_err(|_| "the pages are busy".to_owned())?;
        let it = pages
            .get(&page)
            .filter(|it| it.conn == conn)
            .ok_or_else(|| format!("no page {page}"))?;
        Ok(Parts {
            web: it.web.clone(),
            window: it.window.clone(),
            hidden: it.hidden,
            secret: it.secret.clone(),
        })
    })
}

/// How a page is shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    /// Off the screen, for a scanner.
    Hidden,
    /// A window of PAO's, brought forward: to sign in, or a link followed.
    Front,
    /// A window of PAO's left where it opens: a scanner the person chose
    /// to watch (Săn hàng's "run the browser hidden" off).
    Behind,
}

fn open(conn: u64, message: &Value) -> Result<u64, String> {
    let mtm = MainThreadMarker::new().ok_or("off the main thread")?;
    let text = |key: &str| message.get(key).and_then(Value::as_str);
    let number = |key: &str, default: f64| {
        message
            .get(key)
            .and_then(Value::as_f64)
            .unwrap_or(default)
            .clamp(320.0, 4000.0)
    };
    let visible = message
        .get("visible")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let forward = message
        .get("activate")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let shown = match (visible, forward) {
        (false, _) => Shown::Hidden,
        (true, true) => Shown::Front,
        (true, false) => Shown::Behind,
    };
    let (width, height) = if visible {
        (WINDOW_WIDTH, WINDOW_HEIGHT)
    } else {
        (WIDTH, HEIGHT)
    };
    Ok(make_page(
        mtm,
        conn,
        text("profile").filter(|profile| !profile.is_empty()),
        shown,
        text("title").unwrap_or("PAO"),
        Size {
            width: number("width", width),
            height: number("height", height),
        },
        text("watch").unwrap_or("."),
        message
            .get("document")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    ))
}

#[allow(clippy::too_many_arguments)]
fn make_page(
    mtm: MainThreadMarker,
    conn: u64,
    profile: Option<&str>,
    shown: Shown,
    title: &str,
    size: Size,
    watch: &str,
    document: bool,
) -> u64 {
    let id = LAST_PAGE.with(|last| {
        last.set(last.get() + 1);
        last.get()
    });
    let secret = secret(id);
    let delegate = PageDelegate::new(mtm, id);
    let store = store_for(conn, profile);
    let frame = Rect {
        origin: Point::default(),
        size,
    };
    // SAFETY: WebKit's and AppKit's own constructors and setters, on the
    // main thread. The delegate is kept with the page, which the web view
    // and its window are too; the private occlusion and mute setters are
    // asked for before they are sent.
    let (web, window) = unsafe {
        let configuration: Retained<AnyObject> = msg_send![class!(WKWebViewConfiguration), new];
        let _: () = msg_send![&configuration, setWebsiteDataStore: &*store];
        // Safari's own name, version and all: the pages are WebKit's, as
        // Safari's are, and say so.
        let name = NSString::from_str(&format!("Version/{} Safari/605.1.15", safari_version()));
        let _: () = msg_send![&configuration, setApplicationNameForUserAgent: &*name];
        // WKAudiovisualMediaTypeNone: its videos start by themselves, as a
        // feed's do in a browser a person has used.
        let _: () = msg_send![&configuration, setMediaTypesRequiringUserActionForPlayback: 0usize];
        let preferences: Retained<AnyObject> = msg_send![&configuration, preferences];
        let unthrottled: bool =
            msg_send![&preferences, respondsToSelector: sel!(setInactiveSchedulingPolicy:)];
        if unthrottled {
            // WKInactiveSchedulingPolicyNone.
            let _: () = msg_send![&preferences, setInactiveSchedulingPolicy: 2isize];
        }
        let controller: Retained<AnyObject> = msg_send![&configuration, userContentController];
        let handler = NSString::from_str("pao");
        let _: () = msg_send![
            &controller,
            addScriptMessageHandler: &*delegate,
            contentWorld: &*world(),
            name: &*handler
        ];
        add_scripts(&controller, &secret, watch, document);
        let web: Allocated<AnyObject> = msg_send![class!(WKWebView), alloc];
        let web: Retained<AnyObject> =
            msg_send![web, initWithFrame: frame, configuration: &*configuration];
        let _: () = msg_send![&web, setNavigationDelegate: &*delegate];
        let _: () = msg_send![&web, setUIDelegate: &*delegate];
        let occlusion: bool =
            msg_send![&web, respondsToSelector: sel!(_setWindowOcclusionDetectionEnabled:)];
        if occlusion {
            let _: () = msg_send![&web, _setWindowOcclusionDetectionEnabled: false];
        }
        // Its videos play without sound, as a tab Safari mutes: these
        // windows are the scanners' (hidden, or a login the person only
        // reads a code from), and a feed playing aloud behind the person's
        // own work is only noise.
        let mutes: bool = msg_send![&web, respondsToSelector: sel!(_setPageMuted:)];
        if mutes {
            // _WKMediaAudioMuted, of the NSUInteger _WKMediaMutedState.
            let _: () = msg_send![&web, _setPageMuted: 1usize];
        } else {
            log::warn!("san hang browser: this web view cannot be muted");
        }
        let window = match shown {
            Shown::Hidden => hidden_window(frame),
            Shown::Front | Shown::Behind => titled_window(frame, title, &delegate),
        };
        let _: () = msg_send![&window, setContentView: &*web];
        let _: Bool = msg_send![&window, makeFirstResponder: &*web];
        let none: Option<&AnyObject> = None;
        match shown {
            Shown::Hidden => {
                let _: () = msg_send![&window, orderBack: none];
            }
            Shown::Front => {
                let _: () = msg_send![&window, makeKeyAndOrderFront: none];
                activate();
            }
            Shown::Behind => {
                let _: () = msg_send![&window, orderFront: none];
            }
        }
        (web, window)
    };
    if shown != Shown::Hidden {
        watch_keys();
    }
    log::info!(
        "san hang browser: page {id} opened for connection {conn}, {}, {}",
        profile.unwrap_or("no profile"),
        if shown == Shown::Hidden {
            "off the screen"
        } else {
            "in a window"
        }
    );
    PAGES.with(|pages| {
        pages.borrow_mut().insert(
            id,
            Page {
                conn,
                web,
                window,
                _delegate: delegate,
                hidden: shown == Shown::Hidden,
                going: None,
                secret,
            },
        );
    });
    id
}

/// A borderless window off every screen, clear and deaf to the mouse
/// should the system bring it on, on every Space, in no window list, and
/// not hidden with PAO: its page stays visible to itself.
fn hidden_window(frame: Rect) -> Retained<AnyObject> {
    let at = Rect {
        origin: Point { x: AWAY, y: AWAY },
        size: frame.size,
    };
    // NSWindowCollectionBehaviorCanJoinAllSpaces, Transient, Stationary and
    // IgnoresCycle.
    const BEHAVIOUR: usize = (1 << 0) | (1 << 3) | (1 << 4) | (1 << 6);
    // SAFETY: NSWindow's own initialiser and setters, on the main thread,
    // on the keyed subclass of it registered below.
    unsafe {
        let window: Allocated<AnyObject> = msg_send![keyed_window_class(), alloc];
        // NSWindowStyleMaskBorderless, NSBackingStoreBuffered.
        let window: Retained<AnyObject> = msg_send![
            window,
            initWithContentRect: at,
            styleMask: 0usize,
            backing: 2usize,
            defer: false
        ];
        let _: () = msg_send![&window, setReleasedWhenClosed: false];
        let _: () = msg_send![&window, setAlphaValue: 0.0f64];
        let _: () = msg_send![&window, setOpaque: false];
        let _: () = msg_send![&window, setIgnoresMouseEvents: true];
        let _: () = msg_send![&window, setCanHide: false];
        let _: () = msg_send![&window, setExcludedFromWindowsMenu: true];
        let _: () = msg_send![&window, setCollectionBehavior: BEHAVIOUR];
        window
    }
}

/// NSWindow, saying it has the keyboard: so the page in it is focused, as
/// a page in front of someone is, without the window taking the keyboard
/// from anything.
fn keyed_window_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| {
        unsafe extern "C-unwind" fn is_key(_this: &AnyObject, _command: Sel) -> Bool {
            Bool::YES
        }
        let mut builder = ClassBuilder::new(c"PAOMaySanCuaSo", class!(NSWindow))
            .expect("the class is registered once, here");
        // SAFETY: isKeyWindow takes nothing and gives a BOOL, as `is_key`.
        unsafe {
            builder.add_method(
                sel!(isKeyWindow),
                is_key as unsafe extern "C-unwind" fn(_, _) -> _,
            );
        }
        builder.register()
    })
}

fn titled_window(frame: Rect, title: &str, delegate: &PageDelegate) -> Retained<AnyObject> {
    // NSWindowStyleMaskTitled, Closable, Miniaturizable and Resizable.
    const STYLE: usize = 1 | 2 | 4 | 8;
    // SAFETY: NSWindow's own initialiser and setters, on the main thread.
    // The window keeps its delegate weakly; the page keeps it.
    unsafe {
        let window: Allocated<AnyObject> = msg_send![class!(NSWindow), alloc];
        let window: Retained<AnyObject> = msg_send![
            window,
            initWithContentRect: frame,
            styleMask: STYLE,
            backing: 2usize,
            defer: false
        ];
        let _: () = msg_send![&window, setReleasedWhenClosed: false];
        let _: () = msg_send![&window, setTitle: &*NSString::from_str(title)];
        let _: () = msg_send![&window, setDelegate: delegate];
        let _: () = msg_send![&window, center];
        window
    }
}

fn activate() {
    // SAFETY: NSApplication's own methods, on the main thread.
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![&app, activateIgnoringOtherApps: true];
    }
}

/// A profile's data store: the same one each time it is asked for, kept
/// on disk under a name of its own; one with no profile keeps nothing on
/// disk and lives as long as the connection that asked for it.
fn store_for(conn: u64, profile: Option<&str>) -> Retained<AnyObject> {
    let key = profile.map_or_else(|| format!("\0{conn}"), str::to_owned);
    if let Some(store) = STORES.with(|stores| stores.borrow().get(&key).cloned()) {
        return store;
    }
    // SAFETY: WKWebsiteDataStore's own constructors, on the main thread;
    // the one by identifier is asked for before it is sent.
    let store: Retained<AnyObject> = unsafe {
        match profile {
            None => msg_send![class!(WKWebsiteDataStore), nonPersistentDataStore],
            Some(name) => {
                let named: bool = msg_send![
                    class!(WKWebsiteDataStore),
                    respondsToSelector: sel!(dataStoreForIdentifier:)
                ];
                let identifier = NSString::from_str(&identifier_for(name));
                let uuid: Allocated<AnyObject> = msg_send![class!(NSUUID), alloc];
                let uuid: Option<Retained<AnyObject>> =
                    msg_send![uuid, initWithUUIDString: &*identifier];
                match uuid {
                    Some(uuid) if named => {
                        msg_send![class!(WKWebsiteDataStore), dataStoreForIdentifier: &*uuid]
                    }
                    _ => msg_send![class!(WKWebsiteDataStore), defaultDataStore],
                }
            }
        }
    };
    STORES.with(|stores| stores.borrow_mut().insert(key, store.clone()));
    store
}

/// A profile's data store's name: the same UUID for the same profile on
/// every run, and a different one for each.
fn identifier_for(profile: &str) -> String {
    let half = |seed: u64| {
        let mut hash = seed;
        for byte in "pao-san-hang/".bytes().chain(profile.bytes()) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash
    };
    // A version 4 UUID's version and variant bits, so it reads as one.
    let high = (half(0xcbf2_9ce4_8422_2325) & !0xf000) | 0x4000;
    let low = (half(0x8422_2325_cbf2_9ce4) & !(0xc000 << 48)) | (0x8000 << 48);
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        high >> 32,
        (high >> 16) & 0xffff,
        high & 0xffff,
        low >> 48,
        low & 0xffff_ffff_ffff
    )
}

/// A name for a page's event that its own scripts cannot know.
fn secret(page: u64) -> String {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(page);
    if let Ok(now) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        hasher.write_u128(now.as_nanos());
    }
    format!("pao{:016x}", hasher.finish())
}

fn world() -> Retained<AnyObject> {
    let name = NSString::from_str(WORLD);
    // SAFETY: WKContentWorld's own constructor.
    unsafe { msg_send![class!(WKContentWorld), worldWithName: &*name] }
}

fn page_world() -> Retained<AnyObject> {
    // SAFETY: WKContentWorld's own getter.
    unsafe { msg_send![class!(WKContentWorld), pageWorld] }
}

/// The page's scripts, for its next loads: the reader in its own world,
/// PAO's listener in PAO's, and the document's reader when asked for.
fn add_scripts(controller: &AnyObject, secret: &str, watch: &str, document: bool) {
    let name = serde_json::to_string(secret).unwrap_or_default();
    let watch = serde_json::to_string(watch).unwrap_or_else(|_| "\".\"".to_owned());
    let page = PAGE_SCRIPT
        .replace("__NAME__", &name)
        .replace("__WATCH__", &watch)
        .replace("__MOST__", &MOST.to_string());
    add_script(controller, &page, AT_START, &page_world());
    add_script(
        controller,
        &WORLD_SCRIPT.replace("__NAME__", &name),
        AT_START,
        &world(),
    );
    if document {
        add_script(
            controller,
            &DOCUMENT_SCRIPT.replace("__WATCH__", &watch),
            AT_END,
            &world(),
        );
    }
}

fn add_script(controller: &AnyObject, source: &str, when: isize, world: &AnyObject) {
    let source = NSString::from_str(source);
    // SAFETY: WKUserScript's own initialiser and the content controller's
    // own method, on the main thread.
    unsafe {
        let script: Allocated<AnyObject> = msg_send![class!(WKUserScript), alloc];
        let script: Retained<AnyObject> = msg_send![
            script,
            initWithSource: &*source,
            injectionTime: when,
            forMainFrameOnly: true,
            inContentWorld: world
        ];
        let _: () = msg_send![controller, addUserScript: &*script];
    }
}

/// The addresses a scanner asks about from now on, and whether it wants
/// the document: for the page's next load.
fn watch(conn: u64, page: u64, message: &Value) -> Result<(), String> {
    let parts = parts(conn, page)?;
    let pattern = message.get("watch").and_then(Value::as_str).unwrap_or(".");
    let document = message
        .get("document")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    // SAFETY: WKWebView's, its configuration's and its content controller's
    // own methods, on the main thread; the configuration it returns is a
    // copy, but its content controller is the web view's own.
    unsafe {
        let configuration: Retained<AnyObject> = msg_send![&parts.web, configuration];
        let controller: Retained<AnyObject> = msg_send![&configuration, userContentController];
        let _: () = msg_send![&controller, removeAllUserScripts];
        add_scripts(&controller, &parts.secret, pattern, document);
    }
    Ok(())
}

/// Goes to an address; answered once the page has begun to arrive there,
/// or could not. A navigation the page itself cuts short for another - a
/// redirect of its own - is waited past.
fn go(conn: u64, id: u64, page: u64, message: &Value) -> Result<(), String> {
    let address = message
        .get("url")
        .and_then(Value::as_str)
        .ok_or("no address")?;
    let url = NSURL::URLWithString(&NSString::from_str(address))
        .ok_or_else(|| format!("not an address: {address}"))?;
    let parts = parts(conn, page)?;
    let before = PAGES.with(|pages| {
        pages
            .try_borrow_mut()
            .ok()
            .and_then(|mut pages| pages.get_mut(&page).and_then(|it| it.going.replace(id)))
    });
    if let Some(before) = before {
        answer(conn, before, Err("another address was asked for".into()));
    }
    // SAFETY: NSURLRequest's constructor and WKWebView's loader, on the
    // main thread.
    unsafe {
        let request: Retained<AnyObject> = msg_send![class!(NSURLRequest), requestWithURL: &*url];
        let _: Option<Retained<AnyObject>> = msg_send![&parts.web, loadRequest: &*request];
    }
    Ok(())
}

/// Runs a scanner's function in PAO's world of the page - its document,
/// not its scripts' variables - with its argument, and answers with what
/// it gave back, as JSON text; promises are waited for.
fn eval(conn: u64, id: u64, page: u64, message: &Value) -> Result<(), String> {
    let source = message
        .get("source")
        .and_then(Value::as_str)
        .ok_or("no function")?;
    let argument = message
        .get("arg")
        .cloned()
        .unwrap_or(Value::Null)
        .to_string();
    let parts = parts(conn, page)?;
    let body = NSString::from_str(&format!(
        "return JSON.stringify(await ({source})(JSON.parse(arg)));"
    ));
    let done = RcBlock::new(move |result: *mut AnyObject, error: *mut AnyObject| {
        // SAFETY: what WebKit hands the handler: an object or nil, an
        // NSError or nil.
        let outcome = unsafe {
            if let Some(error) = error.as_ref() {
                Err(script_error(error))
            } else {
                Ok(result
                    .as_ref()
                    .and_then(text_of)
                    .map_or(Value::Null, Value::String))
            }
        };
        answer(conn, id, outcome);
    });
    // SAFETY: NSDictionary's constructor and WKWebView's own method, on the
    // main thread; the block is copied by it.
    unsafe {
        let key = NSString::from_str("arg");
        let value = NSString::from_str(&argument);
        let arguments: Retained<AnyObject> =
            msg_send![class!(NSDictionary), dictionaryWithObject: &*value, forKey: &*key];
        let main: Option<&AnyObject> = None;
        let _: () = msg_send![
            &parts.web,
            callAsyncJavaScript: &*body,
            arguments: &*arguments,
            inFrame: main,
            inContentWorld: &*world(),
            completionHandler: &*done
        ];
    }
    Ok(())
}

/// An NSString's text; nothing for any other object.
fn text_of(object: &AnyObject) -> Option<String> {
    // SAFETY: NSObject's own check, then NSString's own getter on what
    // passed it.
    unsafe {
        let text: bool = msg_send![object, isKindOfClass: class!(NSString)];
        if !text {
            return None;
        }
        let object: &NSString = &*(std::ptr::from_ref(object).cast::<NSString>());
        Some(object.to_string())
    }
}

/// A script's exception, as its message says it, or the error's own words.
fn script_error(error: &AnyObject) -> String {
    // SAFETY: NSError's and NSDictionary's own getters.
    let message = unsafe {
        let info: Option<Retained<AnyObject>> = msg_send![error, userInfo];
        let key = NSString::from_str("WKJavaScriptExceptionMessage");
        let message: Option<Retained<AnyObject>> = match info {
            Some(info) => msg_send![&info, objectForKey: &*key],
            None => None,
        };
        message.as_deref().and_then(text_of)
    };
    message.unwrap_or_else(|| describe(error))
}

/// The key's characters, key code and the flags its press carries.
fn key_of(name: &str) -> Option<(&'static str, u16, usize)> {
    let arrows = NUMERIC_PAD | FUNCTION;
    Some(match name {
        "ArrowDown" => ("\u{f701}", 125, arrows),
        "ArrowUp" => ("\u{f700}", 126, arrows),
        "ArrowLeft" => ("\u{f702}", 123, arrows),
        "ArrowRight" => ("\u{f703}", 124, arrows),
        "PageDown" => ("\u{f72d}", 121, FUNCTION),
        "PageUp" => ("\u{f72c}", 116, FUNCTION),
        "Home" => ("\u{f729}", 115, FUNCTION),
        "End" => ("\u{f72b}", 119, FUNCTION),
        "Escape" => ("\u{1b}", 53, 0),
        "Enter" => ("\r", 36, 0),
        "Tab" => ("\t", 48, 0),
        " " | "Space" => (" ", 49, 0),
        _ => return None,
    })
}

fn uptime() -> f64 {
    // SAFETY: NSProcessInfo's own getters.
    unsafe {
        let info: Retained<AnyObject> = msg_send![class!(NSProcessInfo), processInfo];
        msg_send![&info, systemUptime]
    }
}

/// The page takes the keyboard in its window, if it has not.
fn focus(parts: &Parts) {
    // SAFETY: NSWindow's own getter and setter, on the main thread.
    unsafe {
        let first: *mut AnyObject = msg_send![&parts.window, firstResponder];
        if !std::ptr::eq(first, Retained::as_ptr(&parts.web)) {
            let _: Bool = msg_send![&parts.window, makeFirstResponder: &*parts.web];
        }
    }
}

/// A key goes down or comes up, as the system's own event.
fn key(conn: u64, page: u64, message: &Value) -> Result<(), String> {
    let name = message.get("key").and_then(Value::as_str).ok_or("no key")?;
    let down = message.get("phase").and_then(Value::as_str) != Some("up");
    let (characters, code, flags) = key_of(name).ok_or_else(|| format!("no such key: {name}"))?;
    let parts = parts(conn, page)?;
    focus(&parts);
    // SAFETY: NSEvent's own constructor and the web view's own responders,
    // on the main thread.
    unsafe {
        let number: isize = msg_send![&parts.window, windowNumber];
        let text = NSString::from_str(characters);
        let context: Option<&AnyObject> = None;
        let event: Option<Retained<AnyObject>> = msg_send![
            class!(NSEvent),
            keyEventWithType: if down { KEY_DOWN } else { KEY_UP },
            location: Point::default(),
            modifierFlags: flags,
            timestamp: uptime(),
            windowNumber: number,
            context: context,
            characters: &*text,
            charactersIgnoringModifiers: &*text,
            isARepeat: false,
            keyCode: code
        ];
        let event = event.ok_or("the key could not be made")?;
        if down {
            let _: () = msg_send![&parts.web, keyDown: &*event];
        } else {
            let _: () = msg_send![&parts.web, keyUp: &*event];
        }
    }
    Ok(())
}

/// The mouse moves, goes down, comes up or rolls, at a point of the page
/// from its top left, as the system's own event.
fn mouse(conn: u64, page: u64, message: &Value) -> Result<(), String> {
    let kind = message
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("move");
    let number = |key: &str| message.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let parts = parts(conn, page)?;
    // SAFETY: NSView's own getter.
    let bounds: Rect = unsafe { msg_send![&parts.web, bounds] };
    // The window's points run up from its bottom; the web view fills it.
    let at = Point {
        x: number("x"),
        y: bounds.size.height - number("y"),
    };
    if kind == "wheel" {
        return wheel(&parts.web, at, number("dx"), number("dy"));
    }
    let (kind, clicks, pressure) = match kind {
        "move" => (MOVED, 0isize, 0.0f32),
        "down" => (LEFT_DOWN, 1, 1.0),
        "up" => (LEFT_UP, 1, 0.0),
        _ => return Err(format!("no such mouse event: {kind}")),
    };
    if kind == LEFT_DOWN {
        focus(&parts);
    }
    // SAFETY: NSEvent's own constructor and the web view's own responders,
    // on the main thread.
    unsafe {
        let number: isize = msg_send![&parts.window, windowNumber];
        let context: Option<&AnyObject> = None;
        let event: Option<Retained<AnyObject>> = msg_send![
            class!(NSEvent),
            mouseEventWithType: kind,
            location: at,
            modifierFlags: 0usize,
            timestamp: uptime(),
            windowNumber: number,
            context: context,
            eventNumber: 0isize,
            clickCount: clicks,
            pressure: pressure
        ];
        let event = event.ok_or("the mouse event could not be made")?;
        match kind {
            // WKWebView has no `mouseMoved:`: its tracking area takes moves
            // and drops any the real pointer is not under. WebKit's own
            // simulated move is the one that reaches the page; a macOS
            // without it has the move left out.
            MOVED => {
                let simulate = sel!(_simulateMouseMove:);
                let can: bool = msg_send![&parts.web, respondsToSelector: simulate];
                if can {
                    let _: () = msg_send![&parts.web, _simulateMouseMove: &*event];
                } else {
                    log::debug!("san hang browser: this web view cannot be moved over");
                }
            }
            LEFT_DOWN => {
                let _: () = msg_send![&parts.web, mouseDown: &*event];
            }
            _ => {
                let _: () = msg_send![&parts.web, mouseUp: &*event];
            }
        }
    }
    Ok(())
}

/// Core Graphics' event, which a wheel's roll has to be made as.
#[repr(C)]
struct CgEvent {
    _opaque: [u8; 0],
}

// SAFETY: CGEventRef's encoding, a pointer to the opaque `__CGEvent`.
unsafe impl RefEncode for CgEvent {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CGEvent", &[]));
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateScrollWheelEvent2(
        source: *const c_void,
        units: u32,
        wheels: u32,
        wheel1: i32,
        wheel2: i32,
        wheel3: i32,
    ) -> *mut CgEvent;
    fn CGEventSetLocation(event: *mut CgEvent, location: Point);
    fn CFRelease(object: *const c_void);
}

/// A roll of the wheel, in pixels, down and right for positive amounts. An
/// event made this way has no window, and the web view reads its screen
/// point as its window point: so its point is the window's, as the screen
/// would give it, from the main screen's top.
fn wheel(web: &AnyObject, at: Point, dx: f64, dy: f64) -> Result<(), String> {
    let amount = |delta: f64| -(delta.round().clamp(-1e6, 1e6) as i32);
    let height = main_screen_height();
    // SAFETY: Core Graphics' own functions, on an event made and released
    // here; NSEvent's own constructor and the web view's own responder, on
    // the main thread.
    unsafe {
        // kCGScrollEventUnitPixel.
        let made =
            CGEventCreateScrollWheelEvent2(std::ptr::null(), 0, 2, amount(dy), amount(dx), 0);
        if made.is_null() {
            return Err("the roll could not be made".into());
        }
        CGEventSetLocation(
            made,
            Point {
                x: at.x,
                y: height - at.y,
            },
        );
        let event: Option<Retained<AnyObject>> = msg_send![class!(NSEvent), eventWithCGEvent: made];
        CFRelease(made.cast());
        let event = event.ok_or("the roll could not be made")?;
        let _: () = msg_send![web, scrollWheel: &*event];
    }
    Ok(())
}

fn main_screen_height() -> f64 {
    // SAFETY: NSScreen's and NSArray's own getters, on the main thread.
    unsafe {
        let screens: Retained<AnyObject> = msg_send![class!(NSScreen), screens];
        let first: Option<Retained<AnyObject>> = msg_send![&screens, firstObject];
        first.map_or(0.0, |screen| {
            let frame: Rect = msg_send![&screen, frame];
            frame.size.height
        })
    }
}

fn title(conn: u64, page: u64) -> Result<Value, String> {
    let parts = parts(conn, page)?;
    // SAFETY: WKWebView's own getter.
    let title: Option<Retained<NSString>> = unsafe { msg_send![&parts.web, title] };
    Ok(Value::String(
        title.map(|title| title.to_string()).unwrap_or_default(),
    ))
}

/// The page as it is drawn, as a PNG file.
fn shot(conn: u64, id: u64, page: u64, message: &Value) -> Result<(), String> {
    let path = message
        .get("path")
        .and_then(Value::as_str)
        .ok_or("no file")?
        .to_owned();
    let parts = parts(conn, page)?;
    let done = RcBlock::new(move |image: *mut AnyObject, error: *mut AnyObject| {
        // SAFETY: what WebKit hands the handler: an NSImage or nil, an
        // NSError or nil.
        let outcome = unsafe { write_png(image.as_ref(), error.as_ref(), &path) };
        answer(conn, id, outcome.map(|()| Value::Null));
    });
    // SAFETY: WKWebView's own method, on the main thread; the block is
    // copied by it.
    unsafe {
        let whole: Option<&AnyObject> = None;
        let _: () = msg_send![
            &parts.web,
            takeSnapshotWithConfiguration: whole,
            completionHandler: &*done
        ];
    }
    Ok(())
}

/// # Safety
/// `image` is an NSImage, `error` an NSError.
unsafe fn write_png(
    image: Option<&AnyObject>,
    error: Option<&AnyObject>,
    path: &str,
) -> Result<(), String> {
    let Some(image) = image else {
        return Err(error.map_or_else(|| "no picture".to_owned(), describe));
    };
    // SAFETY: NSImage's, NSBitmapImageRep's and NSData's own methods.
    unsafe {
        let tiff: Option<Retained<AnyObject>> = msg_send![image, TIFFRepresentation];
        let tiff = tiff.ok_or("no picture")?;
        let bitmap: Option<Retained<AnyObject>> =
            msg_send![class!(NSBitmapImageRep), imageRepWithData: &*tiff];
        let bitmap = bitmap.ok_or("no picture")?;
        let properties: Retained<AnyObject> = msg_send![class!(NSDictionary), dictionary];
        // NSBitmapImageFileTypePNG.
        let png: Option<Retained<AnyObject>> =
            msg_send![&bitmap, representationUsingType: 4usize, properties: &*properties];
        let png = png.ok_or("no picture")?;
        let written: bool =
            msg_send![&png, writeToFile: &*NSString::from_str(path), atomically: true];
        if written {
            Ok(())
        } else {
            Err(format!("could not write {path}"))
        }
    }
}

/// Brings a window of PAO's forward; a page off the screen stays there.
fn front(conn: u64, page: u64) -> Result<(), String> {
    let parts = parts(conn, page)?;
    if parts.hidden {
        return Ok(());
    }
    // SAFETY: NSWindow's own method, on the main thread.
    unsafe {
        let none: Option<&AnyObject> = None;
        let _: () = msg_send![&parts.window, makeKeyAndOrderFront: none];
    }
    activate();
    Ok(())
}

/// A profile's cookies, every site's.
fn cookies(conn: u64, id: u64, message: &Value) -> Result<(), String> {
    let profile = message
        .get("profile")
        .and_then(Value::as_str)
        .filter(|profile| !profile.is_empty());
    let store = store_for(conn, profile);
    let done = RcBlock::new(move |list: *mut AnyObject| {
        // SAFETY: what WebKit hands the handler: an NSArray of NSHTTPCookie.
        let list = unsafe {
            list.as_ref()
                .map(|list| cookie_list(list))
                .unwrap_or_default()
        };
        answer(conn, id, Ok(Value::Array(list)));
    });
    // SAFETY: the data store's and its cookie store's own methods, on the
    // main thread; the block is copied.
    unsafe {
        let jar: Retained<AnyObject> = msg_send![&store, httpCookieStore];
        let _: () = msg_send![&jar, getAllCookies: &*done];
    }
    Ok(())
}

/// # Safety
/// `list` is an NSArray of NSHTTPCookie.
unsafe fn cookie_list(list: &AnyObject) -> Vec<Value> {
    // SAFETY: NSArray's and NSHTTPCookie's own getters.
    unsafe {
        let count: usize = msg_send![list, count];
        (0..count)
            .map(|index| {
                let cookie: Retained<AnyObject> = msg_send![list, objectAtIndex: index];
                let text = |name: Option<Retained<NSString>>| {
                    name.map(|name| name.to_string()).unwrap_or_default()
                };
                let expires: Option<Retained<AnyObject>> = msg_send![&cookie, expiresDate];
                let expires: f64 = match expires {
                    Some(date) => msg_send![&date, timeIntervalSince1970],
                    None => -1.0,
                };
                let http_only: bool = msg_send![&cookie, isHTTPOnly];
                let secure: bool = msg_send![&cookie, isSecure];
                json!({
                    "name": text(msg_send![&cookie, name]),
                    "value": text(msg_send![&cookie, value]),
                    "domain": text(msg_send![&cookie, domain]),
                    "path": text(msg_send![&cookie, path]),
                    "expires": expires,
                    "httpOnly": http_only,
                    "secure": secure,
                })
            })
            .collect()
    }
}

/// Signs a profile out: everything its sites keep, gone.
fn forget(conn: u64, id: u64, message: &Value) -> Result<(), String> {
    let profile = message
        .get("profile")
        .and_then(Value::as_str)
        .filter(|profile| !profile.is_empty())
        .ok_or("no profile")?;
    let store = store_for(conn, Some(profile));
    let done = RcBlock::new(move || answer(conn, id, Ok(Value::Null)));
    // SAFETY: WKWebsiteDataStore's and NSDate's own methods, on the main
    // thread; the block is copied.
    unsafe {
        let kinds: Retained<AnyObject> = msg_send![class!(WKWebsiteDataStore), allWebsiteDataTypes];
        let since: Retained<AnyObject> = msg_send![class!(NSDate), distantPast];
        let _: () = msg_send![
            &store,
            removeDataOfTypes: &*kinds,
            modifiedSince: &*since,
            completionHandler: &*done
        ];
    }
    log::info!("san hang browser: {profile} signed out");
    Ok(())
}

/// Takes a page out of the table and closes it; `closing` when its window
/// is already closing, by the person's hand.
fn close_page(page: u64, closing: bool) {
    let Some(it) = PAGES.with(|pages| pages.try_borrow_mut().ok()?.remove(&page)) else {
        return;
    };
    LINKS.with(|links| links.borrow_mut().retain(|_, link| *link != page));
    if let Some(going) = it.going {
        answer(it.conn, going, Err("the page was closed".into()));
    }
    // SAFETY: WebKit's and AppKit's own methods, on the main thread, on the
    // page's own web view, content controller and window, which it holds
    // until the end of this.
    unsafe {
        let none: Option<&AnyObject> = None;
        let _: () = msg_send![&it.web, stopLoading];
        let _: () = msg_send![&it.web, setNavigationDelegate: none];
        let _: () = msg_send![&it.web, setUIDelegate: none];
        let configuration: Retained<AnyObject> = msg_send![&it.web, configuration];
        let controller: Retained<AnyObject> = msg_send![&configuration, userContentController];
        let _: () = msg_send![&controller, removeAllScriptMessageHandlers];
        let _: () = msg_send![&it.window, setDelegate: none];
        if !closing {
            let _: () = msg_send![&it.window, orderOut: none];
            let _: () = msg_send![&it.window, close];
        }
    }
    log::info!("san hang browser: page {page} closed");
}

/// A connection gone: its pages close, and its unnamed store goes.
fn close_connection(conn: u64) {
    let pages: Vec<u64> = PAGES.with(|pages| {
        pages
            .borrow()
            .iter()
            .filter(|(_, it)| it.conn == conn)
            .map(|(page, _)| *page)
            .collect()
    });
    for page in pages {
        close_page(page, false);
    }
    STORES.with(|stores| stores.borrow_mut().remove(&format!("\0{conn}")));
}

fn conn_of(page: u64) -> Option<u64> {
    PAGES.with(|pages| pages.try_borrow().ok()?.get(&page).map(|it| it.conn))
}

fn is_hidden(page: u64) -> bool {
    PAGES.with(|pages| {
        pages
            .try_borrow()
            .is_ok_and(|pages| pages.get(&page).is_some_and(|it| it.hidden))
    })
}

/// The `goto` waiting on a page, taken.
fn take_going(page: u64) -> Option<(u64, u64)> {
    PAGES.with(|pages| {
        let mut pages = pages.try_borrow_mut().ok()?;
        let it = pages.get_mut(&page)?;
        Some((it.conn, it.going.take()?))
    })
}

fn address_of(web: &AnyObject) -> String {
    // SAFETY: WKWebView's and NSURL's own getters.
    unsafe {
        let url: Option<Retained<NSURL>> = msg_send![web, URL];
        url.and_then(|url| url.absoluteString())
            .map(|text| text.to_string())
            .unwrap_or_default()
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this class has
    // no Drop. Its one ivar is the page's number.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PAOMaySanTrang"]
    #[ivars = u64]
    struct PageDelegate;

    impl PageDelegate {
        // ── WKScriptMessageHandler ──

        /// What PAO's world of the page posts: an answer its requests
        /// brought back, or where it has gone. JSON text of PAO's own
        /// making, passed on as it is.
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn message(&self, _controller: &AnyObject, message: &AnyObject) {
            let page = *self.ivars();
            let Some(conn) = conn_of(page).filter(|conn| *conn != 0) else {
                return;
            };
            // SAFETY: WKScriptMessage's own getter.
            let body: Option<Retained<AnyObject>> = unsafe { msg_send![message, body] };
            let Some(text) = body.as_deref().and_then(text_of) else {
                return;
            };
            if !text.starts_with('{') || text.contains('\n') {
                return;
            }
            send(conn, format!(r#"{{"event":"page","page":{page},"data":{text}}}"#));
        }

        // ── WKNavigationDelegate ──

        /// Only the web's own addresses: an app's link (`snssdk1128://`)
        /// goes nowhere.
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_action(&self, _web: &AnyObject, action: &AnyObject, decide: &block2::Block<dyn Fn(isize)>) {
            // SAFETY: WKNavigationAction's, NSURLRequest's and NSURL's
            // getters.
            let scheme = unsafe {
                let request: Option<Retained<AnyObject>> = msg_send![action, request];
                let url: Option<Retained<NSURL>> = match request {
                    Some(request) => msg_send![&request, URL],
                    None => None,
                };
                url.and_then(|url| url.scheme()).map(|scheme| scheme.to_string().to_lowercase())
            };
            let web = matches!(
                scheme.as_deref(),
                Some("http" | "https" | "about" | "blob" | "data")
            );
            decide.call((if web { ALLOW } else { CANCEL },));
        }

        /// What the page cannot show is not taken: the scanners read
        /// pages, not files.
        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(&self, _web: &AnyObject, response: &AnyObject, decide: &block2::Block<dyn Fn(isize)>) {
            // SAFETY: WKNavigationResponse's own getter.
            let showable: bool = unsafe { msg_send![response, canShowMIMEType] };
            decide.call((if showable { ALLOW } else { CANCEL },));
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn committed(&self, web: &AnyObject, _navigation: *mut AnyObject) {
            if let Some((conn, going)) = take_going(*self.ivars()) {
                answer(conn, going, Ok(json!({ "url": address_of(web) })));
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed_to_load(&self, _web: &AnyObject, _navigation: *mut AnyObject, error: &AnyObject) {
            if interrupted(error) {
                return;
            }
            if let Some((conn, going)) = take_going(*self.ivars()) {
                answer(conn, going, Err(describe(error)));
            }
        }

        /// The page's process ended - a crash, or the system taking its
        /// memory back: the scanner is told, and decides.
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn ended(&self, _web: &AnyObject) {
            let page = *self.ivars();
            log::warn!("san hang browser: page {page}'s process ended");
            if let Some((conn, going)) = take_going(page) {
                answer(conn, going, Err("the page's process ended".into()));
            }
            if let Some(conn) = conn_of(page) {
                event(conn, "crashed", page);
            }
        }

        // ── WKUIDelegate ──

        /// A link meant for a window of its own: in a window of PAO's, it
        /// takes the page's place; a scanner's page stays where it is.
        #[unsafe(method(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            web: &AnyObject,
            _configuration: &AnyObject,
            action: &AnyObject,
            _features: &AnyObject,
        ) -> *mut AnyObject {
            if !is_hidden(*self.ivars()) {
                // SAFETY: WKNavigationAction's getter and WKWebView's
                // loader, on the main thread.
                unsafe {
                    let request: Option<Retained<AnyObject>> = msg_send![action, request];
                    if let Some(request) = request {
                        let _: Option<Retained<AnyObject>> = msg_send![web, loadRequest: &*request];
                    }
                }
            }
            std::ptr::null_mut()
        }

        /// Asked in the system's dialog in a window of PAO's; a scanner's
        /// page, which nobody sees, is answered at once.
        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(&self, _web: &AnyObject, message: &NSString, _frame: &AnyObject, done: &block2::Block<dyn Fn()>) {
            if !is_hidden(*self.ivars()) {
                ask(message, false);
            }
            done.call(());
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(&self, _web: &AnyObject, message: &NSString, _frame: &AnyObject, done: &block2::Block<dyn Fn(Bool)>) {
            let yes = !is_hidden(*self.ivars()) && ask(message, true);
            done.call((Bool::new(yes),));
        }

        // ── NSWindowDelegate ──

        /// The person closed a window of PAO's: its page goes, and the
        /// scanner hears so.
        #[unsafe(method(windowWillClose:))]
        fn window_closing(&self, _notification: &AnyObject) {
            let page = *self.ivars();
            if let Some(conn) = conn_of(page) {
                event(conn, "closed", page);
            }
            close_page(page, true);
        }
    }
);

impl PageDelegate {
    fn new(mtm: MainThreadMarker, page: u64) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(page);
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }
}

/// The shortcuts a browser's window answers, for windows of PAO's: ⌘W
/// closes it, ⌘R loads it again, ⌘[ and ⌘] go back and forward, and the
/// editing ones edit what is typed - PAO has no menu that sends them.
fn watch_keys() {
    KEYS.with(|keys| {
        if keys.borrow().is_some() {
            return;
        }
        let handler = RcBlock::new(|event: NonNull<AnyObject>| -> *mut AnyObject {
            // SAFETY: the event AppKit hands its monitors, on the main
            // thread.
            if browser_key(unsafe { event.as_ref() }) {
                std::ptr::null_mut()
            } else {
                event.as_ptr()
            }
        });
        // NSEventMaskKeyDown.
        const KEY_DOWN_MASK: u64 = 1 << 10;
        // SAFETY: NSEvent's own registration; the block is copied by it, and
        // the monitor it answers is kept for the run.
        let monitor: Option<Retained<AnyObject>> = unsafe {
            msg_send![class!(NSEvent), addLocalMonitorForEventsMatchingMask: KEY_DOWN_MASK, handler: &*handler]
        };
        *keys.borrow_mut() = monitor;
    });
}

/// Whether a key press was a shortcut for a window of PAO's, and done.
fn browser_key(event: &AnyObject) -> bool {
    // SAFETY: NSEvent's own getters.
    let (window, flags, key) = unsafe {
        let window: Option<Retained<AnyObject>> = msg_send![event, window];
        let flags: usize = msg_send![event, modifierFlags];
        let key: Option<Retained<NSString>> = msg_send![event, charactersIgnoringModifiers];
        (window, flags, key.map(|key| key.to_string().to_lowercase()))
    };
    let Some(window) = window else {
        return false;
    };
    if flags & COMMAND == 0 || flags & (CONTROL | OPTION) != 0 {
        return false;
    }
    let web = PAGES.with(|pages| {
        let pages = pages.try_borrow().ok()?;
        pages
            .values()
            .find(|it| !it.hidden && std::ptr::eq(&*it.window, &*window))
            .map(|it| it.web.clone())
    });
    let Some(web) = web else {
        return false;
    };
    let none: Option<&AnyObject> = None;
    // SAFETY: NSWindow's, WKWebView's and NSResponder's own methods, on the
    // main thread, on a window of this module's and its web view.
    unsafe {
        match (key.as_deref(), flags & SHIFT != 0) {
            (Some("w"), false) => {
                let _: () = msg_send![&window, performClose: none];
                true
            }
            (Some("r"), false) => {
                let _: Option<Retained<AnyObject>> = msg_send![&web, reload];
                true
            }
            (Some("["), false) => {
                let _: Option<Retained<AnyObject>> = msg_send![&web, goBack];
                true
            }
            (Some("]"), false) => {
                let _: Option<Retained<AnyObject>> = msg_send![&web, goForward];
                true
            }
            _ => {
                let Some(action) = edit_action(event) else {
                    return false;
                };
                let first: Option<Retained<AnyObject>> = msg_send![&window, firstResponder];
                let Some(first) = first else {
                    return false;
                };
                let sent: Bool = msg_send![&first, tryToPerform: action, with: none];
                sent.as_bool()
            }
        }
    }
}

/// The profile a link opens in: signed in as that platform's scanner is,
/// or a store of its own for the rest of the web.
fn profile_for(url: &str) -> &'static str {
    let host = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host).to_lowercase();
    let on = |site: &str| host == site || host.ends_with(&format!(".{site}"));
    if on("douyin.com") || on("iesdouyin.com") {
        "douyin"
    } else if on("tiktok.com") {
        "tiktok"
    } else if on("1688.com") || on("taobao.com") || on("alibaba.com") {
        "1688"
    } else if on("facebook.com") || on("fb.com") || on("fb.watch") {
        "facebook"
    } else {
        "web"
    }
}

fn platform_name(profile: &str) -> &'static str {
    match profile {
        "douyin" => "Douyin",
        "tiktok" => "TikTok",
        "1688" => "1688",
        "facebook" => "Facebook",
        _ => "Web",
    }
}

/// Opens a link of the Săn hàng page's in a window of PAO's, signed in as
/// its platform's scanner is: one window a platform, brought forward.
pub fn open_link(url: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let profile = profile_for(url);
    let open = LINKS
        .with(|links| links.borrow().get(profile).copied())
        .filter(|page| conn_of(*page) == Some(0));
    let page = open.unwrap_or_else(|| {
        let page = make_page(
            mtm,
            0,
            Some(profile),
            Shown::Front,
            &format!("{} · PAO", platform_name(profile)),
            Size {
                width: WINDOW_WIDTH,
                height: WINDOW_HEIGHT,
            },
            "^$",
            false,
        );
        LINKS.with(|links| links.borrow_mut().insert(profile, page));
        page
    });
    if let Err(error) = go(0, 0, page, &json!({ "url": url })) {
        log::warn!("san hang browser: could not open {url}: {error}");
    }
    let _ = front(0, page);
}

/// The Safari this Mac has, whose name the pages give: the version its own
/// WebKit is.
fn safari_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        let path = NSString::from_str("/Applications/Safari.app");
        let key = NSString::from_str("CFBundleShortVersionString");
        // SAFETY: NSBundle's and NSDictionary's own getters.
        let version = unsafe {
            let bundle: Option<Retained<AnyObject>> =
                msg_send![class!(NSBundle), bundleWithPath: &*path];
            let info: Option<Retained<AnyObject>> = match bundle {
                Some(bundle) => msg_send![&bundle, infoDictionary],
                None => None,
            };
            let version: Option<Retained<AnyObject>> = match info {
                Some(info) => msg_send![&info, objectForKey: &*key],
                None => None,
            };
            version.as_deref().and_then(text_of)
        };
        version.unwrap_or_else(|| "18.0".to_owned())
    })
}

/// The name the pages give, for a scanner's own downloads to give it too.
fn user_agent() -> String {
    format!(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{} Safari/605.1.15",
        safari_version()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_opens_signed_in_as_its_platform() {
        assert_eq!(profile_for("https://www.douyin.com/video/1"), "douyin");
        assert_eq!(profile_for("https://v.douyin.com/abc/"), "douyin");
        assert_eq!(profile_for("https://www.tiktok.com/@a/video/1"), "tiktok");
        assert_eq!(profile_for("https://detail.1688.com/offer/1.html"), "1688");
        assert_eq!(
            profile_for("https://www.facebook.com/ads/library/?id=1"),
            "facebook"
        );
        assert_eq!(profile_for("http://user@m.facebook.com:443/x"), "facebook");
        assert_eq!(profile_for("https://notdouyin.com/"), "web");
        assert_eq!(profile_for("https://shopee.vn/x"), "web");
    }

    #[test]
    fn a_profile_keeps_its_store_name() {
        let douyin = identifier_for("douyin");
        assert_eq!(douyin, identifier_for("douyin"));
        assert_ne!(douyin, identifier_for("tiktok"));
        let groups: Vec<usize> = douyin.split('-').map(str::len).collect();
        assert_eq!(groups, [8, 4, 4, 4, 12]);
        assert_eq!(&douyin[14..15], "4");
        assert!(matches!(&douyin[19..20], "8" | "9" | "a" | "b"));
    }

    #[test]
    fn only_named_keys_are_pressed() {
        assert_eq!(key_of("ArrowDown").map(|(_, code, _)| code), Some(125));
        assert_eq!(key_of("Escape").map(|(_, code, _)| code), Some(53));
        assert!(key_of("F13").is_none());
    }

    #[test]
    fn the_scripts_take_their_names() {
        let page = PAGE_SCRIPT
            .replace("__NAME__", "\"pao1\"")
            .replace("__WATCH__", "\"\\\\/aweme\\\\/\"")
            .replace("__MOST__", "8");
        assert!(!page.contains("__"));
        assert!(
            !WORLD_SCRIPT
                .replace("__NAME__", "\"pao1\"")
                .contains("__NAME__")
        );
        assert!(
            !DOCUMENT_SCRIPT
                .replace("__WATCH__", "\".\"")
                .contains("__WATCH__")
        );
    }
}
