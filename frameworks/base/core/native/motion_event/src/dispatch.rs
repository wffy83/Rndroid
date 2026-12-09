// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/MotionEvent.java
// Copyright (C) 2007 The Android Open Source Project

//! MotionEvent operations used by the original View/ViewGroup dispatch chain.
//! Pointer selection/action policy stays in this Rust owner; coordinates,
//! history storage and transforms use the same AOSP native MotionEvent.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
extern "C" {
    fn native_motion_event_initialize_single(destination: *mut c_void, down: i64, time: i64,
        action: i32, x: f32, y: f32, pressure: f32, size: f32, meta: i32,
        x_precision: f32, y_precision: f32, device: i32, edges: i32, source: i32, display: i32) -> *mut c_void;
    fn native_motion_event_subset_sample(destination: *mut c_void, source: *const c_void,
        indices: *const i32, count: usize, action: i32, sample: i32) -> *mut c_void;
    fn native_motion_event_transform(event: *mut c_void, matrix: *const f32);
    fn native_motion_event_apply_transform(event: *mut c_void, matrix: *const f32);
    fn native_motion_event_surface_rotation(event: *const c_void) -> i32;
    fn native_motion_event_axis(event: *const c_void, axis: i32, index: i32, history: i32,
        output: *mut f32, exception: unsafe extern "C" fn(*const c_char) -> *mut c_void) -> *mut c_void;
    fn native_motion_event_find_pointer(event: *const c_void, id: i32) -> i32;
}
impl MotionEvent {
    /// Original six-argument obtain; ViewGroup uses this for cancellation.
    pub fn obtain_single(down: i64, time: i64, action: i32, x: f32, y: f32, meta: i32) -> Arc<Self> {
        Self::obtain_single_full(down, time, action, x, y, 1.0, 1.0, meta, 1.0, 1.0, 0, 0, 2, 0)
    }
    /// Original single-pointer obtain overload, including Java's wrapping
    /// millisecond-to-nanosecond conversion and default pointer id/tool type.
    #[allow(clippy::too_many_arguments)]
    pub fn obtain_single_full(down: i64, time: i64, action: i32, x: f32, y: f32,
        pressure: f32, size: f32, meta: i32, x_precision: f32, y_precision: f32,
        device: i32, edges: i32, source: i32, display: i32) -> Arc<Self> {
        let event = Self::obtain();
        let mut native = event.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = native.as_ref().map_or(std::ptr::null_mut(), |value| value.0.as_ptr());
        let raw = unsafe { native_motion_event_initialize_single(old, down.wrapping_mul(1_000_000),
            time.wrapping_mul(1_000_000), action, x, y, pressure, size, meta,
            x_precision, y_precision, device, edges, source, display) };
        if native.is_none() { *native = Some(NativeMotion(NonNull::new(raw).expect("native initialize allocation"))); }
        drop(native);
        event.update_cursor_position();
        event
    }
    pub(super) fn update_cursor_position(&self) {
        self.with_native(|raw| unsafe { Self::update_cursor_native(raw); });
    }
    // The caller exclusively borrows this same native allocation. These
    // constructor-controlled indices cannot call the exception callback.
    unsafe fn update_cursor_native(raw: *mut c_void) {
        let mut read = std::mem::MaybeUninit::uninit();
        native_motion_event_readout(raw, read.as_mut_ptr());
        let read = read.assume_init();
        let (x, y) = if read.source == 0x2002 {
            let mut x = 0.0; let mut y = 0.0;
            for index in 0..read.pointer_count {
                let mut point = std::mem::MaybeUninit::uninit();
                let failure = native_motion_event_point(raw, index, HISTORY_CURRENT, point.as_mut_ptr(), index_exception);
                assert!(failure.is_null(), "original cursor pointer count");
                let point = point.assume_init(); x += point.x; y += point.y;
            }
            (x / read.pointer_count as f32, y / read.pointer_count as f32)
        } else { (f32::NAN, f32::NAN) };
        native_motion_event_set_cursor(raw, x, y);
    }
    /// Original pointer-id bit set, including Java shift masking.
    pub fn pointer_id_bits(&self) -> i32 {
        let mut bits = 0i32;
        for index in 0..self.pointer_count() {
            bits |= 1i32.wrapping_shl(self.point(index).expect("original pointer count").id as u32);
        }
        bits
    }
    /// Original split: same recycler, selected pointer order, action rewrite
    /// and every history sample. Empty selection is the original argument error.
    pub fn split(&self, id_bits: i32) -> Result<Arc<Self>, CallbackFailure> {
        let event = Self::obtain();
        let old = self.readout();
        let mut indices = Vec::new();
        indices.try_reserve_exact(old.pointer_count as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let mut action_index = None;
        for index in 0..old.pointer_count {
            let id = self.point(index)?.id;
            if id_bits & 1i32.wrapping_shl(id as u32) != 0 {
                if index == (old.action & 0xff00) >> 8 { action_index = Some(indices.len() as i32); }
                indices.push(index);
            }
        }
        if indices.is_empty() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"idBits did not match any ids in the event".to_utf16_vec())));
        }
        let action = match old.action & 0xff {
            masked @ (5 | 6) => match action_index {
                None => 2,
                Some(_) if indices.len() == 1 => if masked == 5 { 0 } else if old.flags & 0x20 == 0 { 1 } else { 3 },
                Some(index) => masked | (index << 8),
            },
            _ => old.action,
        };
        // Both allocations belong to this owner. No callback runs under these
        // locks; deterministic ordering matches the existing copy operation.
        let initialize = |source: &Option<NativeMotion>, destination: &mut Option<NativeMotion>| {
            let source = source.as_ref().expect("split source allocation").0.as_ptr();
            for sample in 0..=old.history_size {
                let raw = unsafe { native_motion_event_subset_sample(
                    destination.as_ref().map_or(std::ptr::null_mut(), |value| value.0.as_ptr()),
                    source, indices.as_ptr(), indices.len(), action, sample) };
                if destination.is_none() { *destination = Some(NativeMotion(NonNull::new(raw).expect("native subset allocation"))); }
                if sample == 0 { unsafe { Self::update_cursor_native(raw); } }
            }
        };
        // Recycling an event while still using it is outside the API contract;
        // still avoid taking its nonrecursive mutex twice on that misuse path.
        if std::ptr::eq(self, event.as_ref()) {
            let copy = self.copy_event();
            let source = copy.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut destination = event.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            initialize(&source, &mut destination);
        } else if (self as *const Self as usize) < Arc::as_ptr(&event) as usize {
            let source = self.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut destination = event.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            initialize(&source, &mut destination);
        } else {
            let mut destination = event.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let source = self.native.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            initialize(&source, &mut destination);
        }
        // initialize updates the cursor only for the first sample, BEFORE
        // subsequent nativeAddBatch calls. The first-sample branch above preserves that point.
        Ok(event)
    }
    /// Same AOSP native transform; the matrix is a snapshot of the actual Matrix.
    pub fn transform(&self, matrix: &[f32; 9]) {
        self.with_native(|raw| unsafe { native_motion_event_transform(raw, matrix.as_ptr()); });
    }
    /// Original applyTransform mutates the actual samples through libinput.
    pub fn apply_transform(&self, matrix: &[f32; 9]) {
        self.with_native(|raw| unsafe { native_motion_event_apply_transform(raw, matrix.as_ptr()); });
    }
    /// Original rotation extracted from this event's current input-surface transform.
    pub fn surface_rotation(&self) -> i32 {
        self.with_native(|raw| unsafe { native_motion_event_surface_rotation(raw) })
    }
    /// Original setLocation, using the current first pointer before offsetting.
    pub fn set_location(&self, x: f32, y: f32) -> Result<(), CallbackFailure> {
        let point = self.point(0)?;
        self.offset_location(x - point.x, y - point.y);
        Ok(())
    }
    /// Original cursor-aware dispatch X; preserve the original NaN comparison.
    pub fn x_dispatch_location(&self, index: i32) -> Result<f32, CallbackFailure> {
        let read = self.readout();
        // Java cursor != NaN is always true, including when cursor itself is NaN.
        if read.source & 0x2002 == 0x2002 { return Ok(read.cursor_x); }
        Ok(self.point(index)?.x)
    }
    /// Original cursor-aware dispatch Y.
    pub fn y_dispatch_location(&self, index: i32) -> Result<f32, CallbackFailure> {
        let read = self.readout();
        if read.source & 0x2002 == 0x2002 { return Ok(read.cursor_y); }
        Ok(self.point(index)?.y)
    }
    /// Original accessibility-routing flag, separate from window obscuration.
    pub fn is_target_accessibility_focus(&self) -> bool { self.flags() & 0x4000_0000 != 0 }
    /// Mutates only the original accessibility-routing flag.
    pub fn set_target_accessibility_focus(&self, target: bool) {
        let flags = self.flags();
        self.with_native(|raw| unsafe { native_motion_event_set_flags(raw,
            if target { flags | 0x4000_0000 } else { flags & !0x4000_0000 }); });
    }
    /// Original checked current axis read, including arbitrary supported axes.
    pub fn axis_value(&self, axis: i32, index: i32) -> Result<f32, CallbackFailure> {
        self.with_native(|raw| unsafe {
            let mut output = 0.0;
            let failure = native_motion_event_axis(raw, axis, index, HISTORY_CURRENT, &mut output, index_exception);
            if failure.is_null() { Ok(output) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        })
    }
    /// Original pointer-index lookup returns -1 for a missing id.
    pub fn find_pointer_index(&self, id: i32) -> i32 {
        self.with_native(|raw| unsafe { native_motion_event_find_pointer(raw, id) })
    }
}

#[path = "sdk.rs"]
mod sdk;
#[path = "raw_sdk.rs"]
mod raw_sdk;
