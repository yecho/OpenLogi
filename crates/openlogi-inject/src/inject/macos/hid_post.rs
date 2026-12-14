//! HID-kernel-level key posting, the way Logi Options+ synthesises keys.
//!
//! `CGEventPost` injects at the window-server level, and some games — Dota 2's
//! Source 2 / Vulkan renderer among them — read raw HID reports instead and
//! silently discard window-server synthetic events. Logi Options+ sidesteps
//! this by posting through the deprecated-but-exported IOKit function
//! `IOHIDPostEvent` on a connection to the `IOHIDSystem` service, which lands
//! the key at the HID kernel level, indistinguishable from a physical
//! keyboard. (In the Logi agent this is wrapped in a private ObjC class
//! `IOHIDSystemUtils`; the class is only a veneer over this one call.)
//!
//! The path is gated behind `OPENLOGI_KEY_BACKEND`:
//! - `hid`     — always post via `IOHIDPostEvent`.
//! - `cgevent` — never; keep the `CGEventPost` path.
//! - unset/`auto` — post via `IOHIDPostEvent` when it is available and the
//!   process holds Accessibility permission, else fall back to `CGEventPost`.

use core_graphics::event::CGEventFlags;
use objc2_core_foundation::{CFDictionary, CFRetained};

use objc2_io_kit::{
    IOHIDRequestAccess, IOHIDRequestType, IOObjectRelease, IOServiceGetMatchingService,
    IOServiceMatching, IOServiceOpen, NXEventData, NXEventData_key, kIOMainPortDefault,
    kNXEventDataVersion,
};

// `IOHIDPostEvent` is deprecated since macOS 11, but it is the one posting
// path that raw-HID readers (Dota 2's Source 2 among them) see, and it is
// exactly what Logi Options+ calls — see `post_key_edge`.
#[expect(
    deprecated,
    reason = "IOHIDPostEvent is the raw-HID path games require"
)]
use objc2_io_kit::IOHIDPostEvent;

/// `NX_KEYDOWN` / `NX_KEYUP`, the event types `IOHIDPostEvent` wants for a
/// key edge (`<IOKit/hidsystem/IOLLEvent.h>`).
const NX_KEYDOWN: u32 = 10;
const NX_KEYUP: u32 = 11;

/// `kIOHIDPostHIDManagerEvent` — the option Logi Options+ passes so the event
/// is treated as a real HID-manager event rather than a plain post.
const KIOHID_POST_HID_MANAGER_EVENT: u32 = 0x0000_0008;

/// `kIOReturnSuccess`, which shares its value with `KERN_SUCCESS`.
const SUCCESS: i32 = 0;

/// The left modifiers a chord can hold, in press order, with the virtual
/// keycode each posts as. Mirrors `symbolic_hotkey::MODIFIER_KEYS`.
const MODIFIERS: [(CGEventFlags, u16); 4] = [
    (CGEventFlags::CGEventFlagCommand, 0x37),
    (CGEventFlags::CGEventFlagControl, 0x3b),
    (CGEventFlags::CGEventFlagShift, 0x38),
    (CGEventFlags::CGEventFlagAlternate, 0x3a),
];

/// The cached connection to `IOHIDSystem`, opened on first use. `None` once a
/// failed attempt has latched the backend off for the process lifetime.
static CONNECT: std::sync::OnceLock<Option<objc2_io_kit::io_connect_t>> =
    std::sync::OnceLock::new();

/// Whether the HID-post backend is enabled by configuration. `OPENLOGI_KEY_BACKEND`
/// reads `hid` (force on), `cgevent` (force off), anything else as `auto`.
fn enabled() -> bool {
    match std::env::var("OPENLOGI_KEY_BACKEND").ok().as_deref() {
        Some("cgevent") => false,
        Some("hid") => true,
        _ => auto_enabled(),
    }
}

/// The `auto` policy: use `IOHIDPostEvent` only when the process may post HID
/// events (Accessibility granted). `IOHIDRequestAccess` prompts once and
/// reports the standing grant, so this doubles as the TCC probe.
fn auto_enabled() -> bool {
    // The binding wraps the raw extern in a safe fn: it takes the request
    // type by value and triggers the TCC prompt on first use.
    IOHIDRequestAccess(IOHIDRequestType::PostEvent)
}

/// Post a press and release of `vk` with the modifiers in `flags`, as one
/// chord: each modifier down, the key down and up, then each modifier up.
/// `true` when every edge was posted via `IOHIDPostEvent`; `false` when the
/// backend is off or any edge failed, so the caller falls back to the
/// virtual keyboard / `CGEventPost` path.
pub(super) fn tap(vk: u16, flags: CGEventFlags) -> bool {
    if !enabled() {
        return false;
    }
    let modifiers: Vec<(u16, bool)> = MODIFIERS
        .iter()
        .filter(|(flag, _)| flags.contains(*flag))
        .map(|&(_, key)| (key, true))
        .collect();
    let mut ok = true;
    for &(key, _) in &modifiers {
        ok &= post_key_edge(key, true);
    }
    ok &= post_key_edge(vk, true);
    ok &= post_key_edge(vk, false);
    for &(key, _) in modifiers.iter().rev() {
        ok &= post_key_edge(key, false);
    }
    ok
}

