// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/KeyEvent.java
// Copyright (C) 2006 The Android Open Source Project

//! Original KeyEvent.DispatcherState fields and algorithms.
//! The current View/Dialog consumers supply process-unique object tokens. The
//! target is compared but never dereferenced or called: tracking no longer adds
//! passive ownership of that object. Actual dispatch owns its receiver to RETURN.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::{CallbackFailure, ObjectToken};
use std::sync::Mutex;

struct Fields {
    down_key_code: i32,
    down_target: Option<ObjectToken>,
    active_long_presses: crate::native_sparse_int_array::SparseIntArray,
}
/// Same original per-AttachInfo tracking state. Independent consumers retain
/// this allocation with Arc; no publisher, support graph or target subscription.
pub struct DispatcherState(Mutex<Fields>);
impl Default for DispatcherState { fn default() -> Self { Self::new() } }
impl DispatcherState {
    /// Creates the original empty key/target/long-press fields.
    pub fn new() -> Self {
        Self(Mutex::new(Fields { down_key_code: 0, down_target: None,
            active_long_presses: crate::native_sparse_int_array::SparseIntArray::new() }))
    }
    /// Original reset(): key, target, then clear the same SparseIntArray.
    pub fn reset(&self) {
        let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.down_key_code = 0;
        fields.down_target = None;
        fields.active_long_presses.clear();
    }
    /// Original reset(Object), including null identity. Keep long-press history.
    /// Tokens come from the actual object's shared issuer, never its address or hash.
    pub fn reset_for_target(&self, target: Option<ObjectToken>) {
        let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.down_target == target {
            fields.down_key_code = 0;
            fields.down_target = None;
        }
    }
    /// Validate ACTION_DOWN before either original field assignment.
    /// Current callers use their stable View/Dialog token, not a finite Binder
    /// address token; no callback is ever recovered from this stored identity.
    pub fn start_tracking(&self, event: &super::KeyEvent, target: Option<ObjectToken>)
        -> Result<(), CallbackFailure> {
        if event.action() != 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Can only start tracking on a down event".to_utf16_vec())));
        }
        let key_code = event.key_code();
        let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.down_key_code = key_code;
        fields.down_target = target;
        Ok(())
    }
    /// Original key-code comparison, independent of target identity.
    pub fn is_tracking(&self, event: &super::KeyEvent) -> bool {
        let key_code = event.key_code();
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).down_key_code == key_code
    }
    /// Original put(key, 1), including partial array allocation on failure.
    pub fn performed_long_press(&self, event: &super::KeyEvent) -> Result<(), CallbackFailure> {
        let key_code = event.key_code();
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .active_long_presses.put(key_code, 1)
    }
    /// Original flags/removal/tracking/reset order; no storage guard crosses a callback.
    pub fn handle_up_event(&self, event: &super::KeyEvent) -> Result<(), CallbackFailure> {
        let key_code = event.key_code();
        let index = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .active_long_presses.index_of_key(key_code);
        if index >= 0 {
            event.add_flags(0x20 | 0x100);
            self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .active_long_presses.remove_at(index)?;
        }
        let tracking = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).down_key_code == key_code;
        if tracking {
            event.add_flags(0x200);
            let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.down_key_code = 0;
            fields.down_target = None;
        }
        Ok(())
    }
}
