// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/KeyEvent.java
// Copyright (C) 2006 The Android Open Source Project

//! Original KeyEvent fields, fromNative construction and class recycler.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::{CallbackFailure, ObjectToken};
use crate::native_input_event::{InputEvent, InputEventKind, InputEventReference, InputEventState};
use std::{any::Any, ffi::{c_char, c_void, CStr}, sync::{Arc, Mutex}};
mod dispatcher_state;
#[cfg(target_os = "android")]
mod sdk;
#[cfg(target_os = "android")]
mod parcel;
#[cfg(target_os = "android")]
pub use sdk::{callback_reference, key_event_from_reference};
pub use dispatcher_state::DispatcherState;

/// The original KeyEvent.Callback virtual methods on one retained receiver.
/// Required methods remove the obsolete VM missing-interface-method case;
/// actual callback failures remain owned and propagate without string conversion.
pub trait Callback {
    /// Original ACTION_DOWN callback on this same mutable event.
    /// # Safety
    /// Same original callback owner and complete receiver/event/source through RETURN.
    unsafe fn on_key_down(&self, key_code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure>;
    /// Original long-press callback following the State tracking check.
    /// # Safety
    /// Same original callback owner and complete receiver/event/source through RETURN.
    unsafe fn on_key_long_press(&self, key_code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure>;
    /// Original ACTION_UP callback, after State.handleUpEvent mutated flags.
    /// # Safety
    /// Same original callback owner and complete receiver/event/source through RETURN.
    unsafe fn on_key_up(&self, key_code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure>;
    /// Original ACTION_MULTIPLE callback before the single-pair fallback.
    /// # Safety
    /// Same original callback owner and complete receiver/event/source through RETURN.
    unsafe fn on_key_multiple(&self, key_code: i32, count: i32, event: &KeyEvent) -> Result<bool, CallbackFailure>;
}

const MAX_RECYCLED: usize = 10;
static RECYCLER: Mutex<Vec<Arc<KeyEvent>>> = Mutex::new(Vec::new());

#[repr(C)]
#[derive(Clone, Copy)]
struct NativeFields {
    id: i32, device_id: i32, source: i32, display_id: i32,
    hmac: [u8; 32], action: i32, flags: i32, key_code: i32,
    scan_code: i32, meta_state: i32, repeat_count: i32,
    down_time: i64, event_time: i64,
}
struct Fields { native: NativeFields, hmac: Option<Vec<u8>>, characters: Option<Vec<u16>> }
/// The original KeyEvent fields and superclass state, with its class recycler.
pub struct KeyEvent { base: InputEventState, fields: Mutex<Fields> }
extern "C" {
    fn native_key_event_from_native(borrowed: *const c_void, output: *mut NativeFields);
    fn native_key_event_key_code_label(code: i32) -> *const c_char;
    fn native_key_event_next_id() -> i32;
    fn native_key_event_to_native(fields: *const NativeFields) -> *mut c_void;
    fn native_key_event_release_native(event: *mut c_void);
}

/// Owns the native key allocated for KeyEvent's conversion at the inputflinger boundary.
pub struct NativeKeyEvent(std::ptr::NonNull<c_void>);

impl NativeKeyEvent {
    /// Borrows the mature libinput event for a synchronous call.
    pub fn as_ptr(&self) -> *const c_void { self.0.as_ptr() }

    /// Moves the conversion into the native input callback. The caller adopts
    /// the allocation as a single owned libinput KeyEvent.
    pub fn into_owned_native(self) -> *mut c_void {
        std::mem::ManuallyDrop::new(self).0.as_ptr()
    }
}

impl Drop for NativeKeyEvent {
    fn drop(&mut self) { unsafe { native_key_event_release_native(self.0.as_ptr()); } }
}
impl KeyEvent {
    /// Same conversion as android_view_KeyEvent_toNative. The native event is independent of
    /// Framework mutations and held until the synchronous InputDispatcher call returns.
    pub fn to_native(&self) -> NativeKeyEvent {
        let fields = self.native();
        let event = unsafe { native_key_event_to_native(&fields) };
        NativeKeyEvent(std::ptr::NonNull::new(event).expect("native KeyEvent allocation"))
    }
    /// Original ten-argument constructor, not obtain/recycler. Superclass sequence
    /// initialization precedes nativeNextId; TimeUnit conversion saturates and
    /// the original display/HMAC/characters defaults stay INVALID/null/null.
    #[allow(clippy::too_many_arguments)] // Original public KeyEvent constructor shape.
    pub fn new(down_time: i64, event_time: i64, action: i32, code: i32,
        repeat: i32, meta_state: i32, device_id: i32, scan_code: i32, flags: i32,
        source: i32) -> Arc<Self> {
        let base = InputEventState::new();
        let id = unsafe { native_key_event_next_id() };
        let down_time = down_time.saturating_mul(1_000_000);
        let event_time = event_time.saturating_mul(1_000_000);
        Arc::new(Self { base, fields: Mutex::new(Fields {
            native: NativeFields { id, device_id, source, display_id: -1, hmac: [0; 32],
                action, flags, key_code: code, scan_code, meta_state, repeat_count: repeat,
                down_time, event_time },
            hmac: None, characters: None,
        }) })
    }
    fn obtain_fields(native: NativeFields, hmac: Option<Vec<u8>>, characters: Option<Vec<u16>>)
        -> Arc<Self> {
        let recycled = RECYCLER.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop();
        match recycled {
            Some(event) => {
                event.base.prepare_for_reuse();
                let previous = std::mem::replace(&mut *event.fields.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner), Fields { native, hmac, characters });
                drop(previous);
                event
            }
            None => Arc::new(Self { base: InputEventState::new(),
                fields: Mutex::new(Fields { native, hmac, characters }) }),
        }
    }
    /// Obtains a KeyEvent containing every field of the supplied native event.
    ///
    /// # Safety
    /// borrowed is the live native KeyEvent passed by InputConsumer for this
    /// callback only. All original fields/HMAC are copied before it is reused.
    pub unsafe fn from_native(borrowed: *const c_void) -> Arc<Self> {
        let mut fields = std::mem::MaybeUninit::<NativeFields>::uninit();
        native_key_event_from_native(borrowed, fields.as_mut_ptr());
        let native = fields.assume_init();
        Self::obtain_fields(native, Some(native.hmac.to_vec()), None)
    }

    /// Original policy's KeyEvent.obtain for a KeyCharacterMap fallback action.
    pub fn obtain_fallback(&self, key_code: i32, meta_state: i32) -> Arc<Self> {
        let mut fields = self.native();
        fields.id = unsafe { native_key_event_next_id() };
        fields.key_code = key_code;
        fields.meta_state = meta_state;
        fields.flags |= 0x400; // FLAG_FALLBACK
        fields.hmac = [0; 32];
        // Policy reads getDownTime/getEventTime in milliseconds for obtain().
        fields.down_time = fields.down_time / 1_000_000 * 1_000_000;
        fields.event_time = fields.event_time / 1_000_000 * 1_000_000;
        Self::obtain_fields(fields, None, None)
    }
    fn native(&self) -> NativeFields {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native
    }
    /// Original changeFlags copy with its own event ID and replacement flags.
    pub fn change_flags(&self, flags: i32) -> Arc<Self> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut native = fields.native;
        native.id = unsafe { native_key_event_next_id() };
        native.flags = flags;
        Arc::new(Self {
            base: InputEventState::new(),
            fields: Mutex::new(Fields {
                native,
                hmac: fields.hmac.clone(),
                characters: fields.characters.clone(),
            }),
        })
    }
    /// Returns the original key action.
    pub fn action(&self) -> i32 { self.native().action }
    /// Returns the original key code.
    pub fn key_code(&self) -> i32 { self.native().key_code }
    /// Original nullable immutable characters for ACTION_MULTIPLE.
    pub fn characters(&self) -> Option<Vec<u16>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).characters.clone()
    }
    /// Original KeyEvent.isWakeKey, independent of the InputReader policy flags.
    pub fn is_wake_key(&self) -> bool {
        matches!(self.key_code(),
            27 | 82 | 224 | 225 | 265..=267) // CAMERA, MENU, WAKEUP, PAIRING, STEM_1–3
    }
    /// Returns the original repeat count.
    pub fn repeat_count(&self) -> i32 { self.native().repeat_count }
    /// Returns the original key flag bits.
    pub fn flags(&self) -> i32 { self.native().flags }
    /// Returns the original modifier-state bit field.
    pub fn meta_state(&self) -> i32 { self.native().meta_state }
    /// Returns the original key-down timestamp in nanoseconds.
    pub fn down_time_nanos(&self) -> i64 { self.native().down_time }
    /// Sets the original start-tracking flag on this same event.
    pub fn start_tracking(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.flags |= 0x40000000;
    }
    /// Reads whether the original tracking flag is set.
    pub fn is_tracking(&self) -> bool { self.flags() & 0x200 != 0 }
    /// Reads the original cancellation flag.
    pub fn is_canceled(&self) -> bool { self.flags() & 0x20 != 0 }

    /// Original KeyEvent.isSystem, used to exclude system keys from shortcuts.
    pub(crate) fn is_system(&self) -> bool {
        matches!(self.key_code(), 2..=6 | 24..=27 | 79..=80 | 82 | 84..=91 | 126..=127
            | 130 | 164 | 220..=222 | 280..=283 | 305..=307 | 312)
    }
    /// Reads the original long-press flag.
    pub fn is_long_press(&self) -> bool { self.flags() & 0x80 != 0 }
    pub(in crate::native_key_event) fn add_flags(&self, flags: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.flags |= flags;
    }
    /// Dispatches the same event through the original Callback and same optional
    /// tracking state. No event/state storage guard spans a virtual call.
    /// # Safety
    /// The caller retains the receiver, target, State and their actual sources
    /// through callbacks, returned failure readout and final release RETURN.
    pub unsafe fn dispatch<C: Callback + ?Sized>(&self, receiver: &C,
        state: Option<&DispatcherState>, target: Option<ObjectToken>)
        -> Result<bool, CallbackFailure> {
        match self.action() {
            0 => {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.flags &= !0x4000_0000;
                let mut handled = receiver.on_key_down(self.key_code(), self)?;
                if let Some(state) = state {
                    if handled && self.repeat_count() == 0 && self.flags() & 0x4000_0000 != 0 {
                        state.start_tracking(self, target)?;
                    } else if self.is_long_press() && state.is_tracking(self)
                        && receiver.on_key_long_press(self.key_code(), self)? {
                        state.performed_long_press(self)?;
                        handled = true;
                    }
                }
                Ok(handled)
            }
            1 => {
                if let Some(state) = state { state.handle_up_event(self)?; }
                receiver.on_key_up(self.key_code(), self)
            }
            2 => {
                let count = self.repeat_count();
                let code = self.key_code();
                if receiver.on_key_multiple(code, count, self)? { return Ok(true); }
                if code == 0 { return Ok(false); }
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.action = 0;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.repeat_count = 0;
                let handled = receiver.on_key_down(code, self)?;
                if handled {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.action = 1;
                    receiver.on_key_up(code, self)?;
                }
                // Original normal-only restoration: callback failure keeps its
                // already-written action/repeat prefix, with no extra finally.
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.action = 2;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.repeat_count = count;
                Ok(handled)
            }
            _ => Ok(false),
        }
    }
    /// Original KeyEvent.isConfirmKey, including the keypad ENTER key.
    pub fn is_confirm_key(code: i32) -> bool { matches!(code, 23 | 62 | 66 | 160) }
    /// Original modifier key-code classification, excluding locking keys.
    pub fn is_modifier_key(code: i32) -> bool { matches!(code, 57 | 58 | 59 | 60 | 63 | 78 | 113 | 114 | 117 | 118 | 119) }
    /// Original changeAction constructs a new event with a new native ID and
    /// null HMAC/characters. The supplied event and class recycler are untouched.
    pub fn change_action(&self, action: i32) -> Arc<Self> {
        // Delegating constructor arguments precede superclass sequence creation.
        let id = unsafe { native_key_event_next_id() };
        let event_time = self.native().event_time;
        let repeat_count = self.native().repeat_count;
        let base = InputEventState::new();
        let mut native = self.native();
        native.id = id;
        native.event_time = event_time;
        native.action = action;
        native.repeat_count = repeat_count;
        native.hmac = [0; 32];
        Arc::new(Self { base, fields: Mutex::new(Fields { native, hmac: None, characters: None }) })
    }

    /// Original changeTimeRepeat(event, event.getEventTime(), 0).
    pub(crate) fn without_repeat(&self) -> Arc<Self> {
        let id = unsafe { native_key_event_next_id() };
        let base = InputEventState::new();
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut native = fields.native;
        native.id = id;
        native.event_time = native.event_time / 1_000_000 * 1_000_000;
        native.repeat_count = 0;
        native.hmac = [0; 32];
        let characters = fields.characters.clone();
        Arc::new(Self { base, fields: Mutex::new(Fields { native, hmac: None, characters }) })
    }
    /// Original getModifiers, with directional and legacy bits normalized.
    pub fn modifiers(&self) -> i32 {
        Self::normalized_modifiers(self.meta_state())
    }

    /// Original normalized modifier check, excluding lock bits.
    pub fn has_no_modifiers(&self) -> bool {
        self.modifiers() == 0
    }

    fn normalized_modifiers(state: i32) -> i32 {
        Self::normalize_meta_state(state) & 0x0007_70ff
    }

    /// Original KeyEvent.normalizeMetaState, retaining lock bits for KeyCharacterMap.
    pub fn normalize_meta_state(mut state: i32) -> i32 {
        for (basic, directional) in [(1, 0xc0), (2, 0x30), (0x1000, 0x6000), (0x10000, 0x60000)] {
            if state & directional != 0 {
                state |= basic;
            }
        }
        if state & 0x100 != 0 { state |= 0x0010_0000; }
        if state & 0x200 != 0 { state |= 2; }
        if state & 0x400 != 0 { state |= 4; }
        state & 0x0077_70ff
    }
    /// Original metaStateHasModifiers normalization and directional filtering.
    pub fn has_modifiers(&self, modifiers:i32)->Result<bool,CallbackFailure>{
        Self::meta_state_has_modifiers(self.meta_state(), modifiers)
    }

    /// Original static KeyEvent.metaStateHasModifiers.
    pub fn meta_state_has_modifiers(state: i32, modifiers: i32)
        -> Result<bool, CallbackFailure> {
        if modifiers & (0x700000|0xf00)!=0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&"modifiers must not contain META_CAPS_LOCK_ON, META_NUM_LOCK_ON, META_SCROLL_LOCK_ON, META_CAP_LOCKED, META_ALT_LOCKED, META_SYM_LOCKED, or META_SELECTING".to_utf16_vec())));
        }
        let mut state = Self::normalized_modifiers(state);
        for (basic,left,right) in [(1,0x40,0x80),(2,0x10,0x20),(0x1000,0x2000,0x4000),(0x10000,0x20000,0x40000)] {
            if modifiers&basic!=0{
                if modifiers&(left|right)!=0 {
                    return Err(native_throwable_sdk::illegal_argument_message(Some(&format!("modifiers must not contain {} combined with {} or {}",meta_state_to_string(basic),meta_state_to_string(left),meta_state_to_string(right)).to_utf16_vec())));
                }
                state &= !(left|right);
            }else if modifiers&(left|right)!=0{state &= !basic;}
        }
        Ok(state==modifiers)
    }
    /// Formats the original KeyEvent diagnostic without losing UTF-16 characters.
    pub fn to_string_utf16(&self) -> Vec<u16> {
        let (n, characters) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.native, fields.characters.clone())
        };
        let action = match n.action { 0 => "ACTION_DOWN".into(), 1 => "ACTION_UP".into(),
            2 => "ACTION_MULTIPLE".into(), value => value.to_string() };
        let label = unsafe { native_key_event_key_code_label(n.key_code) };
        let key = if label.is_null() { n.key_code.to_string() }
            else { format!("KEYCODE_{}", unsafe { CStr::from_ptr(label) }.to_str()
                .expect("original KeyEvent labels are ASCII")) };
        let mut result = format!("KeyEvent {{ action={action}, keyCode={key}, scanCode={}",
            n.scan_code).to_utf16_vec();
        if let Some(chars) = characters {
            result.extend(", characters=\"".encode_utf16()); result.extend(chars); result.push(b'"' as u16);
        }
        result.extend(format!(", metaState={}, flags=0x{:x}, repeatCount={}, eventTime={}, downTime={}, deviceId={}, source=0x{:x}, displayId={} }}",
            meta_state_to_string(n.meta_state), n.flags as u32, n.repeat_count, n.event_time,
            n.down_time, n.device_id, n.source as u32, n.display_id).encode_utf16());
        result
    }
}
impl InputEvent for KeyEvent {
    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> { self }
    fn as_any(&self) -> &dyn Any { self }
    fn kind(&self) -> InputEventKind { InputEventKind::Key }
    fn sequence_number(&self) -> i32 { self.base.sequence_number() }
    fn id(&self) -> i32 { self.native().id }
    fn device_id(&self) -> i32 { self.native().device_id }
    fn source(&self) -> i32 { self.native().source }
    fn display_id(&self) -> i32 { self.native().display_id }
    fn event_time_nanos(&self) -> i64 { self.native().event_time }
    fn set_source(&self, source: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.source = source;
    }
    fn set_display_id(&self, display_id: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.display_id = display_id;
    }
    fn cancel(&self) { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).native.flags |= 0x20; }
    fn is_tainted(&self) -> bool { self.flags() & i32::MIN != 0 }
    fn set_tainted(&self, tainted: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.native.flags = if tainted { fields.native.flags | i32::MIN }
            else { fields.native.flags & i32::MAX };
    }
    fn copy(&self) -> InputEventReference {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (native, hmac, characters) = (fields.native, fields.hmac.clone(), fields.characters.clone());
        drop(fields);
        InputEventReference::new(Self::obtain_fields(native, hmac, characters))
    }
    fn recycle(self: Arc<Self>) -> Result<(), CallbackFailure> {
        self.base.recycle(|| self.to_string_utf16())?;
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).characters.take();
        drop(old);
        let mut recycler = RECYCLER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if recycler.len() < MAX_RECYCLED { recycler.push(self); }
        Ok(())
    }
    fn recycle_if_needed_after_dispatch(self: Arc<Self>) -> Result<(), CallbackFailure> {
        Ok(()) // Original KeyEvent is not recycled after dispatch to an APP.
    }
}

