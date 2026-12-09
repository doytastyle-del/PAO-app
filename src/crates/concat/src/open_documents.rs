// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! What macOS asks PAO to open: `open -a PAO <path>`, Finder's Open With,
//! and another of the person's apps handing over a project it made for
//! them - Săn hàng win's Make video builds a project around a video it found
//! and opens it here. Each arrives as the Apple Event "open documents",
//! whether PAO was already running or was launched to take it.
//!
//! AppKit answers that event itself unless told otherwise, and as the
//! window is not a document app its answer is an alert saying PAO cannot
//! open the file. It installs that answer as the application finishes
//! launching, over any put in place earlier, so PAO puts its own in when
//! the application says it will finish launching - before the event that
//! launched it, if one did, is dispatched - and once more at once, for a
//! run where that moment has passed.
//!
//! The handler runs on the main thread, from the run loop, at a moment the
//! window's state may be borrowed (a native dialog runs a loop of its own
//! under a handler). So it only keeps the paths and wakes the event loop,
//! which takes them with [`take`]; see `open_requested` in lib.rs.

use std::cell::OnceCell;
use std::path::PathBuf;
use std::sync::Mutex;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel};
use objc2_foundation::{NSString, NSURL};

/// A four-character code, as the Apple Event Manager spells its constants.
const fn four(code: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*code)
}

/// `kCoreEventClass`, `kAEOpenDocuments` and `keyDirectObject`.
const CORE_EVENT_CLASS: u32 = four(b"aevt");
const OPEN_DOCUMENTS: u32 = four(b"odoc");
const DIRECT_OBJECT: u32 = four(b"----");

/// Paths asked for and not taken yet, oldest first.
static ARRIVED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

thread_local! {
    /// The one handler, kept for the life of the main thread: neither the
    /// Apple Event Manager nor the notification centre keeps it alive.
    static HANDLER: OnceCell<Retained<OpenHandler>> = const { OnceCell::new() };
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this class
    // has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PAOOpenDocuments"]
    struct OpenHandler;

    impl OpenHandler {
        /// The "open documents" event: its direct object is a list of
        /// file URLs, or one.
        #[unsafe(method(openDocuments:withReplyEvent:))]
        fn open_documents(&self, event: &AnyObject, _reply: &AnyObject) {
            let paths = paths_of(event);
            if paths.is_empty() {
                log::warn!("open: macOS asked PAO to open something with no file in it; nothing opened");
                return;
            }
            log::info!(
                "open: macOS asked PAO to open {}",
                paths
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            if let Ok(mut arrived) = ARRIVED.lock() {
                arrived.extend(paths);
            }
            if let Err(error) = slint::invoke_from_event_loop(crate::open_requested) {
                log::warn!("open: could not wake the window to open what macOS asked for: {error}");
            }
        }

        /// NSApplicationWillFinishLaunchingNotification: AppKit has put its
        /// own answer to the event in place by now, and has not dispatched
        /// the one that launched the app yet.
        #[unsafe(method(applicationWillFinishLaunching:))]
        fn application_will_finish_launching(&self, _notification: &AnyObject) {
            self.answer_open_documents();
        }
    }
);

impl OpenHandler {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(());
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }

    /// Makes this the answer to "open documents", over AppKit's.
    fn answer_open_documents(&self) {
        // SAFETY: the Apple Event Manager's own methods, on the main
        // thread; the handler is kept alive by HANDLER, and the selector is
        // one of its methods, taking the event and the reply.
        unsafe {
            let manager: Retained<AnyObject> =
                msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
            let _: () = msg_send![
                &manager,
                setEventHandler: self,
                andSelector: sel!(openDocuments:withReplyEvent:),
                forEventClass: CORE_EVENT_CLASS,
                andEventID: OPEN_DOCUMENTS
            ];
        }
    }
}

/// The file paths in an "open documents" event's direct object.
fn paths_of(event: &AnyObject) -> Vec<PathBuf> {
    // SAFETY: NSAppleEventDescriptor's own getters, on the descriptors the
    // event carries. A list's items are counted from 1.
    unsafe {
        let direct: Option<Retained<AnyObject>> =
            msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT];
        let Some(direct) = direct else {
            return Vec::new();
        };
        let count: isize = msg_send![&direct, numberOfItems];
        let items: Vec<Retained<AnyObject>> = if count > 0 {
            (1..=count)
                .filter_map(|index| msg_send![&direct, descriptorAtIndex: index])
                .collect()
        } else {
            vec![direct]
        };
        items
            .iter()
            .filter_map(|item| {
                let url: Option<Retained<NSURL>> = msg_send![item, fileURLValue];
                url?.to_file_path()
            })
            .collect()
    }
}

/// Puts PAO's answer to "open documents" in place, now and as the
/// application finishes launching. On the main thread, before the event
/// loop starts; elsewhere it does nothing.
pub fn install() {
    let Some(mtm) = MainThreadMarker::new() else {
        log::warn!("open: not on the main thread, so files macOS asks PAO to open are not taken");
        return;
    };
    HANDLER.with(|cell| {
        if cell.get().is_some() {
            return;
        }
        let handler = cell.get_or_init(|| OpenHandler::new(mtm));
        handler.answer_open_documents();
        let name = NSString::from_str("NSApplicationWillFinishLaunchingNotification");
        let anyone: Option<&AnyObject> = None;
        // SAFETY: the notification centre's own method, on the main
        // thread; the observer is kept alive by HANDLER, and the selector
        // is one of its methods, taking the notification.
        unsafe {
            let center: Retained<AnyObject> =
                msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![
                &center,
                addObserver: &**handler,
                selector: sel!(applicationWillFinishLaunching:),
                name: &*name,
                object: anyone
            ];
        }
    });
}

/// The paths asked for since the last call, oldest first.
pub fn take() -> Vec<PathBuf> {
    ARRIVED
        .lock()
        .map(|mut arrived| std::mem::take(&mut *arrived))
        .unwrap_or_default()
}

/// Paths taken that could not be opened yet, ahead of any that came since.
pub fn put_back(mut paths: Vec<PathBuf>) {
    if let Ok(mut arrived) = ARRIVED.lock() {
        paths.append(&mut arrived);
        *arrived = paths;
    }
}
