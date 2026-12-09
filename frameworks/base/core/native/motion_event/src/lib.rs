// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/MotionEvent.java
// Copyright (C) 2007 The Android Open Source Project

//! Original MotionEvent superclass/recycler state around the retained mature
//! native MotionEvent. Transport copies include every pointer and history sample.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_sdk;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod dispatch;
#[cfg(target_os = "android")]
mod parcel;
use native_handler_runtime::CallbackFailure;
use crate::native_input_event::{InputEvent, InputEventKind, InputEventReference, InputEventState};
use std::{any::Any, ffi::{c_char, c_void, CStr}, ptr::NonNull, sync::{Arc, Mutex}};

static RECYCLER: Mutex<Vec<Arc<MotionEvent>>> = Mutex::new(Vec::new());
const HISTORY_CURRENT: i32 = i32::MIN;
#[repr(C)]
struct Readout {
    id: i32, device_id: i32, source: i32, display_id: i32, action: i32,
    flags: i32, edge_flags: i32, meta_state: i32, button_state: i32,
    action_button: i32, classification: i32, pointer_count: i32, history_size: i32,
    down_time: i64, event_time: i64, touch: bool, cursor_x: f32, cursor_y: f32,
}
/// One original pointer sample read from the same native MotionEvent.
#[repr(C)]
pub struct MotionPoint {
    /// Original pointer identifier.
    pub id: i32,
    /// Original tool type.
    pub tool_type: i32,
    /// Transformed X coordinate.
    pub x: f32,
    /// Transformed Y coordinate.
    pub y: f32,
    /// Raw X coordinate.
    pub raw_x: f32,
    /// Raw Y coordinate.
    pub raw_y: f32,
}
struct NativeMotion(NonNull<c_void>);
// This is only an opaque owned C++ allocation. Every read/mutation is private
// and protected by MotionEvent.native; no main-local Rust/APP value lives here.
unsafe impl Send for NativeMotion {}
impl Drop for NativeMotion { fn drop(&mut self) {
    unsafe { native_motion_event_release(self.0.as_ptr()); }
} }
/// The original MotionEvent superclass state and retained native event allocation.
pub struct MotionEvent { base: InputEventState, native: Mutex<Option<NativeMotion>> }
extern "C" {
    fn native_motion_event_copy(destination: *mut c_void, source: *const c_void, history: bool) -> *mut c_void;
    fn native_motion_event_release(event: *mut c_void);
    fn native_motion_event_readout(event: *const c_void, output: *mut Readout);
    fn native_motion_event_point(event: *const c_void, index: i32, history: i32, output: *mut MotionPoint,
        exception: unsafe extern "C" fn(*const c_char) -> *mut c_void) -> *mut c_void;
    fn native_motion_event_set_source(event: *mut c_void, source: i32);
    fn native_motion_event_set_display(event: *mut c_void, display: i32);
    fn native_motion_event_set_action(event: *mut c_void, action: i32);
    fn native_motion_event_set_flags(event: *mut c_void, flags: i32);
    fn native_motion_event_set_buttons(event: *mut c_void, buttons: i32);
    fn native_motion_event_scale(event: *mut c_void, scale: f32);
    fn native_motion_event_offset(event: *mut c_void, x: f32, y: f32);
    fn native_motion_event_set_cursor(event: *mut c_void, x: f32, y: f32);
}
impl MotionEvent {
    fn obtain() -> Arc<Self> {
        let old = RECYCLER.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop();
        match old { Some(event) => { event.base.prepare_for_reuse(); event },
            None => Arc::new(Self { base: InputEventState::new(), native: Mutex::new(None) }) }
    }
    /// # Safety
    /// event is the live native InputConsumer MotionEvent for this callback.
    /// It is copied into this class's own native allocation before returning.
    pub unsafe fn from_native(event: *const c_void) -> Arc<Self> {
        let obtained = Self::obtain();
        let mut field = obtained.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = field.as_ref().map_or(std::ptr::null_mut(), |native| native.0.as_ptr());
        let raw = native_motion_event_copy(old, event, true);
        if field.is_none() { *field = Some(NativeMotion(NonNull::new(raw).expect("native copy allocation"))); }
        drop(field);
        obtained
    }
    fn with_native<T>(&self, read: impl FnOnce(*mut c_void) -> T) -> T {
        let field = self.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        read(field.as_ref().expect("published MotionEvent has its native allocation").0.as_ptr())
    }
    /// Same original native allocation, for PointerEventDispatcher's existing
    /// synchronous read-only listener view. This does not copy the event.
    ///
    /// # Safety
    /// The caller retains this actual event throughout the borrow and ensures
    /// it is not mutated, recycled/reused, or exposed through another mutable
    /// alias until the listener call returns. In particular, finishInputEvent
    /// runs only after the view has gone out of scope. The short native-field
    /// guard is released before invoking arbitrary listener code.
    pub unsafe fn borrowed_native_for_dispatch(&self) -> *const c_void {
        self.with_native(|raw| raw.cast_const())
    }
    /// Read the same native allocation while its storage is locked.
    /// # Safety
    /// Only synchronous native readers without callbacks/reentry may run here;
    /// the pointer must not escape. Used by the original VelocityTracker reader.
    pub unsafe fn with_native_for_read<R>(&self, read: impl FnOnce(*const c_void) -> R) -> R {
        self.with_native(|raw| read(raw.cast_const()))
    }

