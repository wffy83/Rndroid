// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! AttachInfo.mScrollContainers: one ordered list of actual View allocations.
//! Root owns the list; AttachInfo has a weak back edge so View -> AttachInfo
//! cannot retain the View through this list. Reads never expand field support.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_view::{View, ViewBinding};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// The original shared AttachInfo list, retained by its owning ViewRootImpl.
#[derive(Default)]
pub struct AttachInfoScrollContainers {
    views: Mutex<Vec<ViewBinding>>,
}

impl AttachInfoScrollContainers {
    /// Original ArrayList.add at View's registration point; caller owns its flags.
    pub fn add(&self, target: ViewBinding) -> Result<(), CallbackFailure> {
        let mut views = self.views.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if views.try_reserve(1).is_err() {
            drop(views);
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        views.push(target);
        Ok(())
    }

    /// Original first matching removal. Retire the actual value outside storage locks.
    pub fn remove(&self, target: &Arc<View>) {
        let retired = {
            let mut views = self.views.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            views.iter().position(|value| Arc::ptr_eq(value.inherited_view(), target))
                .map(|index| views.remove(index))
        };
        drop(retired);
    }

    /// Original size read before Root's loop; not a snapshot of the element array.
    pub fn size(&self) -> usize {
        self.views.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }

    /// Select the current element and keep that same allocation through the caller.
    /// A later mutation does not change this selected value. Bounds follow ArrayList.get.
    pub fn get(&self, index: usize) -> Result<ViewBinding, CallbackFailure> {
        let (value, length) = {
            let views = self.views.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (views.get(index).cloned(), views.len())
        };
        value.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("Index {index} out of bounds for length {length}").to_utf16_vec())))
    }
}
