//! Keeps the Mac and its display awake while a video is playing, with an IOKit
//! power assertion (what QuickTime does).

use gpui_kit::{App, Global};
use std::ffi::{CString, c_char, c_void};

#[derive(Default)]
struct IdleState {
    playing: bool,
    /// The power assertion held while a video plays.
    assertion: Option<u32>,
}

/// App-global playback inhibition state.
#[derive(Default)]
pub struct IdleInhibit(IdleState);
impl Global for IdleInhibit {}

fn state(cx: &mut App) -> &mut IdleState {
    &mut cx.default_global::<IdleInhibit>().0
}

/// Called by the player whenever its "should stay awake" state changes.
pub fn set_playing(cx: &mut App, playing: bool) {
    let s = state(cx);
    if s.playing == playing {
        return;
    }
    s.playing = playing;
    apply(s);
}

/// Explicit release, used when the app is about to quit.
pub fn release(cx: &mut App) {
    let s = state(cx);
    s.playing = false;
    apply(s);
}

fn apply(s: &mut IdleState) {
    match (s.playing, s.assertion) {
        (true, None) => s.assertion = prevent_display_sleep("Stream Tube is playing a video"),
        (false, Some(id)) => {
            // SAFETY: `id` came from IOPMAssertionCreateWithName
            unsafe { IOPMAssertionRelease(id) };
            s.assertion = None;
        }
        _ => {}
    }
}

type CFStringRef = *const c_void;
const UTF8: u32 = 0x0800_0100;
const LEVEL_ON: u32 = 255;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, encoding: u32) -> CFStringRef;
    fn CFRelease(r: *const c_void);
}
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(kind: CFStringRef, level: u32, name: CFStringRef, id: *mut u32) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
}

fn prevent_display_sleep(reason: &str) -> Option<u32> {
    let cf = |s: &str| {
        let c = CString::new(s).ok()?;
        // SAFETY: a valid NUL-terminated string; released below
        let r = unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) };
        (!r.is_null()).then_some(r)
    };
    let (kind, name) = (cf("PreventUserIdleDisplaySleep")?, cf(reason)?);
    let mut id = 0u32;
    // SAFETY: both strings are live CFStrings and `id` is a valid out pointer
    let status = unsafe { IOPMAssertionCreateWithName(kind, LEVEL_ON, name, &mut id) };
    unsafe {
        CFRelease(kind);
        CFRelease(name);
    }
    (status == 0).then_some(id)
}