    /// Supplies a snapshot of the complete original motion to synchronous input injection.
    /// The original short storage lock is released before InputDispatcher may wait.
    ///
    /// # Safety
    /// The consumer must only borrow the native pointer for the duration of the call.
    pub unsafe fn with_native_for_injection<R>(&self, inject: impl FnOnce(*const c_void) -> R) -> R {
        let native = self.with_native(|raw| native_motion_event_copy(std::ptr::null_mut(), raw, true));
        let snapshot = NativeMotion(NonNull::new(native).expect("native MotionEvent copy"));
        inject(snapshot.0.as_ptr())
    }
    fn readout(&self) -> Readout { self.with_native(|raw| unsafe {
        let mut out = std::mem::MaybeUninit::uninit(); native_motion_event_readout(raw, out.as_mut_ptr());
        out.assume_init()
    }) }
    /// Returns the original action including its pointer-index bits.
    pub fn action(&self) -> i32 { self.readout().action }
    /// Returns the original action with pointer-index bits masked out.
    pub fn action_masked(&self) -> i32 { self.action() & 0xff }
    /// Returns the original action pointer index.
    pub fn action_index(&self) -> i32 { (self.action() & 0xff00) >> 8 }
    /// Changes this same native event's action.
    pub fn set_action(&self, action: i32) { self.with_native(|raw| unsafe { native_motion_event_set_action(raw, action); }); }
    /// Returns the original button-state bit field.
    pub fn button_state(&self) -> i32 { self.readout().button_state }
    /// Modifier state reported with this same event by InputReader.
    pub fn meta_state(&self) -> i32 { self.readout().meta_state }
    /// Changes this same native event's button-state bits.
    pub fn set_button_state(&self, buttons: i32) { self.with_native(|raw| unsafe { native_motion_event_set_buttons(raw, buttons); }); }
    /// Returns the original motion flag bits.
    pub fn flags(&self) -> i32 { self.readout().flags }
    pub(crate) fn hover_exit_pending(&self) -> bool { self.flags() & 4 != 0 }
    pub(crate) fn set_hover_exit_pending(&self, pending: bool) {
        let flags = self.flags();
        self.with_native(|raw| unsafe {
            native_motion_event_set_flags(raw, if pending { flags | 4 } else { flags & !4 });
        });
    }
    pub(crate) fn history_size(&self) -> i32 { self.readout().history_size }
    /// Original edge flag bits on this same event.
    pub fn edge_flags(&self) -> i32 { self.readout().edge_flags }
    /// Original getActionButton.
    pub fn action_button(&self) -> i32 { self.readout().action_button }
    /// Original getClassification.
    pub fn classification(&self) -> i32 { self.readout().classification }
    /// Original millisecond down time, distinct from the native nanoseconds.
    pub fn down_time(&self) -> i64 { self.readout().down_time / 1_000_000 }
    /// Original millisecond event time.
    pub fn event_time(&self) -> i64 { self.readout().event_time / 1_000_000 }
    /// Returns the original number of pointers.
    pub fn pointer_count(&self) -> i32 { self.readout().pointer_count }
    /// Uses the original native MotionEvent touch-event classification.
    pub fn is_touch_event(&self) -> bool { self.readout().touch }
    /// Original isStylusPointer tests the source and the current action pointer.
    pub fn is_stylus_pointer(&self) -> Result<bool, CallbackFailure> {
        let index = self.action_index();
        Ok(self.source() & 0x4002 == 0x4002 && matches!(self.point(index)?.tool_type, 2 | 4))
    }
    /// Original hover-enter, hover-move and hover-exit classification.
    pub fn is_hover_event(&self) -> bool { matches!(self.action_masked(), 9 | 7 | 10) }
    /// Reads the current pointer sample, preserving the original index exception.
    pub fn point(&self, index: i32) -> Result<MotionPoint, CallbackFailure> {
        self.point_at(index, HISTORY_CURRENT)
    }
    /// Reads a historical pointer sample with the original index checks.
    pub fn historical_point(&self, index: i32, history: i32) -> Result<MotionPoint, CallbackFailure> {
        self.point_at(index, history)
    }
    fn point_at(&self, index: i32, history: i32) -> Result<MotionPoint, CallbackFailure> {
        self.with_native(|raw| unsafe {
            let mut output = std::mem::MaybeUninit::uninit();
            let failure = native_motion_event_point(raw, index, history, output.as_mut_ptr(), index_exception);
            if failure.is_null() { Ok(output.assume_init()) }
            else { Err(CallbackFailure::from_owned_handle(failure)) }
        })
    }
    /// Applies the original native scaling operation unless the scale is exactly one.
    pub fn scale(&self, scale: f32) {
        if scale != 1.0 { self.with_native(|raw| unsafe { native_motion_event_scale(raw, scale); }); }
    }
    /// Applies the original native location offset unless both components are zero.
    pub fn offset_location(&self, x: f32, y: f32) {
        if x != 0.0 || y != 0.0 { self.with_native(|raw| unsafe { native_motion_event_offset(raw, x, y); }); }
    }
    /// Original obtainNoHistory: same class recycler and native copy, excluding
    /// history only for this overload. Ordinary InputEvent.copy keeps history.
    pub fn obtain_no_history(&self) -> Arc<Self> { self.copy_event_with_history(false) }
    /// Original obtain(MotionEvent), including all history samples.
    pub fn copy_event(&self) -> Arc<Self> { self.copy_event_with_history(true) }
    fn copy_event_with_history(&self, history: bool) -> Arc<Self> {
        let destination = Self::obtain();
        // Both native allocations are exclusively borrowed. Deterministic lock
        // order is a Native memory-safety detail; no virtual/APP callback occurs.
        // A (misused) already-recycled source may be the same original allocation.
        if std::ptr::eq(self, destination.as_ref()) {
            self.with_native(|raw| unsafe { native_motion_event_copy(raw, raw, history); });
        } else {
            let copy = |source: &Option<NativeMotion>, target: &mut Option<NativeMotion>| unsafe {
                let raw = native_motion_event_copy(target.as_ref().map_or(std::ptr::null_mut(), |n| n.0.as_ptr()),
                    source.as_ref().expect("copy source native allocation").0.as_ptr(), history);
                if target.is_none() { *target = Some(NativeMotion(NonNull::new(raw).expect("native copy allocation"))); }
            };
            if (self as *const Self as usize) < Arc::as_ptr(&destination) as usize {
                let source = self.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut target = destination.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                copy(&source, &mut target);
            } else {
                let mut target = destination.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let source = self.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                copy(&source, &mut target);
            }
        }
        destination
    }
    /// Formats the original MotionEvent diagnostic using all current pointer samples.
    pub fn to_string_utf16(&self) -> Vec<u16> {
        let r = self.readout();
        let mut text = format!("MotionEvent {{ action={}, actionButton={}", action_to_string(r.action),
            buttons_to_string(r.action_button));
        for i in 0..r.pointer_count {
            // All indices derive from this same immutable call frame. The getter
            // is still the original checked getter, not a default coordinate.
            let p = self.point(i).expect("MotionEvent.toString pointer count");
            let tool = match p.tool_type { 0 => "TOOL_TYPE_UNKNOWN".into(), 1 => "TOOL_TYPE_FINGER".into(),
                2 => "TOOL_TYPE_STYLUS".into(), 3 => "TOOL_TYPE_MOUSE".into(),
                4 => "TOOL_TYPE_ERASER".into(), value => value.to_string() };
            text.push_str(&format!(", id[{i}]={}, x[{i}]={}, y[{i}]={}, toolType[{i}]={tool}",
                p.id, native_float_sdk::to_string(p.x), native_float_sdk::to_string(p.y)));
        }
        let classification = match r.classification { 0 => "NONE", 1 => "AMBIGUOUS_GESTURE",
            2 => "DEEP_PRESS", 3 => "TWO_FINGER_SWIPE", 4 => "MULTI_FINGER_SWIPE", _ => "UNKNOWN" };
        text.push_str(&format!(", buttonState={}, classification={classification}, metaState={}, flags=0x{:x}, edgeFlags=0x{:x}, pointerCount={}, historySize={}, eventTime={}, downTime={}, deviceId={}, source=0x{:x}, displayId={}, eventId={} }}",
            buttons_to_string(r.button_state), crate::native_key_event::meta_state_to_string(r.meta_state),
            r.flags as u32, r.edge_flags as u32, r.pointer_count, r.history_size, r.event_time / 1_000_000,
            r.down_time / 1_000_000, r.device_id, r.source as u32, r.display_id, r.id));
        text.to_utf16_vec()
    }
}
impl InputEvent for MotionEvent {
    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> { self }
    fn as_any(&self) -> &dyn Any { self }
    fn kind(&self) -> InputEventKind { InputEventKind::Motion }
    fn sequence_number(&self) -> i32 { self.base.sequence_number() }
    fn id(&self) -> i32 { self.readout().id }
    fn device_id(&self) -> i32 { self.readout().device_id }
    fn source(&self) -> i32 { self.readout().source }
    fn display_id(&self) -> i32 { self.readout().display_id }
    fn event_time_nanos(&self) -> i64 { self.readout().event_time }
    fn set_source(&self, source: i32) {
        if source == self.source() { return; }
        self.with_native(|raw| unsafe { native_motion_event_set_source(raw, source); });
        self.update_cursor_position();
    }
    fn set_display_id(&self, display: i32) { self.with_native(|raw| unsafe { native_motion_event_set_display(raw, display); }); }
    fn cancel(&self) { self.set_action(3); }
    fn is_tainted(&self) -> bool { self.flags() & i32::MIN != 0 }
    fn set_tainted(&self, tainted: bool) {
        let flags = self.flags();
        self.with_native(|raw| unsafe { native_motion_event_set_flags(raw,
            if tainted { flags | i32::MIN } else { flags & i32::MAX }); });
    }
    fn copy(&self) -> InputEventReference { InputEventReference::new(self.copy_event()) }
    fn recycle(self: Arc<Self>) -> Result<(), CallbackFailure> {
        self.base.recycle(|| self.to_string_utf16())?;
        let mut recycler = RECYCLER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if recycler.len() < 10 { recycler.push(self); }
        Ok(())
    }
    fn recycle_if_needed_after_dispatch(self: Arc<Self>) -> Result<(), CallbackFailure> { self.recycle() }
}
// ABI-INTEROP: android_view_MotionEvent_nativeGetAxisValue
unsafe extern "C" fn index_exception(message: *const c_char) -> *mut c_void {
    let text = CStr::from_ptr(message).to_str().expect("original native MotionEvent diagnostic is ASCII")
        .to_utf16_vec();
    native_throwable_sdk::illegal_argument_message(Some(&text)).into_owned_handle()
}
/// Formats the original action name and encoded pointer index.
pub fn action_to_string(action: i32) -> String {
    match action { 0 => "ACTION_DOWN", 1 => "ACTION_UP", 2 => "ACTION_MOVE", 3 => "ACTION_CANCEL",
        4 => "ACTION_OUTSIDE", 7 => "ACTION_HOVER_MOVE", 8 => "ACTION_SCROLL", 9 => "ACTION_HOVER_ENTER",
        10 => "ACTION_HOVER_EXIT", 11 => "ACTION_BUTTON_PRESS", 12 => "ACTION_BUTTON_RELEASE",
        _ => { return match action & 0xff { 5 => format!("ACTION_POINTER_DOWN({})", (action & 0xff00) >> 8),
            6 => format!("ACTION_POINTER_UP({})", (action & 0xff00) >> 8), _ => action.to_string() }; }
    }.into()
}
/// Formats the original button names and unknown bits in bit order.
pub fn buttons_to_string(buttons: i32) -> String {
    if buttons == 0 { return "0".into(); }
    const KNOWN: [&str; 7] = ["BUTTON_PRIMARY", "BUTTON_SECONDARY", "BUTTON_TERTIARY", "BUTTON_BACK",
        "BUTTON_FORWARD", "BUTTON_STYLUS_PRIMARY", "BUTTON_STYLUS_SECONDARY"];
    (0..32).filter_map(|bit| if buttons as u32 & (1u32 << bit) != 0 {
        Some(if bit < 7 { KNOWN[bit].into() } else { format!("0x{:08x}", 1u32 << bit) })
    } else { None }).collect::<Vec<String>>().join("|")
}
