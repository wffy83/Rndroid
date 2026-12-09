// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/KeyguardManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless reference to a Context-cached, shared-owner KeyguardManager.
#![allow(missing_docs)]
mod abi;
use native_application_abi::{Reference, SharedReference};
use native_context_abi::StatusRef;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
#[derive(Debug)]
pub enum Error { Missing(&'static str), Binder(binder::Status), Original(CallbackFailure) }
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Missing(name) => write!(f, "No service published for: {name}"),
            Self::Binder(error) => write!(f, "{error}"), Self::Original(error) => write!(f, "{error}") }
    }
}
impl std::error::Error for Error {}
#[derive(Clone)]
pub struct KeyguardManager { _owner: SharedReference }
extern "C" { fn native_keyguard_manager_new(context: *const Reference, complete: abi::Complete, output: *mut c_void); }
impl KeyguardManager {
    pub fn as_reference(&self) -> &Reference { self._owner.as_reference() }
    pub fn new(context: &Reference) -> Result<Self, Error> {
        unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef, failure: *mut c_void,
            missing: u8, reference: *const Reference) {
            let result = if !failure.is_null() { Err(Error::Original(CallbackFailure::from_owned_handle(failure))) }
                else if missing != 0 { Err(Error::Missing(match missing { 1 => "trust", 2 => "notification",
                    _ => unreachable!("Keyguard constructor missing-service protocol") })) }
                else { status.copy_result().map_err(Error::Binder).map(|()| KeyguardManager { _owner: SharedReference::from_owned((*reference).clone()) }) };
            *output.cast::<Option<Result<KeyguardManager, Error>>>() = Some(result);
        }
        let mut result: Option<Result<Self, Error>> = None;
        unsafe { native_keyguard_manager_new(context, receive, (&mut result as *mut Option<Result<Self, Error>>).cast()); }
        result.expect("synchronous Keyguard constructor")
    }
}
