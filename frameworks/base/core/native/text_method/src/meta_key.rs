// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original MetaKeyKeyListener's shared span state. Layout and key/movement
//! consumers use these SAME four original NoCopySpan marker allocations.
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{NoCopySpan, Span, Spannable, Text, TextRange};
use once_cell::sync::Lazy;

/// Original KeyEvent.META_SHIFT_ON.
pub const SHIFT: i32 = 1;
/// Original KeyEvent.META_ALT_ON.
pub const ALT: i32 = 2;
/// Original KeyEvent.META_SYM_ON.
pub const SYM: i32 = 4;
/// Original hidden KeyEvent.META_SELECTING.
pub const SELECTING: i32 = 0x800;
const PRESSED: i32 = 0x0100_0011;
const RELEASED: i32 = 0x0200_0011;
const USED: i32 = 0x0300_0011;
const LOCKED: i32 = 0x0400_0011;
static CAP_MARKER: Lazy<Span> = Lazy::new(|| Span::new(NoCopySpan::new()));
static ALT_MARKER: Lazy<Span> = Lazy::new(|| Span::new(NoCopySpan::new()));
static SYM_MARKER: Lazy<Span> = Lazy::new(|| Span::new(NoCopySpan::new()));
static SELECTING_MARKER: Lazy<Span> = Lazy::new(|| Span::new(NoCopySpan::new()));