/// Formats the original modifier names and unknown bits in bit order.
pub fn meta_state_to_string(state: i32) -> String {
    if state == 0 { return "0".into(); }
    const NAMES: [&str; 32] = [
        "META_SHIFT_ON", "META_ALT_ON", "META_SYM_ON", "META_FUNCTION_ON",
        "META_ALT_LEFT_ON", "META_ALT_RIGHT_ON", "META_SHIFT_LEFT_ON", "META_SHIFT_RIGHT_ON",
        "META_CAP_LOCKED", "META_ALT_LOCKED", "META_SYM_LOCKED", "0x00000800",
        "META_CTRL_ON", "META_CTRL_LEFT_ON", "META_CTRL_RIGHT_ON", "0x00008000",
        "META_META_ON", "META_META_LEFT_ON", "META_META_RIGHT_ON", "0x00080000",
        "META_CAPS_LOCK_ON", "META_NUM_LOCK_ON", "META_SCROLL_LOCK_ON", "0x00800000",
        "0x01000000", "0x02000000", "0x04000000", "0x08000000",
        "0x10000000", "0x20000000", "0x40000000", "0x80000000",
    ];
    NAMES.iter().enumerate().filter_map(|(bit, name)|
        if state as u32 & (1u32 << bit) != 0 { Some(*name) } else { None })
        .collect::<Vec<_>>().join("|")
}
