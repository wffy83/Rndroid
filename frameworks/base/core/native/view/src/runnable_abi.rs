// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View.post Runnable and its enclosing View loan.
use native_application_abi::Reference;
use native_handler_runtime::CallbackToken;
use std::{ffi::c_void, marker::PhantomData};

/// The original Looper-local Runnable borrowed for synchronous queue admission.
#[repr(C)]
pub struct Runnable<'scope> {
    pub(super) instance: Reference,
    pub(super) enclosing: *const super::object_abi::Weak,
    pub(super) callback_token: u64,
    pub(super) run: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    pub(super) class_name: *const u16,
    pub(super) class_name_length: usize,
    _source: PhantomData<&'scope super::object_abi::Weak>,
}

impl<'scope> Runnable<'scope> {
    /// Issues the original owner-local callback for View.post.
    ///
    /// # Safety
    /// The instance is the original Looper's allocation paired with run and token.
    /// The actual enclosing View or independently retained source keeps the
    /// callback code and its payload live through eventual callback and release.
    #[inline]
    pub unsafe fn from_owner(
        instance: Reference,
        enclosing: Option<&'scope super::object_abi::Weak>,
        token: CallbackToken,
        run: unsafe extern "C" fn(*const c_void) -> *mut c_void,
        class_name: &'scope [u16],
    ) -> Self {
        Self {
            instance,
            enclosing: enclosing.map_or(std::ptr::null(), std::ptr::from_ref),
            callback_token: token.as_raw(),
            run,
            class_name: if class_name.is_empty() { std::ptr::null() } else { class_name.as_ptr() },
            class_name_length: class_name.len(),
            _source: PhantomData,
        }
    }
}
