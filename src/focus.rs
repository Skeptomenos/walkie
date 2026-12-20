//! Field-specific insertion. Never replace a populated OpenCode composer:
//! its accessible text omits the identity of inline attachments.
use std::{ffi::c_void, ptr};

pub const PERMISSION: &str = "Bedienungshilfen für Walkie erlauben";
pub const CHANGED: &str = "Textfeld oder Cursor gewechselt";
pub const UNSUPPORTED: &str = "Kein unterstütztes Textfeld";
pub const NOT_EMPTY: &str = "Einfügen nur in ein leeres Feld möglich";
pub const UNCONFIRMED: &str = "Einfügen unbestätigt · Textfeld prüfen";
type Result<T> = std::result::Result<T, &'static str>;
thread_local! {
    static AX_STAGE:std::cell::Cell<Option<&'static str>>=const{std::cell::Cell::new(None)};
}
pub fn ax_stage() -> Option<&'static str> {
    AX_STAGE.take()
}
type Ref = *const c_void;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: Ref) -> u8;
    static kAXTrustedCheckOptionPrompt: Ref;
    fn AXUIElementCreateSystemWide() -> Ref;
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementGetTypeID() -> usize;
    fn AXUIElementGetPid(element: Ref, pid: *mut i32) -> i32;
    fn AXUIElementSetMessagingTimeout(element: Ref, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(element: Ref, name: Ref, value: *mut Ref) -> i32;
    fn AXUIElementCopyParameterizedAttributeValue(
        element: Ref,
        name: Ref,
        param: Ref,
        value: *mut Ref,
    ) -> i32;
    fn CGEventCreateKeyboardEvent(source: Ref, key: u16, down: bool) -> Ref;
    fn CGPreflightPostEventAccess() -> bool;
    fn CGEventSetFlags(event: Ref, flags: u64);
    fn CGEventKeyboardSetUnicodeString(event: Ref, count: usize, text: *const u16);
    fn CGEventPostToPid(pid: i32, event: Ref);
    fn AXUIElementIsAttributeSettable(element: Ref, name: Ref, writable: *mut u8) -> i32;
    fn AXUIElementSetAttributeValue(element: Ref, name: Ref, value: Ref) -> i32;
    fn AXValueGetTypeID() -> usize;
    fn AXValueCreate(kind: u32, range: *const Range) -> Ref;
    fn AXValueGetValue(value: Ref, kind: u32, out: *mut Range) -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: Ref;
    fn CFRelease(value: Ref);
    fn CFEqual(left: Ref, right: Ref) -> u8;
    fn CFHash(value: Ref) -> usize;
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFRetain(value: Ref) -> Ref;
    fn CFNumberGetTypeID() -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetLength(value: Ref) -> isize;
    fn CFStringGetCharacters(value: Ref, range: Range, buffer: *mut u16);
    fn CFNumberGetValue(value: Ref, kind: isize, out: *mut isize) -> u8;
    fn CFStringCreateWithBytes(
        allocator: Ref,
        data: *const u8,
        len: isize,
        encoding: u32,
        external: u8,
    ) -> Ref;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_callbacks: Ref,
        value_callbacks: Ref,
    ) -> Ref;
}

// Each non-null Create/Copy result owns exactly one retain.
struct Owned(Ref);
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the retained reference is released only here.
        unsafe { CFRelease(self.0) }
    }
}
impl PartialEq for Owned {
    fn eq(&self, other: &Self) -> bool {
        // SAFETY: both references are live CF objects.
        unsafe { CFEqual(self.0, other.0) != 0 }
    }
}
impl Owned {
    fn string(s: &str) -> Result<Self> {
        // SAFETY: CF copies the UTF-8 bytes before returning.
        let value = unsafe {
            CFStringCreateWithBytes(ptr::null(), s.as_ptr(), s.len() as isize, 0x08000100, 0)
        };
        if value.is_null() {
            Err(UNSUPPORTED)
        } else {
            Ok(Self(value))
        }
    }
}

pub fn trusted() -> bool {
    // SAFETY: no arguments or permission prompt.
    unsafe { AXIsProcessTrusted() != 0 }
}

pub fn request_permission() {
    // SAFETY: the single key and value are system constants and outlive the
    // dictionary. Only the explicit permission button requests a macOS prompt.
    unsafe {
        let dict = CFDictionaryCreate(
            ptr::null(),
            &kAXTrustedCheckOptionPrompt,
            &kCFBooleanTrue,
            1,
            ptr::null(),
            ptr::null(),
        );
        if !dict.is_null() {
            let options = Owned(dict);
            AXIsProcessTrustedWithOptions(options.0);
        }
    }
}

#[repr(C)]
#[derive(Default, PartialEq, Clone, Copy)]
struct Range {
    location: isize,
    length: isize,
}

fn validate_role(role: Owned, subrole: Option<Owned>) -> Result<()> {
    if role != Owned::string("AXTextArea")?
        && role != Owned::string("AXTextField")?
        && role != Owned::string("AXComboBox")?
    {
        return Err(UNSUPPORTED);
    }
    if let Some(subrole) = subrole
        && subrole != Owned::string("AXSearchField")?
        && subrole != Owned::string("AXUnknown")?
    {
        return Err(UNSUPPORTED); // includes AXSecureTextField
    }
    Ok(())
}

