//! Temporary, local-only clipboard for applications that need a native paste.
//! All calls run on the UI thread, including restoration while Walkie is hidden.
use crate::diagnostics::{Event, Trace};
use objc2::{
    AnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardContentsOptions, NSPasteboardItem, NSPasteboardItemDataProvider,
    NSPasteboardType, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSObject, NSString};
use std::sync::OnceLock;
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

pub const BUSY: &str = "Zwischenablage belegt";
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const READ_GRACE: Duration = Duration::from_millis(500);
type Items = Retained<NSArray<ProtocolObject<dyn NSPasteboardWriting>>>;
type Result<T> = std::result::Result<T, &'static str>;

struct Restore {
    log: Option<Trace>,
    offered: Instant,
    original: Items,
    version: isize,
    posted: Instant,
    provider: Option<Retained<WalkiePasteText>>,
}

// Adapted from Hex v3.8.1 src/paste/macos/promise.rs (see LICENSE).
struct Payload {
    text: String,
    read: OnceLock<Instant>,
}
define_class!(
    #[unsafe(super = NSObject)]
    #[ivars = Payload]
    struct WalkiePasteText;
    unsafe impl NSObjectProtocol for WalkiePasteText {}
    unsafe impl NSPasteboardItemDataProvider for WalkiePasteText {
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn provide(
            &self,
            _board: Option<&NSPasteboard>,
            item: &NSPasteboardItem,
            kind: &NSPasteboardType,
        ) {
            let payload = self.ivars();
            if item.setString_forType(&NSString::from_str(&payload.text), kind) {
                payload.read.get_or_init(Instant::now);
            }
        }
    }
);

impl Restore {
    fn report(&self, restore: &'static str) {
        if let Some(log) = &self.log {
            let read = self.provider.as_ref().and_then(|p| p.ivars().read.get());
            log.record(Event::Clipboard {
                read_ms: read.map(|at| at.saturating_duration_since(self.offered).as_millis()),
                after_read_ms: read.map(|at| at.elapsed().as_millis()),
                restore,
            });
        }
    }
    fn delay(&self, now: Instant) -> Option<Duration> {
        if let Some(provider) = &self.provider {
            // A delayed reader may request the same data again. The timeout
            // only applies while unread. An early manager read cannot shorten
            // the minimum hold after dispatch.
            if let Some(&read) = provider.ivars().read.get() {
                return (read.max(self.posted) + READ_GRACE).checked_duration_since(now);
            }
            let left = (self.posted + READ_TIMEOUT).checked_duration_since(now)?;
            return Some(left.min(Duration::from_millis(50)));
        }
        (self.posted + READ_GRACE).checked_duration_since(now)
    }
}

thread_local! {
    static PENDING: RefCell<Option<Restore>> = const { RefCell::new(None) };
}

fn snapshot(board: &NSPasteboard) -> Result<Items> {
    let items = board.pasteboardItems().ok_or(BUSY)?;
    let mut copies = Vec::new();
    for item in items.iter() {
        let types = item.types();
        // Never materialize promised files or inspect concealed payloads.
        if types.is_empty()
            || types.iter().any(|kind| {
                let name = kind.to_string().to_ascii_lowercase();
                name.contains("promis") || name.contains("concealed") || name.contains("password")
            })
        {
            return Err(BUSY);
        }
        let copy = NSPasteboardItem::new();
        for kind in types.iter() {
            let data = item.dataForType(&kind).ok_or(BUSY)?;
            if !copy.setData_forType(&data, &kind) {
                return Err(BUSY);
            }
        }
        copies.push(ProtocolObject::from_retained(copy));
    }
    Ok(NSArray::from_retained_slice(&copies))
}

fn restore(board: &NSPasteboard, old: Restore) -> Result<()> {
    if board.changeCount() != old.version {
        old.report("new_copy");
        return Ok(());
    }
    board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
    if old.original.is_empty() || board.writeObjects(&old.original) {
        old.report("restored");
        Ok(())
    } else {
        old.report("failed");
        Err(BUSY)
    }
}

