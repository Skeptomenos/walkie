//! A single use, field-specific insertion. Never read AXValue, synthesize
//! keystrokes or replace the clipboard. All AX calls stay on the UI thread.
use std::{ffi::c_void, ptr};

pub const PERMISSION: &str = "Bedienungshilfen für Walkie erlauben";
pub const CHANGED: &str = "Textfeld oder Cursor gewechselt";
pub const UNSUPPORTED: &str = "Kein unterstütztes Textfeld";
pub const NOT_EMPTY: &str = "Einfügen nur in ein leeres Feld möglich";
const UNCONFIRMED: &str = "Einfügen unbestätigt · Textfeld prüfen";
type Result<T> = std::result::Result<T, &'static str>;
type Ref = *const c_void;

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
    fn AXUIElementIsAttributeSettable(element: Ref, name: Ref, writable: *mut u8) -> i32;
    fn AXUIElementSetAttributeValue(element: Ref, name: Ref, value: Ref) -> i32;
    fn AXValueGetTypeID() -> usize;
    fn AXValueGetValue(value: Ref, kind: u32, out: *mut Range) -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: Ref;
    fn CFRelease(value: Ref);
    fn CFEqual(left: Ref, right: Ref) -> u8;
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFRetain(value: Ref) -> Ref;
    fn CFNumberGetTypeID() -> usize;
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
#[derive(Default, PartialEq)]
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
    fn caret(&self) -> Result<Range> {
        let value = self.required("AXSelectedTextRange")?;
        let mut range = Range::default();
        // SAFETY: 4 is kAXValueTypeCFRange. Range has the two native CFIndex fields.
        if unsafe {
            CFGetTypeID(value.0) != AXValueGetTypeID()
                || AXValueGetValue(value.0, 4, &mut range) == 0
        } || range.location < 0
            || range.length != 0
        {
            return Err(UNSUPPORTED);
        }
        Ok(range)
    }
}

#[derive(PartialEq)]
pub struct Field {
    pid: i32,
    window: Element,
    field: Element,
    caret: Range,
    write: Write,
}

#[derive(Debug, PartialEq)]
enum Write {
    Selection,
    EmptyValue,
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

impl Field {
    pub fn capture() -> Result<Self> {
        if !trusted() {
            return Err(PERMISSION);
        }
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
        let field = system.element("AXFocusedUIElement")?;
        let mut pid = 0;
        // SAFETY: field was type-checked; pid is a valid out parameter.
        if unsafe { AXUIElementGetPid(field.raw(), &mut pid) } != 0
            || pid <= 0
            || pid as u32 == std::process::id()
        {
            return Err(UNSUPPORTED);
        }
        validate_role(field.required("AXRole")?, field.attribute("AXSubrole")?)?;
        let enabled = field.required("AXEnabled")?;
        // SAFETY: compare a retained attribute to the CFBoolean singleton.
        if unsafe { CFEqual(enabled.0, kCFBooleanTrue) } == 0 {
            return Err(UNSUPPORTED);
        }
        let window = field.element("AXWindow")?;
        let caret = field.caret()?;
        // Rune editors expose a read-only selection and writable whole value.
        // Never reconstruct or overwrite existing text, even at cursor zero.
        let write = if field.writable("AXSelectedText")? {
            Write::Selection
        } else if field.writable("AXValue")? && field.writable("AXSelectedTextRange")? {
            empty_value(&caret, field.characters()?)?
        } else {
            return Err(UNSUPPORTED);
        };
        Ok(Self {
            pid,
            window,
            caret,
            write,
            field,
        })
    }

    pub fn check(&self) -> Result<()> {
        if *self == Self::capture()? {
            Ok(())
        } else {
            Err(CHANGED)
        }
    }

    pub fn insert(self, text: &str) -> Result<()> {
        let key = Owned::string(match self.write {
            Write::Selection => "AXSelectedText",
            Write::EmptyValue => "AXValue",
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
        for delay in [0, 16, 32, 48] {
            if delay > 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            let confirmed = match self.write {
                Write::Selection => self
                    .field
                    .caret()
                    .is_ok_and(|after| after.location - self.caret.location == length),
                Write::EmptyValue => self.field.characters() == Ok(length),
            };
            if confirmed {
                return Ok(());
            }
        }
        Err(UNCONFIRMED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_value_requires_an_empty_editor_and_caret() {
        let start = Range::default();
        assert_eq!(empty_value(&start, 0), Ok(Write::EmptyValue));
        assert_eq!(empty_value(&start, 7), Err(NOT_EMPTY));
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