#[derive(PartialEq)]
struct Element(Owned);
impl Element {
    fn writable(&self, name: &str) -> Result<bool> {
        let key = Owned::string(name)?;
        let mut writable = 0;
        // SAFETY: the receiver is a validated AX element and writable is an out byte.
        match unsafe { AXUIElementIsAttributeSettable(self.raw(), key.0, &mut writable) } {
            0 => Ok(writable != 0),
            -25205 => Ok(false),
            _ => Err(UNSUPPORTED),
        }
    }

    fn characters(&self) -> Result<isize> {
        let value = self.required("AXNumberOfCharacters")?;
        let mut count = -1;
        // SAFETY: kCFNumberCFIndexType (14) writes one signed pointer-sized integer.
        if unsafe {
            CFGetTypeID(value.0) != CFNumberGetTypeID()
                || CFNumberGetValue(value.0, 14, &mut count) == 0
        } || count < 0
        {
            return Err(UNSUPPORTED);
        }
        Ok(count)
    }

    fn raw(&self) -> Ref {
        (self.0).0
    }
    fn attribute(&self, name: &str) -> Result<Option<Owned>> {
        let mut value = ptr::null();
        let key = Owned::string(name)?;
        // SAFETY: Element holds an AXUIElement; the out parameter is valid.
        match unsafe { AXUIElementCopyAttributeValue(self.raw(), key.0, &mut value) } {
            0 if !value.is_null() => Ok(Some(Owned(value))),
            -25205 | -25212 => Ok(None), // unsupported or absent; not a timeout
            _ => Err(UNSUPPORTED),
        }
    }
    fn required(&self, name: &str) -> Result<Owned> {
        self.attribute(name)?.ok_or(UNSUPPORTED)
    }
    fn element(&self, name: &str) -> Result<Self> {
        let value = self.required(name)?;
        // SAFETY: validate the opaque attribute before using AX element APIs.
        if unsafe { CFGetTypeID(value.0) != AXUIElementGetTypeID() } {
            return Err(UNSUPPORTED);
        }
        Ok(Self(value))
    }
    fn range_text(&self, range: &Owned) -> Result<Owned> {
        let key = Owned::string("AXStringForRange")?;
        let mut raw = ptr::null();
        // SAFETY: the retained range and name outlive the copy operation.
        if unsafe {
            AXUIElementCopyParameterizedAttributeValue(self.raw(), key.0, range.0, &mut raw)
        } != 0
            || raw.is_null()
        {
            return Err(UNSUPPORTED);
        }
        Ok(Owned(raw))
    }

    fn fingerprint(&self) -> Result<u64> {
        use std::hash::{Hash, Hasher};
        let count = self.characters().or_else(|_| {
            let value = self.required("AXValue")?;
            // SAFETY: the retained AX value must be a CFString.
            unsafe {
                if CFGetTypeID(value.0) != CFStringGetTypeID() {
                    return Err(UNSUPPORTED);
                }
                Ok(CFStringGetLength(value.0))
            }
        })?;
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        if count > 0 {
            self.snapshot(count)?.hash(&mut hash);
        }
        Ok(hash.finish())
    }

    fn snapshot(&self, count: isize) -> Result<Vec<u16>> {
        if !(1..=1_048_576).contains(&count) {
            return Err(UNSUPPORTED);
        }
        let complete = |value: &Owned| {
            // SAFETY: read the length only after confirming the CFString type.
            unsafe {
                CFGetTypeID(value.0) == CFStringGetTypeID() && CFStringGetLength(value.0) == count
            }
        };
        // An attachment may be represented by a different label in AXValue.
        // Use the range representation only if it agrees with the AX offsets.
        let value = match self.required("AXValue") {
            Ok(value) if complete(&value) => value,
            _ => self.range_text(&range_value(Range {
                location: 0,
                length: count,
            })?)?,
        };
        // SAFETY: check the type, then require a complete UTF-16 representation.
        if !complete(&value) {
            return Err(UNSUPPORTED);
        }
        let mut units = vec![0; count as usize];
        // SAFETY: units contains exactly count UniChars.
        unsafe {
            CFStringGetCharacters(
                value.0,
                Range {
                    location: 0,
                    length: count,
                },
                units.as_mut_ptr(),
            )
        };
        Ok(units)
    }

    fn selection(&self) -> Result<Range> {
        Self::decode_selection(self.required("AXSelectedTextRange")?)
    }
    fn decode_selection(value: Owned) -> Result<Range> {
        let mut range = Range::default();
        // SAFETY: 4 is kAXValueTypeCFRange. Range has the two native CFIndex fields.
        if unsafe {
            CFGetTypeID(value.0) != AXValueGetTypeID()
                || AXValueGetValue(value.0, 4, &mut range) == 0
        } || range.location < 0
            || range.length < 0
        {
            return Err(UNSUPPORTED);
        }
        Ok(range)
    }
    fn caret(&self) -> Result<Range> {
        let r = self.selection()?;
        if r.length == 0 {
            Ok(r)
        } else {
            Err(UNSUPPORTED)
        }
    }

