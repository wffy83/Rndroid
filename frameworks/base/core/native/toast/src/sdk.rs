// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Toast.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless Toast API constructor. All Toast/TN/Presenter state stays in Frame.
use native_application_abi::{Reference, SharedReference};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
use std::ffi::c_void;
/// Original Toast, not a reconstructed text/view or APP-owned notification engine.
#[derive(Clone)]
pub struct Toast(SharedReference);
/// Owns the same resident Toast data. Its enclosing component owns the UI
/// Context; an independent API Toast captures that Context separately.
#[derive(Clone)]
pub struct ToastMember {
    _object: SharedReference,
}

/// Same Toast constructor result with its outward lease and inward-field publication value.
pub struct ToastResult {
    /// Original outward API result, retained through field admission or final release.
    pub toast: Toast,
    /// Same actual data for storage in the original owning component.
    pub member: ToastMember,
}
impl Toast {
    /// Original makeText on the same actual View/Activity Context, not a
    /// ContextImpl cast or getApplicationContext substitution.
    pub fn make_text_resource_with_context(
        context: &ConstructorContext,
        id: u32,
        duration: i32,
    ) -> Result<ToastResult, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut member = std::mem::MaybeUninit::uninit();
        let failure = unsafe {
            native_toast_sdk_make_text_resource_with_context_v2(
                context,
                id,
                duration,
                output.as_mut_ptr(),
                member.as_mut_ptr(),
            )
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(unsafe {
            ToastResult {
                toast: Self(SharedReference::from_owned(output.assume_init())),
                member: ToastMember {
                    _object: SharedReference::from_owned(member.assume_init()),
                },
            }
        })
    }
    /// Original Toast.makeText(Context,resource,duration) constructor expression.
    pub fn make_text_resource(context: Option<&Context>, id: u32, duration: i32,
    ) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_toast_sdk_make_text_resource(
            context.map_or(std::ptr::null(), |value| value.as_abi().object.as_reference()), id, duration, output.as_mut_ptr(),
            ) };
        if failure.is_null() { Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) })) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Same object reference; no UI/show implementation is inferred from construction.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
extern "C" {
    fn native_toast_sdk_make_text_resource(context: *const Reference, id: u32, duration: i32, output: *mut Reference,
    ) -> *mut c_void;
    fn native_toast_sdk_make_text_resource_with_context_v2(
        context: *const ConstructorContext,
        id: u32,
        duration: i32,
        output: *mut Reference,
        member: *mut Reference,
    ) -> *mut c_void;
}
