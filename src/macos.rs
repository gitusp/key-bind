use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::ExitCode;
use std::ptr::{self, NonNull};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::SystemTime;

use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSScreen, NSWorkspace};
use objc2_application_services::{
    AXError, AXIsProcessTrustedWithOptions, AXUIElement, AXValue, AXValueType,
    kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{
    CFBoolean, CFDictionary, CFMachPort, CFRetained, CFRunLoop, CFString, CFType, CGPoint, CGRect,
    CGSize, kCFRunLoopCommonModes,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventTapLocation, CGEventTapOptions,
    CGEventTapPlacement, CGEventTapProxy, CGEventType,
};

use crate::config::{self, Action, Rule};
use crate::keys::{Combo, KeyCode, KeyKind, Modifiers};
use crate::place::{self, Place, Rect, Screen};
use crate::remap::Remapper;

const SECONDARY_FN: u64 = CGEventFlags::MaskSecondaryFn.0;
const NUMERIC_PAD: u64 = CGEventFlags::MaskNumericPad.0;

const NX_DEVICELCTLKEYMASK: u64 = 0x1;
const NX_DEVICELSHIFTKEYMASK: u64 = 0x2;
const NX_DEVICERSHIFTKEYMASK: u64 = 0x4;
const NX_DEVICELCMDKEYMASK: u64 = 0x8;
const NX_DEVICERCMDKEYMASK: u64 = 0x10;
const NX_DEVICELALTKEYMASK: u64 = 0x20;
const NX_DEVICERALTKEYMASK: u64 = 0x40;
const NX_DEVICERCTLKEYMASK: u64 = 0x2000;

const MODIFIER_FLAGS: [(Modifiers, u64, u64); 4] = [
    (
        Modifiers::SHIFT,
        CGEventFlags::MaskShift.0,
        NX_DEVICELSHIFTKEYMASK,
    ),
    (
        Modifiers::CTRL,
        CGEventFlags::MaskControl.0,
        NX_DEVICELCTLKEYMASK,
    ),
    (
        Modifiers::OPT,
        CGEventFlags::MaskAlternate.0,
        NX_DEVICELALTKEYMASK,
    ),
    (
        Modifiers::CMD,
        CGEventFlags::MaskCommand.0,
        NX_DEVICELCMDKEYMASK,
    ),
];

const DEVICE_MODIFIER_BITS: u64 = NX_DEVICELCTLKEYMASK
    | NX_DEVICELSHIFTKEYMASK
    | NX_DEVICERSHIFTKEYMASK
    | NX_DEVICELCMDKEYMASK
    | NX_DEVICERCMDKEYMASK
    | NX_DEVICELALTKEYMASK
    | NX_DEVICERALTKEYMASK
    | NX_DEVICERCTLKEYMASK;

const PERMISSION_HELP: &str = "\
key-bind: this process is not trusted for Accessibility, so it cannot remap keys or place windows.
Open System Settings > Privacy & Security > Accessibility and turn on the app that starts key-bind:
  - your terminal app, when you start key-bind from a terminal
  - the key-bind binary itself, when launchd starts it
Then start key-bind again.";

fn modifiers_from_flags(flags: u64) -> Modifiers {
    MODIFIER_FLAGS
        .iter()
        .filter(|&&(_, generic, _)| flags & generic != 0)
        .fold(Modifiers::NONE, |mods, &(modifier, ..)| {
            mods.union(modifier)
        })
}

fn output_flags(original: u64, combo: Combo) -> u64 {
    let replaced = MODIFIER_FLAGS.iter().fold(
        DEVICE_MODIFIER_BITS | SECONDARY_FN | NUMERIC_PAD,
        |bits, &(_, generic, _)| bits | generic,
    );
    let modifiers = MODIFIER_FLAGS
        .iter()
        .filter(|&&(modifier, ..)| combo.mods.contains(modifier))
        .fold(0, |bits, &(_, generic, device)| bits | generic | device);
    let key = match combo.key.kind() {
        KeyKind::Plain => 0,
        KeyKind::Function => SECONDARY_FN,
        KeyKind::Arrow => SECONDARY_FN | NUMERIC_PAD,
    };
    original & !replaced | modifiers | key
}

enum Outcome {
    Pass,
    Replace(CFRetained<CGEvent>),
    Drop,
}

struct PlaceRequest {
    pid: i32,
    screens: Vec<Screen>,
    place: Place,
}

struct Tap {
    remapper: Remapper,
    config_path: PathBuf,
    config_modified: Option<SystemTime>,
    port: Option<CFRetained<CFMachPort>>,
    place_requests: Sender<PlaceRequest>,
}

impl Tap {
    fn handle(&mut self, event_type: CGEventType, event: &CGEvent) -> Outcome {
        let (action, key_down) = match event_type {
            CGEventType::KeyDown => {
                let key = keycode(event);
                let autorepeat = CGEvent::integer_value_field(
                    Some(event),
                    CGEventField::KeyboardEventAutorepeat,
                );
                if autorepeat != 0 {
                    (self.remapper.key_repeat(key), true)
                } else {
                    self.reload_if_changed();
                    let pressed = modifiers_from_flags(CGEvent::flags(Some(event)).0);
                    let action = self.remapper.key_down(key, pressed, frontmost_bundle_id);
                    if let Some(Action::Place(place)) = action
                        && let Some(request) = place_request(place)
                    {
                        // The send fails only if the worker panicked, and the panic is in the log.
                        let _ = self.place_requests.send(request);
                    }
                    (action, true)
                }
            }
            CGEventType::KeyUp => (self.remapper.key_up(keycode(event)), false),
            CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                if let Some(port) = &self.port {
                    CGEvent::tap_enable(port, true);
                }
                return Outcome::Pass;
            }
            _ => return Outcome::Pass,
        };
        match action {
            None => Outcome::Pass,
            Some(Action::Send(combo)) => {
                replacement(event, combo, key_down).map_or(Outcome::Pass, Outcome::Replace)
            }
            Some(Action::Place(_)) => Outcome::Drop,
        }
    }

    fn reload_if_changed(&mut self) {
        let modified = config::modified(&self.config_path);
        if modified == self.config_modified {
            return;
        }
        self.config_modified = modified;
        let path = self.config_path.display();
        match config::load(&self.config_path) {
            Ok(rules) => {
                eprintln!(
                    "reloaded {} rule{} from {path}",
                    rules.len(),
                    if rules.len() == 1 { "" } else { "s" }
                );
                self.remapper.set_rules(rules);
            }
            Err(err) => eprintln!("key-bind: kept the previous rules. {path}: {err}"),
        }
    }
}