    fn set(&self, name: &str, value: &Owned) -> Result<()> {
        let name = Owned::string(name)?;
        // SAFETY: all three retained AX/CF objects outlive the setter.
        if unsafe { AXUIElementSetAttributeValue(self.raw(), name.0, value.0) } == 0 {
            Ok(())
        } else {
            Err(UNCONFIRMED)
        }
    }
}

fn range_value(range: Range) -> Result<Owned> {
    // SAFETY: kAXValueTypeCFRange copies both CFIndex fields.
    let raw = unsafe { AXValueCreate(4, &range) };
    if raw.is_null() {
        Err(UNSUPPORTED)
    } else {
        Ok(Owned(raw))
    }
}

#[derive(PartialEq)]
pub struct Field {
    pid: i32,
    window: Element,
    field: Element,
    caret: Range,
    write: Write,
    // A cached target is only valid while Walkie or the original app is frontmost.
    content: Option<u64>,
}

#[derive(PartialEq)]
enum Write {
    Live,
    KeyOnly,
    Paste,
    Selection,
    EmptyValue,
    Composer(Vec<u16>),
}

// Keep native event owners alive across the last focus and clipboard checks.
struct KeyPress {
    pid: i32,
    events: [Owned; 2],
}

impl KeyPress {
    fn dispatch(self) -> Result<()> {
        self.dispatch_paced(std::time::Duration::ZERO)
    }
    fn dispatch_paced(self, gap: std::time::Duration) -> Result<()> {
        if front_pid() != Some(self.pid) {
            return Err(CHANGED);
        }
        for (i, event) in self.events.into_iter().enumerate() {
            if i == 1 && !gap.is_zero() {
                std::thread::sleep(gap);
            }
            // SAFETY: the owner lives through this post to the verified process.
            unsafe { CGEventPostToPid(self.pid, event.0) };
        }
        Ok(())
    }
}

#[cfg(not(test))]
pub fn diagnostic(target: Option<&Field>) -> serde_json::Value {
    use serde_json::json;
    let app = |pid: i32| {
        objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .and_then(|a| a.bundleIdentifier())
            .map(|id| id.to_string())
    };
    // SAFETY: the element owns the reference for this call. Hashes are only
    // correlation hints; equality below uses the actual AX objects.
    let id = |e: &Element| unsafe { CFHash(e.raw()) };
    let pid = active_pid();
    let front = pid.and_then(|p| application(p).ok());
    let window = front
        .as_ref()
        .and_then(|a| a.element("AXFocusedWindow").ok());
    let field = front
        .as_ref()
        .and_then(|a| a.element("AXFocusedUIElement").ok());
    json!({"front_pid":pid,"front_app":pid.and_then(app),"front_window":window.as_ref().map(id),
    "target":target.map(|t|json!({"pid":t.pid,"app":app(t.pid),"window":id(&t.window),
        "same_window":window.as_ref().map(|w|w==&t.window),
        "same_field":field.as_ref().map(|f|f==&t.field),
        "same_caret":field.as_ref().filter(|f|*f==&t.field).and_then(|f|f.caret().ok()).map(|c|c==t.caret),
        "method":match t.write{Write::Live=>"live_paste",Write::Paste=>"paste",Write::Composer(_)=>"composer",Write::Selection=>"selection",Write::EmptyValue=>"empty_value",Write::KeyOnly=>"pending"}
    }))})
}

fn opencode(pid: i32) -> bool {
    objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|app| app.bundleIdentifier())
        .is_some_and(|id| {
            matches!(
                id.to_string().as_str(),
                "ai.opencode.desktop" | "anomaly.opencode-rune"
            )
        })
}

fn electron(pid: i32) -> bool {
    objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|app| app.bundleURL())
        .and_then(|url| url.to_file_path())
        .is_some_and(|p| {
            p.join("Contents/Frameworks/Electron Framework.framework")
                .is_dir()
        })
}

fn front_pid() -> Option<i32> {
    active_pid().filter(|&pid| pid as u32 != std::process::id())
}

fn active_pid() -> Option<i32> {
    objc2_app_kit::NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
        .filter(|&pid| pid > 0)
}
pub fn front_name() -> String {
    front_pid().map(app_name).unwrap_or_else(|| "Extern".into())
}
fn app_name(pid: i32) -> String {
    objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|a| a.bundleIdentifier())
        .map(|v| match v.to_string().as_str() {
            "ai.opencode.desktop" | "anomaly.opencode-rune" => "OpenCode".into(),
            "com.t3tools.t3code" => "T3 Code".into(),
            "com.google.Chrome" => "Chrome".into(),
            other => other.rsplit('.').next().unwrap_or(other).to_owned(),
        })
        .unwrap_or_else(|| "Extern".into())
}

fn application(pid: i32) -> Result<Element> {
    // SAFETY: Create returns a retained object if the process exists.
    let raw = unsafe { AXUIElementCreateApplication(pid) };
    if raw.is_null() {
        return Err(UNSUPPORTED);
    }
    let app = Element(Owned(raw));
    // SAFETY: the retained application outlives the timeout setter.
    if unsafe { AXUIElementSetMessagingTimeout(raw, 0.15) } != 0 {
        return Err(UNSUPPORTED);
    }
    Ok(app)
}