/// Post one key edge (`vk` is the macOS virtual keycode) at the HID kernel
/// level. `true` when the event was posted; `false` when the backend is off,
/// unavailable, or the post failed — the caller then falls back to
/// `CGEventPost`.
///
/// `IOHIDPostEvent` is deprecated since macOS 11, but it is the one posting
/// path that raw-HID readers (Dota 2's Source 2 among them) see, and it is
/// exactly what Logi Options+ calls — see the module docs.
#[expect(
    deprecated,
    reason = "IOHIDPostEvent is the raw-HID path games require"
)]
pub(super) fn post_key_edge(vk: u16, down: bool) -> bool {
    if !enabled() {
        return false;
    }
    let Some(connect) = connection() else {
        return false;
    };
    // A zeroed NXEventData with only keyCode set, as Logi Options+ posts it:
    // no character set, no repeat, no elastic/pressure fields.
    let data = NXEventData {
        key: NXEventData_key {
            origCharSet: 0,
            repeat: 0,
            charSet: 0,
            charCode: 0,
            keyCode: vk,
            origCharCode: 0,
            reserved1: 0,
            keyboardType: 0,
            reserved2: 0,
            reserved3: 0,
            reserved4: 0,
            reserved5: [0; 4],
        },
    };
    let event_type = if down { NX_KEYDOWN } else { NX_KEYUP };
    // SAFETY: `connect` is a live `IOHIDSystem` connection held for the
    // process lifetime, and `data` outlives the call. The location is unused
    // for key events, so the origin is fine.
    let rc = unsafe {
        IOHIDPostEvent(
            connect,
            event_type,
            objc2_io_kit::IOGPoint { x: 0, y: 0 },
            &raw const data,
            kNXEventDataVersion,
            0,
            KIOHID_POST_HID_MANAGER_EVENT,
        )
    };
    if rc != SUCCESS {
        tracing::warn!(vk, down, rc, "IOHIDPostEvent failed");
        return false;
    }
    true
}

/// Open (once) and return the cached `IOHIDSystem` connection, mirroring the
/// Logi agent's `get_event_driver`: match the service, take the first hit,
/// open client connection type 1. `None` when no service matches or the
/// connection fails; the result is latched so a failure is not retried.
fn connection() -> Option<objc2_io_kit::io_connect_t> {
    *CONNECT.get_or_init(open_connection)
}

fn open_connection() -> Option<objc2_io_kit::io_connect_t> {
    // SAFETY: `IOServiceMatching` returns a retained dictionary the call
    // below consumes; `c"IOHIDSystem"` is a valid NUL-terminated name.
    let Some(matching) = (unsafe { IOServiceMatching(c"IOHIDSystem".as_ptr()) }) else {
        tracing::warn!("IOServiceMatching(IOHIDSystem) returned no dictionary");
        return None;
    };
    // The lookup consumes one reference to the dictionary — which this
    // binding spells by taking it *by value* — so handing it over is its
    // last use. A mutable dictionary is a dictionary; only the reference
    // kind differs, and the call takes no further references.
    let matching = CFRetained::<CFDictionary>::from(&*matching);
    // SAFETY: `IOServiceGetMatchingService` consumes that reference and
    // returns the first matching service, or `0` when none matched.
    let service = unsafe { IOServiceGetMatchingService(kIOMainPortDefault, Some(matching)) };
    if service == 0 {
        tracing::warn!("no IOHIDSystem service matched");
        return None;
    }
    let mut connect: objc2_io_kit::io_connect_t = 0;
    // SAFETY: `mach_task_self()` is this process's task port, and `connect` is
    // a live local the call fills in on success. Connection type 1 is the
    // client type the Logi agent uses for `IOHIDSystem`.
    let rc = unsafe { IOServiceOpen(service, mach_task_self(), 1, &raw mut connect) };
    // The service reference is ours to release once the connection is open
    // (or the attempt has failed); the binding wraps the raw call in a safe fn.
    IOObjectRelease(service);
    if rc != SUCCESS || connect == 0 {
        tracing::warn!(rc, "IOServiceOpen(IOHIDSystem) failed");
        return None;
    }
    tracing::debug!("IOHIDSystem connection opened for HID-level key posting");
    Some(connect)
}

/// This process's Mach task port, for `IOServiceOpen`.
#[expect(
    unsafe_code,
    reason = "mach_task_self is a bare extern static read, as in Logi's get_event_driver"
)]
fn mach_task_self() -> libc::c_uint {
    // SAFETY: `mach_task_self` returns this process's own task port, which is
    // always valid for the calling process and cannot fail here.
    unsafe { mach2::traps::mach_task_self() }
}