fn offer(
    board: &NSPasteboard,
    pending: &mut Option<Restore>,
    text: &str,
    live: bool,
    log: Option<&Trace>,
    check: impl Fn() -> Result<()>,
    post: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let before = board.changeCount();
    // Let asynchronous readers consume an earlier paste before replacing it.
    if let Some(old) = pending
        .as_ref()
        .filter(|old| old.version == before && old.provider.is_some())
        && old.delay(Instant::now()).is_some()
    {
        return Err(BUSY);
    }
    if let Some(old) = pending
        .as_ref()
        .filter(|old| old.version == before && old.provider.is_none())
        && let Some(delay) = old.delay(Instant::now())
        && delay > Duration::from_millis(400)
    {
        std::thread::sleep(delay - Duration::from_millis(400));
    }
    let original = match pending.as_ref().filter(|old| old.version == before) {
        Some(old) => old.original.clone(),
        None => snapshot(board)?,
    };
    let item = NSPasteboardItem::new();
    let kind = NSString::from_str("public.utf8-plain-text");
    let provider = if live {
        let allocated = WalkiePasteText::alloc().set_ivars(Payload {
            text: text.to_owned(),
            read: OnceLock::new(),
        });
        // SAFETY: the provider inherits NSObject's initializer and owns its payload.
        let provider: Retained<WalkiePasteText> = unsafe { msg_send![super(allocated), init] };
        if !item.setDataProvider_forTypes(
            ProtocolObject::from_ref(&*provider),
            &NSArray::from_slice(&[&*kind]),
        ) {
            return Err(BUSY);
        }
        Some(provider)
    } else {
        if !item.setString_forType(&NSString::from_str(text), &kind) {
            return Err(BUSY);
        }
        None
    };
    for (kind, value) in [
        ("org.nspasteboard.TransientType", ""),
        ("org.nspasteboard.AutoGeneratedType", ""),
    ] {
        if !item.setString_forType(&NSString::from_str(value), &NSString::from_str(kind)) {
            return Err(BUSY);
        }
    }
    let items = NSArray::from_retained_slice(&[ProtocolObject::from_retained(item)]);
    check()?;
    if board.changeCount() != before {
        return Err(BUSY);
    }
    let cleared =
        board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
    let offered = Instant::now();
    let written = board.writeObjects(&items);
    let version = board.changeCount();
    // A competing clipboard owner wins, even while the target is pasting.
    if version != cleared {
        return Err(BUSY);
    }
    let mut state = Restore {
        offered,
        log: log.cloned(),
        provider,
        original,
        version,
        posted: offered,
    };
    if let Some(old) = pending.take() {
        old.report(if before == old.version {
            "chained"
        } else {
            "new_copy"
        });
    }
    let result = check().and_then(|_| {
        if written && board.changeCount() == version {
            post()
        } else {
            Err(BUSY)
        }
    });
    if let Err(e) = result {
        restore(board, state)?;
        return Err(e);
    }
    state.posted = Instant::now();
    *pending = Some(state);
    if let Some(log) = log {
        log.record(Event::Dispatched { live });
    }
    Ok(())
}

pub fn send(
    text: &str,
    live: bool,
    log: Option<&Trace>,
    check: impl Fn() -> Result<()>,
    post: impl FnOnce() -> Result<()>,
) -> Result<()> {
    PENDING.with_borrow_mut(|pending| {
        offer(
            &NSPasteboard::generalPasteboard(),
            pending,
            text,
            live,
            log,
            check,
            post,
        )
    })
}

#[cfg(not(test))]
pub fn pending() -> bool {
    PENDING.with_borrow(Option::is_some)
}

pub fn live_read() -> bool {
    PENDING.with_borrow(|slot| {
        slot.as_ref()
            .and_then(|r| r.provider.as_ref())
            .is_some_and(|p| p.ivars().read.get().is_some())
    })
}