thread_local! {
    static ELECTRON: std::cell::RefCell<std::collections::HashSet<i32>> = Default::default();
}

fn enable_electron_tree(pid: i32) {
    // Electron may expose just the window until an assistive client requests
    // its accessibility tree. This is a runtime flag on the active app only.
    if ELECTRON.with_borrow(|seen| seen.contains(&pid)) {
        return;
    }
    let Ok(app) = application(pid) else { return };
    let Ok(key) = Owned::string("AXManualAccessibility") else {
        return;
    };
    // SAFETY: app and attribute are live; kCFBooleanTrue is process-global.
    if unsafe { AXUIElementSetAttributeValue(app.raw(), key.0, kCFBooleanTrue) } == 0 {
        ELECTRON.with_borrow_mut(|seen| seen.insert(pid));
    }
}

#[derive(Default)]
pub struct EditorWatch {
    candidate: Option<Field>,
    next: Option<std::time::Instant>,
}

impl EditorWatch {
    pub fn handoff(&mut self) -> Option<Result<Field>> {
        let candidate = self.candidate.take()?;
        Some(candidate.remember())
    }

    pub fn warm(&mut self) {
        let now = std::time::Instant::now();
        if self.next.is_some_and(|t| t > now) {
            return;
        }
        self.next = Some(now + std::time::Duration::from_millis(180));
        let Some(front) = front_pid() else { return };
        // Only identity and selection while idle. Never request editor text here.
        if let Ok(field) = Field::button_target() {
            self.candidate = Some(field);
        } else if self.candidate.as_ref().is_some_and(|f| f.pid != front) {
            self.candidate = None;
        }
    }
}

fn splice(units: &[u16], at: usize, text: &str) -> Result<(String, isize)> {
    let (left, right) = units.split_at_checked(at).ok_or(UNSUPPORTED)?;
    // Independent decoding also rejects a caret inside a surrogate pair.
    let mut before = String::from_utf16(left).map_err(|_| UNSUPPORTED)?;
    let after = String::from_utf16(right).map_err(|_| UNSUPPORTED)?;
    if before.ends_with(|c: char| c.is_alphanumeric() || ".,!?;:".contains(c))
        && text.starts_with(char::is_alphanumeric)
    {
        before.push(' ');
    }
    before.push_str(text);
    if before.ends_with(|c: char| c.is_alphanumeric() || ".,!?;:".contains(c))
        && after.starts_with(char::is_alphanumeric)
    {
        before.push(' ');
    }
    let cursor = before.encode_utf16().count() as isize;
    before.push_str(&after);
    Ok((before, cursor))
}

fn empty_value(caret: &Range, characters: isize) -> Result<Write> {
    if caret.location == 0 && caret.length == 0 && characters == 0 {
        Ok(Write::EmptyValue)
    } else {
        Err(NOT_EMPTY)
    }
}

// Read geometry only. On any missing menu attribute keep the HUD below the bar.
pub fn menu_end(pid: i32) -> Result<f32> {
    if pid <= 0 || !trusted() {
        return Err(PERMISSION);
    }
    // SAFETY: Create returns a retained object; check it before wrapping it.
    let raw = unsafe { AXUIElementCreateApplication(pid) };
    if raw.is_null() {
        return Err(UNSUPPORTED);
    }
    let app = Element(Owned(raw));
    // SAFETY: app is a live AX object.
    if unsafe { AXUIElementSetMessagingTimeout(raw, 0.05) } != 0 {
        return Err(UNSUPPORTED);
    }
    let bar = app.element("AXMenuBar")?;
    let items = bar.required("AXChildren")?;
    // SAFETY: check the array type before reading any indexed elements.
    let count = unsafe {
        if CFGetTypeID(items.0) != CFArrayGetTypeID() {
            return Err(UNSUPPORTED);
        }
        CFArrayGetCount(items.0)
    };
    let mut end = 0_f64;
    for i in 0..count {
        // SAFETY: i is in bounds. Retain the checked element for Owned.
        let item = unsafe {
            let child = CFArrayGetValueAtIndex(items.0, i);
            if child.is_null() || CFGetTypeID(child) != AXUIElementGetTypeID() {
                return Err(UNSUPPORTED);
            }
            Element(Owned(CFRetain(child)))
        };
        let pair = |name, kind| {
            let v = item.required(name)?;
            let mut xy = [0_f64; 2];
            // SAFETY: CGPoint (1) and CGSize (2) both contain two CGFloat values.
            if unsafe {
                CFGetTypeID(v.0) != AXValueGetTypeID()
                    || AXValueGetValue(v.0, kind, xy.as_mut_ptr().cast()) == 0
            } {
                return Err(UNSUPPORTED);
            }
            Ok(xy[0])
        };
        let x = pair("AXPosition", 1)?;
        let width = pair("AXSize", 2)?;
        if !x.is_finite() || !width.is_finite() || width < 0. {
            return Err(UNSUPPORTED);
        }
        end = end.max(x + width);
    }
    if end > 0. {
        Ok(end as f32)
    } else {
        Err(UNSUPPORTED)
    }
}

