// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless AccessibilityAction public API SDK. Its real fields stay Frame-owned.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
/// Owned SDK lease of the same Framework custom AccessibilityAction.
#[derive(Clone)]
pub struct AccessibilityAction(Reference);
impl AccessibilityAction{
    /// Constructs the original action with the same ID and nullable String label.
    pub fn new(action_id:i32,label:Option<&[u16]>)->Result<Self,CallbackFailure>{
        extern "C"{fn native_accessibility_action_sdk_new(action_id:i32,label:*const u16,
            length:usize,present:bool,output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();let failure=unsafe{
            native_accessibility_action_sdk_new(action_id,label.map_or(std::ptr::null(),|v|v.as_ptr()),
                label.map_or(0,|v|v.len()),label.is_some(),output.as_mut_ptr())};
        if failure.is_null(){Ok(Self(unsafe{output.assume_init()}))}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
    /// Borrows the canonical action reference while this SDK lease remains live.
    pub fn as_reference(&self)->&Reference{&self.0}
}
