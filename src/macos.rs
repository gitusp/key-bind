use std::fmt;
use std::ptr::{self, NonNull};

use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSScreen, NSWorkspace};
use objc2_application_services::{
    AXError, AXIsProcessTrustedWithOptions, AXUIElement, AXValue, AXValueType,
    kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{
    CFBoolean, CFDictionary, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize,
};

use crate::place::{self, Place, Rect, Screen};

#[derive(Debug)]
pub enum Error {
    NotTrusted,
    NoFrontmostApp,
    NoFocusedWindow,
    Ax(&'static str, AXError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotTrusted => f.write_str(
                "this process is not trusted for Accessibility. In System Settings > \
                 Privacy & Security > Accessibility, turn on the app that runs this command.",
            ),
            Error::NoFrontmostApp => f.write_str("no app is frontmost"),
            Error::NoFocusedWindow => f.write_str("the frontmost app has no focused window"),
            Error::Ax(attribute, code) => write!(
                f,
                "cannot place the window: {attribute}: AX error {}",
                code.0
            ),
        }
    }
}

pub fn place_focused_window(mtm: MainThreadMarker, place: Place) -> Result<(), Error> {
    if !is_trusted_with_prompt() {
        return Err(Error::NotTrusted);
    }
    let pid = frontmost_pid().ok_or(Error::NoFrontmostApp)?;
    // SAFETY: AXUIElementCreateSystemWide has no preconditions.
    let system_wide = unsafe { AXUIElement::new_system_wide() };
    // A hung app blocks each AX call until this timeout, 6 s by default. Set on
    // the system-wide element, it applies to every element of this process.
    // SAFETY: the element is valid, and the timeout is positive.
    let code = unsafe { system_wide.set_messaging_timeout(1.0) };
    if code != AXError::Success {
        eprintln!(
            "place: cannot set the Accessibility timeout: AX error {}",
            code.0
        );
    }
    // SAFETY: AXUIElementCreateApplication accepts any pid.
    let app = unsafe { AXUIElement::new_application(pid) };
    let window = match copy_attribute(&app, "AXFocusedWindow") {
        Err(Error::Ax(_, AXError::NoValue)) => return Err(Error::NoFocusedWindow),
        result => result?,
    }
    .downcast::<AXUIElement>()
    .map_err(|_| Error::Ax("AXFocusedWindow", AXError::Failure))?;
    let position: CGPoint = read_attribute(&window, "AXPosition")?;
    let size: CGSize = read_attribute(&window, "AXSize")?;
    let window_rect = Rect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    };
    let Some(target) = place::target(place, window_rect, &screens(mtm)) else {
        return Ok(());
    };
    let size = CGSize {
        width: target.width,
        height: target.height,
    };
    write_attribute(&window, "AXSize", size)?;
    write_attribute(
        &window,
        "AXPosition",
        CGPoint {
            x: target.x,
            y: target.y,
        },
    )?;
    // A window can shrink a new size to fit the screen around its old position,
    // so the size goes again after the move.
    write_attribute(&window, "AXSize", size)
}

fn is_trusted_with_prompt() -> bool {
    // SAFETY: the static is a valid CFString provided by the framework.
    let prompt = unsafe { kAXTrustedCheckOptionPrompt };
    let options = CFDictionary::from_slices(&[prompt], &[CFBoolean::new(true)]);
    // SAFETY: the options dictionary maps a CFString key to a CFBoolean, as documented.
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}

fn frontmost_pid() -> Option<i32> {
    autoreleasepool(|_| {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        Some(app.processIdentifier())
    })
}

fn screens(mtm: MainThreadMarker) -> Vec<Screen> {
    autoreleasepool(|_| {
        NSScreen::screens(mtm)
            .to_vec()
            .iter()
            .map(|screen| Screen {
                frame: rect(screen.frame()),
                visible_frame: rect(screen.visibleFrame()),
            })
            .collect()
    })
}

fn rect(cg: CGRect) -> Rect {
    Rect {
        x: cg.origin.x,
        y: cg.origin.y,
        width: cg.size.width,
        height: cg.size.height,
    }
}

fn ax_result(attribute: &'static str, code: AXError) -> Result<(), Error> {
    if code == AXError::Success {
        Ok(())
    } else {
        Err(Error::Ax(attribute, code))
    }
}

fn copy_attribute(
    element: &AXUIElement,
    attribute: &'static str,
) -> Result<CFRetained<CFType>, Error> {
    let mut value: *const CFType = ptr::null();
    // SAFETY: `value` is a valid place for the call to store the copied value.
    let code = unsafe {
        element.copy_attribute_value(
            &CFString::from_static_str(attribute),
            NonNull::from(&mut value),
        )
    };
    ax_result(attribute, code)?;
    let value = NonNull::new(value.cast_mut()).ok_or(Error::Ax(attribute, AXError::NoValue))?;
    // SAFETY: a successful copy hands the caller one reference to the value.
    Ok(unsafe { CFRetained::from_raw(value) })
}

/// # Safety
///
/// `KIND` must name the structure that `Self` is.
unsafe trait AxStruct: Default {
    const KIND: AXValueType;
}

// SAFETY: an AXValue of type CGPoint wraps a CGPoint.
unsafe impl AxStruct for CGPoint {
    const KIND: AXValueType = AXValueType::CGPoint;
}

// SAFETY: an AXValue of type CGSize wraps a CGSize.
unsafe impl AxStruct for CGSize {
    const KIND: AXValueType = AXValueType::CGSize;
}

fn read_attribute<T: AxStruct>(element: &AXUIElement, attribute: &'static str) -> Result<T, Error> {
    let value = copy_attribute(element, attribute)?
        .downcast::<AXValue>()
        .map_err(|_| Error::Ax(attribute, AXError::Failure))?;
    let mut out = T::default();
    // SAFETY: `out` is the structure that `T::KIND` names.
    let read = unsafe { value.value(T::KIND, NonNull::from(&mut out).cast()) };
    if read {
        Ok(out)
    } else {
        Err(Error::Ax(attribute, AXError::Failure))
    }
}

fn write_attribute<T: AxStruct>(
    element: &AXUIElement,
    attribute: &'static str,
    value: T,
) -> Result<(), Error> {
    // SAFETY: `value` is the structure that `T::KIND` names.
    let value = unsafe { AXValue::new(T::KIND, NonNull::from(&value).cast()) }
        .ok_or(Error::Ax(attribute, AXError::Failure))?;
    // SAFETY: the element and the value are valid CF objects.
    let code =
        unsafe { element.set_attribute_value(&CFString::from_static_str(attribute), &value) };
    ax_result(attribute, code)
}