fn live_target(app: bool, window: bool, field: bool, start: isize, end: isize) -> Result<()> {
    if !app || !window || (start >= 0 && end >= 0 && (!field || start != end)) {
        Err(CHANGED)
    } else {
        Ok(())
    }
}

#[test]
fn live_paste_accepts_missing_caret_but_not_observed_moves() {
    assert!(live_target(true, true, false, -1, -1).is_ok());
    assert!(live_target(true, true, false, -1, 3).is_ok());
    assert!(live_target(false, true, true, -1, -1).is_err());
    assert!(live_target(true, false, true, -1, -1).is_err());
    assert!(live_target(true, true, false, 3, 3).is_err());
    assert!(live_target(true, true, true, 3, 4).is_err());
}

impl Field {
    pub fn dictation() -> Result<Self> {
        Self::resolve_mode(front_pid().ok_or(UNSUPPORTED)?, false, None, true)
    }

    pub fn shortcut_only(&self) -> bool {
        self.write == Write::Live
    }

    pub fn capture() -> Result<Self> {
        Self::focused(false)
    }
    pub fn button_target() -> Result<Self> {
        Self::focused(true)
    }
    fn focused(keys: bool) -> Result<Self> {
        Self::resolve(front_pid().ok_or(UNSUPPORTED)?, keys, None)
    }

    fn resolve(front: i32, keys: bool, saved: Option<&Self>) -> Result<Self> {
        Self::resolve_mode(front, keys, saved, false)
    }

    fn resolve_mode(front: i32, keys: bool, saved: Option<&Self>, live: bool) -> Result<Self> {
        AX_STAGE.set(Some("permission"));
        if !trusted() {
            return Err(PERMISSION);
        }
        AX_STAGE.set(Some("secure_input"));
        // SAFETY: this reads the system secure-input flag without key data.
        if unsafe { IsSecureEventInputEnabled() } != 0 {
            return Err(UNSUPPORTED);
        }
        AX_STAGE.set(Some("active_app"));
        let active = active_pid().ok_or(CHANGED)?;
        if active != front && !(saved.is_some() && active as u32 == std::process::id()) {
            return Err(CHANGED);
        }
        let is_electron = electron(front);
        if is_electron {
            enable_electron_tree(front);
        }
        // Application-scoped lookup also works when the system-wide element
        // returns kAXErrorCannotComplete for an otherwise accessible editor.
        AX_STAGE.set(Some("focused_element"));
        let field = if let Some(previous) = saved
            && active != front
        {
            // Inactive Electron windows may expose no AXFocusedUIElement.
            // Reuse only the exact retained field for read-only validation.
            // SAFETY: previous owns this AX reference; balance this retain in Owned.
            Element(Owned(unsafe { CFRetain(previous.field.raw()) }))
        } else {
            application(front)?
                .element("AXFocusedUIElement")
                .or_else(|_| {
                    // SAFETY: Create returns an owned AXUIElement. Bound requests so a
                    // nonresponsive application cannot stall the recorder indefinitely.
                    let system = unsafe { AXUIElementCreateSystemWide() };
                    if system.is_null() {
                        return Err(UNSUPPORTED);
                    }
                    let system = Element(Owned(system));
                    // SAFETY: system wraps the retained system-wide AX object.
                    if unsafe { AXUIElementSetMessagingTimeout(system.raw(), 0.15) } != 0 {
                        return Err(UNSUPPORTED);
                    }
                    system.element("AXFocusedUIElement")
                })
                .or_else(|e| {
                    if live {
                        AX_STAGE.set(Some("window_fallback"));
                        application(front)?.element("AXFocusedWindow")
                    } else {
                        Err(e)
                    }
                })?
        };
        AX_STAGE.set(Some("element_owner"));
        let mut pid = 0;
        // SAFETY: field was type-checked; pid is a valid out parameter.
        if unsafe { AXUIElementGetPid(field.raw(), &mut pid) } != 0
            || pid <= 0
            || pid as u32 == std::process::id()
            || front != pid
        {
            return Err(UNSUPPORTED);
        }
        AX_STAGE.set(Some("role"));
        let role = field.required("AXRole")?;
        let subrole = field.attribute("AXSubrole")?;
        if live {
            if subrole.as_ref() == Some(&Owned::string("AXSecureTextField")?) {
                AX_STAGE.set(Some("secure_field"));
                return Err(UNSUPPORTED);
            }
        } else {
            validate_role(role, subrole)?;
        }
        let boolean = |name| -> Result<Option<bool>> {
            // SAFETY: compare a retained attribute to the CFBoolean singleton.
            Ok(field
                .attribute(name)?
                .map(|v| unsafe { CFEqual(v.0, kCFBooleanTrue) != 0 }))
        };
        AX_STAGE.set(Some("enabled"));
        if boolean("AXEnabled")? == Some(false) {
            return Err(UNSUPPORTED);
        }
        AX_STAGE.set(Some("protected"));
        if boolean("AXProtectedContent")? == Some(true) {
            return Err(UNSUPPORTED);
        }
        AX_STAGE.set(Some("editable"));
        if !live && boolean("AXEditable")? == Some(false) {
            return Err(UNSUPPORTED);
        }
        AX_STAGE.set(Some("window"));
        let window = if live {
            let window = application(front)?.element("AXFocusedWindow")?;
            if let Ok(other) = field.element("AXWindow")
                && other != window
            {
                return Err(CHANGED);
            }
            window
        } else {
            field.element("AXWindow")?
        };
        AX_STAGE.set(Some("selection_range"));
        let caret = match field.attribute("AXSelectedTextRange")? {
            Some(value) => Element::decode_selection(value)?,
            None => {
                if !keys
                    && let Some(selected) = field.attribute("AXSelectedText")?
                    && selected != Owned::string("")?
                {
                    return Err(UNSUPPORTED);
                }
                Range {
                    location: -1,
                    length: 0,
                }
            }
        };
        AX_STAGE.set(Some("selected_text"));
        if !keys && caret.length != 0 {
            return Err(UNSUPPORTED);
        }
        AX_STAGE.set(Some("write_method"));
        // Only live dictation can address the window without a known editor.
        // Keep OpenCode's attachment-preserving path when its composer is visible.
        let write = if live
            && !(opencode(pid)
                && caret.location >= 0
                && field.required("AXRole")? == Owned::string("AXComboBox")?)
        {
            Write::Live
        } else if keys {
            Write::KeyOnly
        } else if caret.location < 0 || is_electron {
            Write::Paste
        } else if opencode(pid) && field.required("AXRole")? == Owned::string("AXComboBox")? {
            match field.characters() {
                Ok(0) if field.writable("AXValue").unwrap_or(false) => empty_value(&caret, 0)?,
                Ok(n) if n > 0 && caret.location <= n => field
                    .snapshot(n)
                    .map(Write::Composer)
                    .unwrap_or(Write::Paste),
                _ => Write::Paste,
            }
        } else if field.writable("AXSelectedText").unwrap_or(false) {
            Write::Selection
        } else {
            Write::Paste
        };
        let write = if live && write == Write::Paste {
            Write::Live
        } else {
            write
        };
        AX_STAGE.set(Some("remembered_content"));
        let content = if saved.is_some() {
            if caret.location < 0 || caret.length != 0 {
                return Err(UNSUPPORTED);
            }
            Some(field.fingerprint()?)
        } else {
            None
        };
        AX_STAGE.set(None);
        Ok(Self {
            pid,
            window,
            caret,
            write,
            field,
            content,
        })
    }

