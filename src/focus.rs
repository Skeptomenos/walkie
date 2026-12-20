//! A single use, field-specific insertion. Never read AXValue, synthesize
//! keystrokes or replace the clipboard. All AX calls stay on the UI thread.
use std::{ffi::c_void, ptr};

pub const PERMISSION: &str = "Bedienungshilfen für Walkie erlauben";
pub const CHANGED: &str = "Textfeld oder Cursor gewechselt";
pub const UNSUPPORTED: &str = "Kein unterstütztes Textfeld";
const UNCONFIRMED: &str = "Einfügen unbestätigt · Textfeld prüfen";
type Result<T> = std::result::Result<T, &'static str>;
type Ref = *const c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: Ref) -> u8;
    static kAXTrustedCheckOptionPrompt: Ref;
    fn AXUIElementCreateSystemWide() -> Ref;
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
    if role != Owned::string("AXTextArea")? && role != Owned::string("AXTextField")? {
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
        let mut writable = 0;
        let key = Owned::string("AXSelectedText")?;
        // SAFETY: only query writability; never fetch the selected text.
        if unsafe { AXUIElementIsAttributeSettable(field.raw(), key.0, &mut writable) } != 0
            || writable == 0
        {
            return Err(UNSUPPORTED);
        }
        Ok(Self {
            pid,
            window: field.element("AXWindow")?,
            caret: field.caret()?,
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
        let key = Owned::string("AXSelectedText")?;
        let value = Owned::string(text)?;
        self.check()?;
        // SAFETY: target the original verified field, never an ambient keyboard
        // destination. An ambiguous timeout must not trigger a second write.
        if unsafe { AXUIElementSetAttributeValue(self.field.raw(), key.0, value.0) } != 0
            || !self.field.caret().is_ok_and(|after| {
                after.location - self.caret.location == text.encode_utf16().count() as isize
            })
        {
            return Err(UNCONFIRMED);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secure_and_non_text_controls_are_never_destinations() {
        for (role, subrole, supported) in [
            ("AXTextArea", None, true),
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
