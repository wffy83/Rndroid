// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! The original View.mKeyedTags SparseArray owns each tag's Object reference.
use crate::native_handler_runtime_owner::OwnerLocalValue;
use crate::native_view::{object_owner::check_ui_owner, sdk::receiver, View};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, LooperError};
use native_utf16::EncodeUtf16 as _;
use std::{ffi::c_void, sync::Arc};

/// Owns the same tag until replacement, clear or View retirement.
pub(super) enum Entry {
    /// Core Boolean constants have process lifetime and can follow a View handoff.
    Boolean(SharedReference),
    /// APP objects retain and retire on their issuing Looper.
    Local(OwnerLocalValue<Reference>),
}

impl Entry {
    fn new(object: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        let boolean = [true, false].into_iter().map(crate::native_boolean::value_of)
            .find(|constant| constant.same_allocation(object));
        if let Some(boolean) = boolean {
            // The original Core constants have resident retain/release operations.
            return Ok(Arc::new(Self::Boolean(unsafe { SharedReference::from_owned(boolean) })));
        }
        let object = OwnerLocalValue::bind(object.clone(), None)
            .map_err(|_| CallbackFailure::new(LooperError::WrongThread))?;
        Ok(Arc::new(Self::Local(object)))
    }

    fn get(&self) -> Result<Reference, CallbackFailure> {
        match self {
            Self::Boolean(value) => Ok(value.as_reference().clone()),
            Self::Local(value) => value.with(Reference::clone).map_err(CallbackFailure::new),
        }
    }
}

impl View {
    fn store_keyed_tag(&self, key: i32, value: Option<Arc<Entry>>) -> Result<(), CallbackFailure> {
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Even storing null initializes the original sparse array.
            if fields.keyed_tags.is_none() {
                fields.keyed_tags = Some(crate::native_sparse_array::SparseArray::try_with_capacity(2)?);
            }
            fields.keyed_tags.as_mut().expect("mKeyedTags initialized").put_nullable(key, value)?
        };
        drop(old);
        Ok(())
    }
}

fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The View and optional Object are valid borrowed SDK leases for this call.
// API: M:android.view.View#setTag(int,Object)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_keyed_tag(
    view: *const Reference, key: i32, object: *const Reference,
) -> *mut c_void {
    finish((|| {
        let view = unsafe { receiver(view) }?;
        if (key as u32) >> 24 < 2 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"The key must be an application-specific resource id.".to_utf16_vec())));
        }
        check_ui_owner(view.view())?;
        let value = unsafe { object.as_ref() }.map(Entry::new).transpose()?;
        view.view().store_keyed_tag(key, value)
    })())
}

/// # Safety
/// Borrows a valid View SDK lease. Both output slots are writable, and an Object
/// is written only on successful presence.
// API: M:android.view.View#getTag(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_keyed_tag(
    view: *const Reference, key: i32, present: *mut bool, output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let view = unsafe { receiver(view) }?;
        check_ui_owner(view.view())?;
        let value = {
            let fields = view.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.keyed_tags.as_ref().and_then(|values| values.get(key))
        };
        let object = value.map(|entry| entry.get()).transpose()?;
        unsafe {
            present.write(object.is_some());
            if let Some(object) = object {
                output.write(object);
            }
        }
        Ok(())
    })())
}