pub fn poll(tx: &mut rune::Tx, flush: bool) {
    PENDING.with_borrow_mut(|pending| {
        let Some(old) = pending.as_ref() else { return };
        if !flush && let Some(delay) = old.delay(Instant::now()) {
            tx.wake_after(delay);
            return;
        }
        if let Some(old) = pending.take()
            && restore(&NSPasteboard::generalPasteboard(), old).is_err()
        {
            eprintln!("Walkie: clipboard restore failed");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    // AppKit shares type caches even across distinct named pasteboards.
    static BOARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn late_live_reads_keep_the_current_take_for_a_second_reader() {
        let _guard = BOARD.lock().unwrap();
        let board = NSPasteboard::pasteboardWithUniqueName();
        let kind = NSString::from_str("public.utf8-plain-text");
        for ms in [629, 933, 935, 24, 1999] {
            board.clearContents();
            assert!(board.setString_forType(&NSString::from_str("previous"), &kind));
            let mut pending = None;
            offer(
                &board,
                &mut pending,
                "current",
                true,
                None,
                || Ok(()),
                || Ok(()),
            )
            .unwrap();
            let old = pending.as_ref().unwrap();
            let posted = old.posted;
            let read = posted + Duration::from_millis(ms);
            // Advance the provider clock without sleeping or posting a shortcut.
            old.provider
                .as_ref()
                .unwrap()
                .ivars()
                .read
                .set(read)
                .unwrap();
            assert_eq!(board.stringForType(&kind).unwrap().to_string(), "current");
            let second = read + Duration::from_millis(15);
            if old.delay(second).is_none() {
                restore(&board, pending.take().unwrap()).unwrap();
            }
            assert_eq!(
                board.stringForType(&kind).unwrap().to_string(),
                "current",
                "first read at {ms} ms"
            );
            let old = pending.take().unwrap();
            assert_eq!(old.delay(second), Some(Duration::from_millis(485)));
            assert!(old.delay(read + Duration::from_millis(501)).is_none());
            restore(&board, old).unwrap();
            assert_eq!(board.stringForType(&kind).unwrap().to_string(), "previous");
        }
        board.clearContents();
    }

    #[test]
    fn live_offer_waits_for_a_read_and_restores_the_original() {
        let _guard = BOARD.lock().unwrap();
        let b = NSPasteboard::pasteboardWithUniqueName();
        b.clearContents();
        let kind = NSString::from_str("public.utf8-plain-text");
        assert!(b.setString_forType(&NSString::from_str("before"), &kind));
        let mut pending = None;
        offer(
            &b,
            &mut pending,
            "Hallo 🎤",
            true,
            None,
            || Ok(()),
            || Ok(()),
        )
        .unwrap();
        let old = pending.as_ref().unwrap();
        let late = old.posted + READ_TIMEOUT - Duration::from_millis(250);
        assert!(old.delay(late).is_some());
        assert!(
            old.delay(old.posted + READ_TIMEOUT + Duration::from_millis(1))
                .is_none()
        );
        assert_eq!(b.stringForType(&kind).unwrap().to_string(), "Hallo 🎤");
        assert!(old.delay(late).is_none());
        restore(&b, pending.take().unwrap()).unwrap();
        assert_eq!(b.stringForType(&kind).unwrap().to_string(), "before");
        b.clearContents();
    }

    #[test]
    fn focus_loss_after_writing_restores_without_dispatching() {
        let _guard = BOARD.lock().unwrap();
        let b = NSPasteboard::pasteboardWithUniqueName();
        b.clearContents();
        let kind = NSString::from_str("public.utf8-plain-text");
        assert!(b.setString_forType(&NSString::from_str("previous"), &kind));
        let version = b.changeCount();
        let mut pending = None;
        let result = offer(
            &b,
            &mut pending,
            "draft",
            false,
            None,
            || {
                if b.changeCount() == version {
                    Ok(())
                } else {
                    Err("changed")
                }
            },
            || panic!("must not post Cmd-V"),
        );
        assert_eq!(result, Err("changed"));
        assert!(pending.is_none());
        assert_eq!(b.stringForType(&kind).unwrap().to_string(), "previous");
        b.clearContents();
    }

    #[test]
    fn preserves_multiple_flavors_and_refuses_races_and_promises() {
        let _guard = BOARD.lock().unwrap();
        let b = NSPasteboard::pasteboardWithUniqueName();
        let kind = NSString::from_str("public.utf8-plain-text");
        let rich = NSString::from_str("public.html");
        let put = |k: &NSString, s: &str| assert!(b.setString_forType(&NSString::from_str(s), k));
        b.clearContents();
        put(&kind, "first");
        put(&rich, "<b>first</b>");
        let mut pending = None;
        offer(
            &b,
            &mut pending,
            "second",
            false,
            None,
            || Ok(()),
            || Ok(()),
        )
        .unwrap();
        restore(&b, pending.take().unwrap()).unwrap();
        assert_eq!(b.stringForType(&rich).unwrap().to_string(), "<b>first</b>");
        assert_eq!(b.stringForType(&kind).unwrap().to_string(), "first");
        assert!(
            offer(
                &b,
                &mut pending,
                "no",
                false,
                None,
                || {
                    b.clearContents();
                    put(&kind, "changed");
                    Ok(())
                },
                || panic!()
            )
            .is_err()
        );
        assert_eq!(b.stringForType(&kind).unwrap().to_string(), "changed");
        b.clearContents();
        put(
            &NSString::from_str("com.apple.pasteboard.promised-file-url"),
            "dummy",
        );
        let before = b.changeCount();
        assert!(offer(&b, &mut pending, "no", false, None, || Ok(()), || panic!()).is_err());
        assert_eq!(b.changeCount(), before);
        b.clearContents();
    }
    #[test]
    fn private_board_preserves_original_across_pastes_and_respects_new_copies() {
        let _guard = BOARD.lock().unwrap();
        let b = NSPasteboard::pasteboardWithUniqueName();
        let kind = NSString::from_str("public.utf8-plain-text");
        let copy = |s: &str| {
            b.clearContents();
            assert!(b.setString_forType(&NSString::from_str(s), &kind));
        };
        let read = || b.stringForType(&kind).unwrap().to_string();
        let mut pending = None;
        copy("original");
        let root = std::env::temp_dir().join(format!("walkie-board-{}", crate::history::now()));
        std::fs::create_dir(&root).unwrap();
        let log = Trace::new(Some(&root), 42);
        for text in ["one", "two"] {
            offer(
                &b,
                &mut pending,
                text,
                false,
                log.as_ref(),
                || Ok(()),
                || {
                    assert_eq!(read(), text);
                    Ok(())
                },
            )
            .unwrap();
        }
        restore(&b, pending.take().unwrap()).unwrap();
        assert_eq!(read(), "original");
        offer(
            &b,
            &mut pending,
            "three",
            false,
            log.as_ref(),
            || Ok(()),
            || Ok(()),
        )
        .unwrap();
        copy("new");
        restore(&b, pending.take().unwrap()).unwrap();
        assert_eq!(read(), "new");
        assert!(
            offer(
                &b,
                &mut pending,
                "four",
                false,
                log.as_ref(),
                || Ok(()),
                || Err("lost focus")
            )
            .is_err()
        );
        assert_eq!(read(), "new");
        let file = std::fs::read_dir(root.join("Diagnostics"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let rows = std::fs::read_to_string(file).unwrap();
        let statuses: Vec<_> = rows
            .lines()
            .filter_map(|s| {
                serde_json::from_str::<serde_json::Value>(s).unwrap()["data"]
                    .get("restore")
                    .cloned()
            })
            .collect();
        assert_eq!(statuses, ["chained", "restored", "new_copy", "restored"]);
        assert_eq!(rows.matches("dispatched").count(), 3);
        assert!(!rows.contains("four"));
        std::fs::remove_dir_all(root).unwrap();
        b.clearContents();
    }
}