fn marker(meta: i32) -> Option<&'static Span> {
    match meta { SHIFT => Some(&CAP_MARKER), ALT => Some(&ALT_MARKER),
        SYM => Some(&SYM_MARKER), SELECTING => Some(&SELECTING_MARKER), _ => None }
}
fn active(text: Option<&dyn Text>, marker: &Span, on: i32, locked: i32) -> Result<i32, CallbackFailure> {
    let spanned = match text.and_then(Text::spanned) { Some(spanned) => spanned, None => return Ok(0) };
    let flag = spanned.span_flags(marker)?;
    Ok(if flag == LOCKED { locked } else if flag != 0 { on } else { 0 })
}
/// Original getMetaState(CharSequence,int); null/non-Spanned is inactive,
/// unknown meta values do not invoke any source getter.
pub fn get_meta_state(text: Option<&dyn Text>, meta: i32) -> Result<i32, CallbackFailure> {
    match marker(meta) { Some(marker) => active(text, marker, 1, 2), None => Ok(0) }
}
/// Original four getActive calls and bitwise combination, with live reads.
pub fn get_meta_states(text: Option<&dyn Text>) -> Result<i32, CallbackFailure> {
    Ok(active(text, &CAP_MARKER, SHIFT, 0x100)? | active(text, &ALT_MARKER, ALT, 0x200)?
        | active(text, &SYM_MARKER, SYM, 0x400)? | active(text, &SELECTING_MARKER, SELECTING, SELECTING)?)
}
/// Original marker reference equality, not equivalent flags or native pointers.
pub fn is_meta_tracker(what: &Span) -> bool {
    [&*CAP_MARKER, &*ALT_MARKER, &*SYM_MARKER, &*SELECTING_MARKER].iter()
        .any(|marker| what.same_object(marker))
}
/// Original selecting-only reference equality.
pub fn is_selecting_meta_tracker(what: &Span) -> bool { what.same_object(&SELECTING_MARKER) }
fn set(content: &dyn Spannable, what: &Span, flags: i32) -> Result<(), CallbackFailure> {
    content.set_span(what.clone(), TextRange { start: 0, end: 0 }, flags)
}
fn remove(content: &dyn Spannable, what: &Span) -> Result<(), CallbackFailure> { content.remove_span(what, 0) }
fn required(content: Option<&dyn Spannable>) -> Result<&dyn Spannable, CallbackFailure> {
    content.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
/// Original sequential removal; an earlier watcher failure leaves its prefix.
pub fn reset_meta_state(content: Option<&dyn Spannable>) -> Result<(), CallbackFailure> {
    let content = required(content)?;
    remove(content, &CAP_MARKER)?; remove(content, &ALT_MARKER)?;
    remove(content, &SYM_MARKER)?; remove(content, &SELECTING_MARKER)
}
/// Original PRESSED→USED and RELEASED→removed update, in CAP/ALT/SYM order.
pub fn adjust_after_keypress(content: Option<&dyn Spannable>) -> Result<(), CallbackFailure> {
    let content = required(content)?;
    for marker in [&*CAP_MARKER, &*ALT_MARKER, &*SYM_MARKER] {
        match content.span_flags(marker)? {
            PRESSED => set(content, marker, USED)?, RELEASED => remove(content, marker)?, _ => (),
        }
    }
    Ok(())
}
/// Original locked-only reset, including the selecting marker.
pub fn reset_locked(content: Option<&dyn Spannable>) -> Result<(), CallbackFailure> {
    let content = required(content)?;
    for marker in [&*CAP_MARKER, &*ALT_MARKER, &*SYM_MARKER, &*SELECTING_MARKER] {
        if content.span_flags(marker)? == LOCKED { remove(content, marker)?; }
    }
    Ok(())
}
/// Original hidden startSelecting; View is unused in the original body.
pub fn start_selecting(content: Option<&dyn Spannable>) -> Result<(), CallbackFailure> { set(required(content)?, &SELECTING_MARKER, PRESSED) }
/// Original hidden stopSelecting does not collapse Selection endpoints.
pub fn stop_selecting(content: Option<&dyn Spannable>) -> Result<(), CallbackFailure> { remove(required(content)?, &SELECTING_MARKER) }
/// Original explicit-state clear does not read flags or reject unknown bits.
pub fn clear_meta_key_state(content: Option<&dyn Spannable>, states: i32) -> Result<(), CallbackFailure> {
    // No unconditional dereference: states==0 is a valid empty body with null.
    for (bit, marker) in [(SHIFT, &*CAP_MARKER), (ALT, &*ALT_MARKER), (SYM, &*SYM_MARKER), (SELECTING, &*SELECTING_MARKER)] {
        if states & bit != 0 { remove(required(content)?, marker)?; }
    }
    Ok(())
}
fn key_marker(code: i32) -> Option<&'static Span> {
    match code { 59 | 60 => Some(&CAP_MARKER), 57 | 58 | 78 => Some(&ALT_MARKER), 63 => Some(&SYM_MARKER), _ => None }
}
/// Original key-down span transitions. Its View/KeyEvent arguments are unused;
/// unknown key codes return false without dereferencing a null content.
pub fn on_key_down(content: Option<&dyn Spannable>, code: i32) -> Result<bool, CallbackFailure> {
    let marker = match key_marker(code) { Some(marker) => marker, None => return Ok(false) };
    let content = required(content)?;
    match content.span_flags(marker)? {
        PRESSED | USED => (), RELEASED => set(content, marker, LOCKED)?,
        LOCKED => remove(content, marker)?, _ => set(content, marker, PRESSED)?,
    }
    Ok(true)
}
/// Original key-up transition. The original event's key-character-map getter
/// is evaluated AFTER the live span-flags read, only for a recognized key.
/// The borrowed callback is a parameter fold, not another event/state owner.
pub fn on_key_up(content: Option<&dyn Spannable>, code: i32,
    modifier_behavior: &mut dyn FnMut() -> Result<i32, CallbackFailure>) -> Result<bool, CallbackFailure> {
    let marker = match key_marker(code) { Some(marker) => marker, None => return Ok(false) };
    let content = required(content)?;
    let state = content.span_flags(marker)?;
    if modifier_behavior()? == 1 {
        if state == USED { remove(content, marker)?; }
        else if state == PRESSED { set(content, marker, RELEASED)?; }
    } else { remove(content, marker)?; }
    Ok(true)
}