fn keycode(event: &CGEvent) -> KeyCode {
    let raw = CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode);
    KeyCode::from_raw(raw as u16)
}

// A new event, because an event keeps the character data of the key it was created
// for. The Dock reads that data, so escape rewritten as tab still closes the app switcher.
fn replacement(event: &CGEvent, combo: Combo, key_down: bool) -> Option<CFRetained<CGEvent>> {
    let source = CGEvent::new_source_from_event(Some(event))?;
    // The source carries the event's user data but not its keyboard type, and the
    // new event's character comes from the source's keyboard type.
    let keyboard_type =
        CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeyboardType);
    CGEventSource::set_keyboard_type(Some(&source), keyboard_type as u32);
    let sent = CGEvent::new_keyboard_event(Some(&source), combo.key.raw(), key_down)?;
    let flags = output_flags(CGEvent::flags(Some(event)).0, combo);
    CGEvent::set_flags(Some(&sent), CGEventFlags(flags));
    let autorepeat =
        CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventAutorepeat);
    CGEvent::set_integer_value_field(
        Some(&sent),
        CGEventField::KeyboardEventAutorepeat,
        autorepeat,
    );
    CGEvent::set_timestamp(Some(&sent), CGEvent::timestamp(Some(event)));
    Some(sent)
}