    fn same_editor(&self, other: &Self) -> bool {
        self.pid == other.pid && self.window == other.window && self.field == other.field
    }

    fn remember(&self) -> Result<Self> {
        let next = Self::resolve(self.pid, true, Some(self))?;
        if !self.same_editor(&next) || self.caret != next.caret {
            return Err(CHANGED);
        }
        Ok(next)
    }

    pub fn after_insert(&self) -> Result<Self> {
        let next = Self::resolve(self.pid, true, Some(self))?;
        if !self.same_editor(&next) {
            return Err(CHANGED);
        }
        Ok(next)
    }

    pub fn revalidate(&self) -> Result<Self> {
        let next = self.remember()?;
        if self.content != next.content {
            return Err(CHANGED);
        }
        Ok(next)
    }

    pub fn frontmost(&self) -> bool {
        front_pid() == Some(self.pid)
    }
    pub fn paste_confirmed(&self, units: usize) -> bool {
        self.caret.location >= 0
            && self.frontmost()
            && Self::dictation().is_ok_and(|next| {
                self.same_editor(&next)
                    && self.caret.location.checked_add_unsigned(units) == Some(next.caret.location)
            })
    }

    pub fn app_name(&self) -> String {
        app_name(self.pid)
    }

    pub fn activate(&self) -> Result<()> {
        self.check()?;
        if self.content.is_some() && !self.frontmost() {
            let app = objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(
                self.pid,
            )
            .ok_or(CHANGED)?;
            if !app.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty()) {
                return Err(CHANGED);
            }
        }
        Ok(())
    }

    pub fn prepare_delivery(&mut self) -> Result<()> {
        if self.content.is_none() {
            return Ok(());
        }
        if !self.frontmost() {
            return Err(CHANGED);
        }
        let next = Self::capture()?;
        if !self.same_editor(&next)
            || self.caret != next.caret
            || Some(next.field.fingerprint()?) != self.content
        {
            return Err(CHANGED);
        }
        *self = next;
        Ok(())
    }

    pub fn check(&self) -> Result<()> {
        if self.shortcut_only() {
            if !self.frontmost() {
                return Err(CHANGED);
            }
            let next = Self::dictation()?;
            return live_target(
                self.pid == next.pid,
                self.window == next.window,
                self.field == next.field,
                self.caret.location,
                next.caret.location,
            );
        }
        let current = if self.content.is_some() {
            Self::resolve(self.pid, true, Some(self))?
        } else {
            Self::focused(matches!(self.write, Write::KeyOnly))?
        };
        if *self == current {
            Ok(())
        } else {
            Err(CHANGED)
        }
    }

    pub fn method(&self, text: &str) -> crate::diagnostics::Event {
        let method = match self.write {
            Write::Live => "command_v_live",
            Write::Paste => "command_v",
            Write::Composer(_) if text.contains(['\t', '\n', '\r']) => "command_v",
            Write::Composer(_) => "composer",
            Write::Selection => "ax_selection",
            Write::EmptyValue => "ax_value",
            Write::KeyOnly => "key",
        };
        crate::diagnostics::Event::Method {
            method,
            caret: self.caret.location >= 0,
        }
    }
    pub fn insert(&self, text: &str, log: Option<&crate::diagnostics::Trace>) -> Result<()> {
        if text.is_empty()
            || text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
        {
            return Err(UNSUPPORTED);
        }
        if self.shortcut_only() {
            let shortcut = self.prepare_key(9, 1 << 20, &[])?;
            return crate::paste::send(
                text,
                true,
                log,
                || self.check(),
                || shortcut.dispatch_paced(std::time::Duration::from_millis(3)),
            );
        }
        if self.write == Write::Paste {
            return self.paste(text, log);
        }
        if let Write::Composer(units) = &self.write {
            let at = self.caret.location as usize;
            let (expected, end) = splice(units, at, text)?;
            let expected: Vec<_> = expected.encode_utf16().collect();
            let insertion = &expected[at..end as usize];
            if insertion.iter().any(|u| matches!(u, 9 | 10 | 13)) {
                return self.paste(
                    &String::from_utf16(insertion).map_err(|_| UNSUPPORTED)?,
                    log,
                );
            }
            // A single text event preserves rich editor objects. Key code 0
            // is never Return. Do not retry if delivery cannot be confirmed.
            self.post(0, 0, insertion)?;
            return self.confirm_composer(&expected, end);
        }
        let key = Owned::string(match self.write {
            Write::Selection => "AXSelectedText",
            Write::EmptyValue => "AXValue",
            _ => return Err(UNSUPPORTED),
        })?;
        let value = Owned::string(text)?;
        let length = text.encode_utf16().count() as isize;
        self.check()?;
        // SAFETY: target the original verified field, never an ambient keyboard
        // destination. An ambiguous timeout must not trigger a second write.
        if unsafe { AXUIElementSetAttributeValue(self.field.raw(), key.0, value.0) } != 0 {
            return Err(UNCONFIRMED);
        }
        // A custom editor may publish its new accessibility tree on the next frame.
        // Only retry the read, never the write.
        for delay in [0, 16, 32, 48, 64] {
            if delay > 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            let confirmed = match self.write {
                Write::Selection => self
                    .field
                    .caret()
                    .is_ok_and(|after| after.location - self.caret.location == length),
                Write::EmptyValue => self.field.characters() == Ok(length),
                Write::Composer(_) | Write::KeyOnly | Write::Paste | Write::Live => unreachable!(),
            };
            if confirmed {
                return Ok(());
            }
        }
        Err(UNCONFIRMED)
    }

    fn paste(&self, text: &str, log: Option<&crate::diagnostics::Trace>) -> Result<()> {
        self.check()?;
        let paste = self.prepare_key(9, 1 << 20, &[])?;
        crate::paste::send(text, false, log, || self.check(), || paste.dispatch())?;
        // Dispatch is not evidence that an editor accepted the text. Do not
        // issue a second write. Keep the transcript recoverable on uncertainty.
        if self.caret.location >= 0 {
            let expected = self.caret.location + text.encode_utf16().count() as isize;
            for delay in [8, 16, 32, 48, 64] {
                std::thread::sleep(std::time::Duration::from_millis(delay));
                if self.field.caret().is_ok_and(|r| r.location == expected) {
                    return Ok(());
                }
            }
        }
        Err(UNCONFIRMED)
    }

    fn confirm_composer(&self, expected: &[u16], end: isize) -> Result<()> {
        for delay in [0, 16, 32, 48, 64] {
            std::thread::sleep(std::time::Duration::from_millis(delay));
            if self.field.caret().is_ok_and(|r| r.location == end)
                && self.field.characters() == Ok(expected.len() as isize)
                && self
                    .field
                    .snapshot(expected.len() as isize)
                    .is_ok_and(|value| value == expected)
            {
                return Ok(());
            }
        }
        Err(UNCONFIRMED)
    }

    pub fn key(&self, action: usize) -> Result<()> {
        let (key, flags) = match action {
            0 if self.caret.length == 0 => (36, 0), // Return
            4 => (48, 0),
            5 => (53, 0),
            6 => (0, 1 << 20),                          // Command-A
            8 if self.caret.length > 0 => (8, 1 << 20), // Command-C
            _ => return Err(UNSUPPORTED),
        };
        self.post(key, flags, &[])
    }

    fn post(&self, key: u16, flags: u64, units: &[u16]) -> Result<()> {
        let press = self.prepare_key(key, flags, units)?;
        self.check()?;
        press.dispatch()
    }

    fn prepare_key(&self, key: u16, flags: u64, units: &[u16]) -> Result<KeyPress> {
        // SAFETY: preflight is read-only and does not prompt.
        if !unsafe { CGPreflightPostEventAccess() } {
            return Err(PERMISSION);
        }
        let event = |down| {
            // SAFETY: null requests a default source. Both events are owned.
            let raw = unsafe { CGEventCreateKeyboardEvent(ptr::null(), key, down) };
            if raw.is_null() {
                return Err(UNSUPPORTED);
            }
            // SAFETY: a non-null keyboard event accepts CGEventFlags.
            unsafe { CGEventSetFlags(raw, flags) };
            if !units.is_empty() {
                // SAFETY: CoreGraphics copies exactly this many UTF-16 units.
                unsafe { CGEventKeyboardSetUnicodeString(raw, units.len(), units.as_ptr()) };
            }
            Ok(Owned(raw))
        };
        Ok(KeyPress {
            pid: self.pid,
            events: [event(true)?, event(false)?],
        })
    }

    // Never issue a global Undo: it could remove a later user edit.
    pub fn undo(&self, text: &str) -> Result<()> {
        if self.write == Write::Paste {
            return Err(UNSUPPORTED);
        }
        let current = Self::button_target()?;
        if self.pid != current.pid
            || self.window != current.window
            || self.field != current.field
            || current.caret.length != 0
        {
            return Err(CHANGED);
        }
        let at = self.caret.location;
        if let Write::Composer(original) = &self.write {
            let (expected, end) = splice(original, at as usize, text)?;
            let expected: Vec<_> = expected.encode_utf16().collect();
            if current.caret.location != end
                || self.field.snapshot(self.field.characters()?)? != expected
            {
                return Err(CHANGED);
            }
            let range = Range {
                location: at,
                length: end - at,
            };
            current.check()?;
            self.field
                .set("AXSelectedTextRange", &range_value(range)?)?;
            let selected = Self::button_target()?;
            if selected.pid != self.pid
                || selected.window != self.window
                || selected.field != self.field
                || selected.caret != range
                || self.field.snapshot(self.field.characters()?)? != expected
            {
                return Err(CHANGED);
            }
            selected.post(51, 0, &[])?;
            return self.confirm_composer(original, at);
        }
        let length = text.encode_utf16().count() as isize;
        if current.caret.location != at + length {
            return Err(CHANGED);
        }
        let expected = Owned::string(text)?;
        let empty = Owned::string("")?;
        if self.write == Write::EmptyValue {
            if self.field.characters()? != length || self.field.required("AXValue")? != expected {
                return Err(CHANGED);
            }
            current.check()?;
            return self.field.set("AXValue", &empty);
        }
        let range = Range {
            location: at,
            length,
        };
        let param = range_value(range)?;
        if self.field.range_text(&param)? != expected {
            return Err(CHANGED);
        }
        current.check()?;
        self.field.set("AXSelectedTextRange", &param)?;
        let selected = Self::button_target()?;
        if selected.field != self.field
            || selected.caret != range
            || self.field.required("AXSelectedText")? != expected
        {
            return Err(CHANGED);
        }
        self.field.set("AXSelectedText", &empty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composer_preserves_both_sides_and_counts_utf16() {
        let units: Vec<_> = "🎤 Hallo Welt".encode_utf16().collect();
        assert_eq!(
            splice(&units, 9, "schöne"),
            Ok(("🎤 Hallo schöne Welt".into(), 16))
        );
        assert_eq!(
            splice(&units, units.len(), "weiter"),
            Ok(("🎤 Hallo Welt weiter".into(), 20))
        );
        assert_eq!(splice(&units, 1, "x"), Err(UNSUPPORTED));
        assert_eq!(splice(&units, 99, "x"), Err(UNSUPPORTED));
        assert!(Write::Composer(vec![1]) != Write::Composer(vec![2]));
    }

    #[test]
    fn whole_value_requires_an_empty_editor_and_caret() {
        let start = Range::default();
        assert!(empty_value(&start, 0) == Ok(Write::EmptyValue));
        assert!(empty_value(&start, 7) == Err(NOT_EMPTY));
        assert!(
            empty_value(
                &Range {
                    location: 1,
                    length: 0
                },
                0
            )
            .is_err()
        );
        assert!(
            empty_value(
                &Range {
                    location: 0,
                    length: 1
                },
                0
            )
            .is_err()
        );
        assert!(empty_value(&start, -1).is_err());
    }

    #[test]
    fn secure_and_non_text_controls_are_never_destinations() {
        for (role, subrole, supported) in [
            ("AXTextArea", None, true),
            ("AXComboBox", None, true),
            ("AXComboBox", Some("AXSecureTextField"), false),
            ("AXTextField", Some("AXSearchField"), true),
            ("AXTextField", Some("AXSecureTextField"), false),
            ("AXTextArea", Some("AXSecureTextField"), false),
            ("AXTextField", Some("Unrecognized"), false),
            ("AXButton", None, false),
        ] {
            let result = validate_role(
                Owned::string(role).unwrap(),
                subrole.map(|s| Owned::string(s).unwrap()),
            );
            assert_eq!(result.is_ok(), supported);
        }
    }
}
