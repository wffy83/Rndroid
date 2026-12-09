// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/RemoteAction.java
// Copyright (C) 2016 The Android Open Source Project

//! Stateless RemoteAction constructor projection; original fields remain in Framework.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_remote_action_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_icon_sdk;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Borrowed selected original plain String value, including nullable/empty distinctions.
#[repr(C)]
pub struct Text {
    /// Live UTF-16 backing.
    pub units: *const u16,
    /// Original code-unit count.
    pub len: usize,
    /// False is a null CharSequence, not an empty String.
    pub present: bool,
}
impl Text {
    fn borrowed(value: Option<&[u16]>) -> Self {
        Self {
            units: value.map_or(std::ptr::null(), |value| value.as_ptr()),
            len: value.map_or(0, <[u16]>::len),
            present: value.is_some(),
        }
    }
}
extern "C" {
    fn native_remote_action_sdk_new(
        icon: *const Reference,
        title: Text,
        description: Text,
        intent: *const Reference,
        output: *mut Reference,
    ) -> *mut c_void;
}
/// SAME original RemoteAction, not an APP copy of Icon/PendingIntent/action state.
#[derive(Clone)]
pub struct RemoteAction {
    _object: native_application_abi::SharedReference,
}
impl RemoteAction {
    /// Original non-null check, selected plain String arguments, and enabled/show-icon initial true.
    pub fn new(
        icon: Option<&crate::native_icon_sdk::Icon>,
        title: Option<&[u16]>,
        description: Option<&[u16]>,
        intent: Option<&native_context_sdk::NativePendingIntent>,
    ) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe {
            native_remote_action_sdk_new(
                icon.map_or(std::ptr::null(), |icon| icon.as_reference()),
                Text::borrowed(title),
                Text::borrowed(description),
                intent.map_or(std::ptr::null(), |intent| intent.as_reference()),
                output.as_mut_ptr(),
            )
        };
        if failure.is_null() {
            Ok(Self {
                _object: unsafe { native_application_abi::SharedReference::from_owned(output.assume_init()) },
            })
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