fn frontmost_bundle_id() -> Option<String> {
    autoreleasepool(|_| {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        Some(app.bundleIdentifier()?.to_string())
    })
}

// NSScreen needs the main thread, where the tap calls back. The AX calls that
// follow can block on a hung app, so they run on the worker in `place_windows`.
fn place_request(place: Place) -> Option<PlaceRequest> {
    let mtm = MainThreadMarker::new()?;
    autoreleasepool(|_| {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let screens = NSScreen::screens(mtm)
            .to_vec()
            .iter()
            .map(|screen| Screen {
                frame: rect(screen.frame()),
                visible_frame: rect(screen.visibleFrame()),
            })
            .collect();
        Some(PlaceRequest {
            pid: app.processIdentifier(),
            screens,
            place,
        })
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

type AxFailure = (&'static str, AXError);

fn place_windows(requests: Receiver<PlaceRequest>) {
    // SAFETY: AXUIElementCreateSystemWide has no preconditions.
    let system_wide = unsafe { AXUIElement::new_system_wide() };
    // A hung app blocks each AX call until this timeout, 6 s by default. Set on
    // the system-wide element, it applies to every element of this process.
    // SAFETY: the element is valid, and the timeout is positive.
    let code = unsafe { system_wide.set_messaging_timeout(1.0) };
    if code != AXError::Success {
        eprintln!(
            "key-bind: cannot set the Accessibility timeout: AX error {}",
            code.0
        );
    }
    for request in requests {
        if let Err((attribute, code)) = place_window(&request) {
            eprintln!(
                "key-bind: cannot place the window: {attribute}: AX error {}",
                code.0
            );
        }
    }
}

fn place_window(request: &PlaceRequest) -> Result<(), AxFailure> {
    // SAFETY: AXUIElementCreateApplication accepts any pid.
    let app = unsafe { AXUIElement::new_application(request.pid) };
    let window = copy_attribute(&app, "AXFocusedWindow")?
        .downcast::<AXUIElement>()
        .map_err(|_| ("AXFocusedWindow", AXError::Failure))?;
    let position: CGPoint = read_attribute(&window, "AXPosition")?;
    let size: CGSize = read_attribute(&window, "AXSize")?;
    let window_rect = Rect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    };
    let Some(target) = place::target(request.place, window_rect, &request.screens) else {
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

fn ax_result(attribute: &'static str, code: AXError) -> Result<(), AxFailure> {
    if code == AXError::Success {
        Ok(())
    } else {
        Err((attribute, code))
    }
}

fn copy_attribute(
    element: &AXUIElement,
    attribute: &'static str,
) -> Result<CFRetained<CFType>, AxFailure> {
    let mut value: *const CFType = ptr::null();
    // SAFETY: `value` is a valid place for the call to store the copied value.
    let code = unsafe {
        element.copy_attribute_value(
            &CFString::from_static_str(attribute),
            NonNull::from(&mut value),
        )
    };
    ax_result(attribute, code)?;
    let value = NonNull::new(value.cast_mut()).ok_or((attribute, AXError::NoValue))?;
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

fn read_attribute<T: AxStruct>(
    element: &AXUIElement,
    attribute: &'static str,
) -> Result<T, AxFailure> {
    let value = copy_attribute(element, attribute)?
        .downcast::<AXValue>()
        .map_err(|_| (attribute, AXError::Failure))?;
    let mut out = T::default();
    // SAFETY: `out` is the structure that `T::KIND` names.
    let read = unsafe { value.value(T::KIND, NonNull::from(&mut out).cast()) };
    if read {
        Ok(out)
    } else {
        Err((attribute, AXError::Failure))
    }
}

fn write_attribute<T: AxStruct>(
    element: &AXUIElement,
    attribute: &'static str,
    value: T,
) -> Result<(), AxFailure> {
    // SAFETY: `value` is the structure that `T::KIND` names.
    let value = unsafe { AXValue::new(T::KIND, NonNull::from(&value).cast()) }
        .ok_or((attribute, AXError::Failure))?;
    // SAFETY: the element and the value are valid CF objects.
    let code =
        unsafe { element.set_attribute_value(&CFString::from_static_str(attribute), &value) };
    ax_result(attribute, code)
}

unsafe extern "C-unwind" fn on_event(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event: NonNull<CGEvent>,
    tap: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: `tap` is the leaked `Tap` that `run` registered, and the tap
    // calls back only on the main run loop, so nothing else borrows it.
    let tap = unsafe { &mut *tap.cast::<Tap>() };
    // SAFETY: the event stays valid for the duration of the callback.
    let event_ref = unsafe { event.as_ref() };
    // A panic must not unwind into CoreGraphics. The event passes through unchanged.
    match catch_unwind(AssertUnwindSafe(|| tap.handle(event_type, event_ref))) {
        // The system releases a returned new event along with the original,
        // so ownership of the replacement passes to the system.
        Ok(Outcome::Replace(sent)) => CFRetained::into_raw(sent).as_ptr(),
        Ok(Outcome::Drop) => ptr::null_mut(),
        Ok(Outcome::Pass) | Err(_) => event.as_ptr(),
    }
}

fn is_trusted_with_prompt() -> bool {
    // SAFETY: the static is a valid CFString provided by the framework.
    let prompt = unsafe { kAXTrustedCheckOptionPrompt };
    let options = CFDictionary::from_slices(&[prompt], &[CFBoolean::new(true)]);
    // SAFETY: the options dictionary maps a CFString key to a CFBoolean, as documented.
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}

pub fn run(
    _mtm: MainThreadMarker,
    config_path: PathBuf,
    config_modified: Option<SystemTime>,
    rules: Vec<Rule>,
) -> ExitCode {
    if !is_trusted_with_prompt() {
        eprintln!("{PERMISSION_HELP}");
        return ExitCode::FAILURE;
    }
    let (place_requests, requests) = mpsc::channel();
    thread::spawn(move || place_windows(requests));
    let tap = Box::into_raw(Box::new(Tap {
        remapper: Remapper::new(rules),
        config_path,
        config_modified,
        port: None,
        place_requests,
    }));
    let mask = (1 << CGEventType::KeyDown.0) | (1 << CGEventType::KeyUp.0);
    // SAFETY: `on_event` matches the callback signature, and `tap` is never freed.
    let port = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::HIDEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(on_event),
            tap.cast(),
        )
    };
    let Some(port) = port else {
        eprintln!("{PERMISSION_HELP}");
        return ExitCode::FAILURE;
    };
    let (Some(source), Some(main_loop)) = (
        CFMachPort::new_run_loop_source(None, Some(&port), 0),
        CFRunLoop::main(),
    ) else {
        eprintln!("key-bind: cannot add the event tap to the main run loop");
        return ExitCode::FAILURE;
    };
    // SAFETY: the static is a valid run loop mode provided by the framework.
    main_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    CGEvent::tap_enable(&port, true);
    // SAFETY: `_mtm` proves this is the main thread, and the callback runs on the
    // main run loop only inside `CFRunLoop::run` below, so this write cannot
    // overlap a borrow from the callback.
    unsafe { (*tap).port = Some(port) };
    CFRunLoop::run();
    eprintln!("key-bind: the run loop stopped");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};
    use std::time::{Duration, UNIX_EPOCH};

    const SHIFT: u64 = 0x2_0000;
    const CTRL: u64 = 0x4_0000;
    const ALT: u64 = 0x8_0000;
    const CMD: u64 = 0x10_0000;
    const LCTL: u64 = 0x1;
    const LSHIFT: u64 = 0x2;
    const RSHIFT: u64 = 0x4;
    const LCMD: u64 = 0x8;
    const LALT: u64 = 0x20;
    const RCTL: u64 = 0x2000;
    const FN: u64 = 0x80_0000;
    const NUMPAD: u64 = 0x20_0000;
    const CAPS_LOCK: u64 = 0x1_0000;
    const NON_COALESCED: u64 = 0x100;

    fn combo(s: &str) -> Combo {
        s.parse().unwrap()
    }

    #[test]
    fn reads_generic_modifier_masks() {
        assert_eq!(modifiers_from_flags(NON_COALESCED), Modifiers::NONE);
        assert_eq!(
            modifiers_from_flags(CTRL | RCTL | SHIFT | LSHIFT | NON_COALESCED),
            combo("ctrl+shift+a").mods
        );
        assert_eq!(
            modifiers_from_flags(CMD | ALT | CAPS_LOCK),
            combo("cmd+opt+a").mods
        );
    }

    #[test]
    fn ignores_fn_and_numeric_pad_bits() {
        assert_eq!(modifiers_from_flags(FN | NUMPAD | CTRL), Modifiers::CTRL);
    }

    #[test]
    fn output_replaces_modifiers_and_keeps_other_bits() {
        let original = CTRL | RCTL | CAPS_LOCK | NON_COALESCED;
        assert_eq!(
            output_flags(original, combo("backspace")),
            CAPS_LOCK | NON_COALESCED
        );
        assert_eq!(
            output_flags(SHIFT | RSHIFT | NON_COALESCED, combo("cmd+shift+tab")),
            CMD | LCMD | SHIFT | LSHIFT | NON_COALESCED
        );
        assert_eq!(
            output_flags(NON_COALESCED, combo("ctrl+opt+k")),
            CTRL | LCTL | ALT | LALT | NON_COALESCED
        );
    }

    #[test]
    fn arrow_target_gets_fn_and_numeric_pad() {
        assert_eq!(
            output_flags(CTRL | LCTL | NON_COALESCED, combo("shift+left")),
            SHIFT | LSHIFT | FN | NUMPAD | NON_COALESCED
        );
    }

    #[test]
    fn function_and_navigation_targets_get_fn_only() {
        for target in [
            "f5",
            "home",
            "end",
            "page_up",
            "page_down",
            "forward_delete",
        ] {
            assert_eq!(
                output_flags(NON_COALESCED, combo(target)),
                FN | NON_COALESCED,
                "{target}"
            );
        }
    }

    #[test]
    fn plain_target_drops_the_source_keys_fn_bits() {
        assert_eq!(
            output_flags(FN | NUMPAD | NON_COALESCED, combo("escape")),
            NON_COALESCED
        );
    }

    const USER_DATA: i64 = 0x6b72_6532;
    const JIS: i64 = 42;
    const TIMESTAMP: u64 = 1_234_567;

    // CoreGraphics attaches a character to a new key event only after the main
    // thread has created one, and libtest runs no test on the main thread.
    #[used]
    #[unsafe(link_section = "__DATA,__mod_init_func")]
    static CREATE_A_KEY_EVENT_ON_THE_MAIN_THREAD: extern "C" fn() = {
        extern "C" fn create() {
            let _ = CGEvent::new_keyboard_event(None, 0, true);
        }
        create
    };

    fn key_event(key: &str, down: bool, flags: u64) -> CFRetained<CGEvent> {
        let event = CGEvent::new_keyboard_event(None, combo(key).key.raw(), down).unwrap();
        CGEvent::set_flags(Some(&event), CGEventFlags(flags));
        CGEvent::set_integer_value_field(
            Some(&event),
            CGEventField::EventSourceUserData,
            USER_DATA,
        );
        CGEvent::set_integer_value_field(
            Some(&event),
            CGEventField::KeyboardEventKeyboardType,
            JIS,
        );
        CGEvent::set_timestamp(Some(&event), TIMESTAMP);
        event
    }

    fn repeat_event(key: &str, flags: u64) -> CFRetained<CGEvent> {
        let event = key_event(key, true, flags);
        CGEvent::set_integer_value_field(Some(&event), CGEventField::KeyboardEventAutorepeat, 1);
        event
    }

    fn read(event: &CGEvent) -> (CGEventType, KeyCode, u64) {
        (
            CGEvent::r#type(Some(event)),
            keycode(event),
            CGEvent::flags(Some(event)).0,
        )
    }

    fn copied_fields(event: &CGEvent) -> (i64, i64, i64, u64) {
        let field = |field| CGEvent::integer_value_field(Some(event), field);
        (
            field(CGEventField::KeyboardEventAutorepeat),
            field(CGEventField::KeyboardEventKeyboardType),
            field(CGEventField::EventSourceUserData),
            CGEvent::timestamp(Some(event)),
        )
    }

    fn typed(event: &CGEvent) -> String {
        let mut text = [0; 4];
        let mut len = 0;
        // SAFETY: both pointers are valid, and the buffer holds the length passed.
        unsafe {
            CGEvent::keyboard_get_unicode_string(
                Some(event),
                text.len() as _,
                &mut len,
                text.as_mut_ptr(),
            );
        }
        String::from_utf16(&text[..len as usize]).unwrap()
    }

    fn tap(rules: &str, config_path: PathBuf) -> Tap {
        Tap {
            remapper: Remapper::new(config::parse(rules).unwrap()),
            config_path,
            config_modified: None,
            port: None,
            place_requests: mpsc::channel().0,
        }
    }

    fn replaced(outcome: Outcome) -> CFRetained<CGEvent> {
        match outcome {
            Outcome::Replace(sent) => sent,
            Outcome::Pass => panic!("the event passed through"),
            Outcome::Drop => panic!("the event was dropped"),
        }
    }

    fn no_config() -> PathBuf {
        PathBuf::from("/nonexistent/key-bind/config.toml")
    }

    fn press(tap: &mut Tap, key: &str) -> KeyCode {
        let down = key_event(key, true, NON_COALESCED);
        let outcome = tap.handle(CGEventType::KeyDown, &down);
        tap.handle(CGEventType::KeyUp, &key_event(key, false, NON_COALESCED));
        match outcome {
            Outcome::Replace(sent) => keycode(&sent),
            Outcome::Pass | Outcome::Drop => keycode(&down),
        }
    }

    #[test]
    fn handle_sends_a_new_event_for_a_remapped_key() {
        let mut tap = tap("[[rules]]\nfrom = \"ctrl+h\"\nto = \"up\"\n", no_config());
        let up = combo("up").key;
        let shift_up = SHIFT | LSHIFT | FN | NUMPAD | NON_COALESCED;

        let down = key_event("h", true, CTRL | LCTL | SHIFT | RSHIFT | NON_COALESCED);
        let sent = replaced(tap.handle(CGEventType::KeyDown, &down));
        assert_eq!(read(&sent), (CGEventType::KeyDown, up, shift_up));
        assert_eq!(copied_fields(&sent), (0, JIS, USER_DATA, TIMESTAMP));

        let repeat = repeat_event("h", SHIFT | RSHIFT | NON_COALESCED);
        let sent = replaced(tap.handle(CGEventType::KeyDown, &repeat));
        assert_eq!(read(&sent), (CGEventType::KeyDown, up, shift_up));
        assert_eq!(copied_fields(&sent), (1, JIS, USER_DATA, TIMESTAMP));

        let release = key_event("h", false, NON_COALESCED);
        let sent = replaced(tap.handle(CGEventType::KeyUp, &release));
        assert_eq!(read(&sent), (CGEventType::KeyUp, up, shift_up));
        assert_eq!(copied_fields(&sent), (0, JIS, USER_DATA, TIMESTAMP));

        let other = key_event("g", true, CTRL | LCTL);
        assert!(matches!(
            tap.handle(CGEventType::KeyDown, &other),
            Outcome::Pass
        ));
    }

    #[test]
    fn a_remapped_key_types_the_target_keys_character() {
        let mut tap = tap("[[rules]]\nfrom = \"escape\"\nto = \"tab\"\n", no_config());
        let escape = key_event("escape", true, CMD | LCMD | NON_COALESCED);
        let sent = replaced(tap.handle(CGEventType::KeyDown, &escape));
        assert_eq!(typed(&sent), "\t");
    }

    #[test]
    fn a_remapped_key_is_translated_for_the_original_keyboard_type() {
        let mut tap = tap("[[rules]]\nfrom = \"escape\"\nto = \"yen\"\n", no_config());
        let sent = replaced(tap.handle(
            CGEventType::KeyDown,
            &key_event("escape", true, NON_COALESCED),
        ));
        assert_ne!(typed(&sent), "", "the JIS-only yen key typed nothing");
    }

    #[test]
    fn handle_passes_autorepeat_through_when_the_first_key_down_passed_through() {
        let rules = "[[rules]]\nfrom = \"ctrl+h\"\nto = \"backspace\"\n";
        let mut tap = tap(rules, no_config());

        let down = key_event("h", true, NON_COALESCED);
        assert!(matches!(
            tap.handle(CGEventType::KeyDown, &down),
            Outcome::Pass
        ));

        let repeat = repeat_event("h", CTRL | LCTL | NON_COALESCED);
        assert!(matches!(
            tap.handle(CGEventType::KeyDown, &repeat),
            Outcome::Pass
        ));

        let up = key_event("h", false, CTRL | LCTL | NON_COALESCED);
        assert!(matches!(tap.handle(CGEventType::KeyUp, &up), Outcome::Pass));
    }

    #[test]
    fn handle_drops_every_event_of_a_key_that_places_a_window() {
        let mut tap = tap(
            "[[rules]]\nfrom = \"opt+left\"\nplace = \"left\"\n",
            no_config(),
        );
        let opt = ALT | LALT | FN | NUMPAD | NON_COALESCED;

        let down = key_event("left", true, opt);
        assert!(matches!(
            tap.handle(CGEventType::KeyDown, &down),
            Outcome::Drop
        ));
        let repeat = repeat_event("left", NON_COALESCED);
        assert!(matches!(
            tap.handle(CGEventType::KeyDown, &repeat),
            Outcome::Drop
        ));
        let up = key_event("left", false, NON_COALESCED);
        assert!(matches!(tap.handle(CGEventType::KeyUp, &up), Outcome::Drop));

        let word = key_event("left", true, opt | SHIFT | LSHIFT);
        assert!(matches!(
            tap.handle(CGEventType::KeyDown, &word),
            Outcome::Pass
        ));
    }

    #[test]
    fn handle_reloads_a_changed_config_and_keeps_rules_on_error() {
        let dir = std::env::temp_dir().join(format!("key-bind-reload-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let write = |text: &str, secs: u64| {
            fs::write(&path, text).unwrap();
            let file = File::options().write(true).open(&path).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
                .unwrap();
        };
        let mut tap = tap("", path.clone());

        write("[[rules]]\nfrom = \"escape\"\nto = \"tab\"\n", 1_000);
        assert_eq!(press(&mut tap, "escape"), combo("tab").key);

        write("[[rules]]\nfrom = \"escape\"\nto = \"tabb\"\n", 2_000);
        assert_eq!(press(&mut tap, "escape"), combo("tab").key);

        write("[[rules]]\nfrom = \"escape\"\nto = \"left\"\n", 3_000);
        assert_eq!(press(&mut tap, "escape"), combo("left").key);

        fs::remove_file(&path).unwrap();
        assert_eq!(press(&mut tap, "escape"), combo("left").key);

        fs::remove_dir_all(&dir).unwrap();
    }
}
