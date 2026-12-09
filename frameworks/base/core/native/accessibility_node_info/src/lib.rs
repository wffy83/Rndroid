// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/accessibility/AccessibilityNodeInfo.java
// Copyright (C) 2011 The Android Open Source Project

//! AccessibilityNodeInfo's selected custom AccessibilityAction constructor.
//! Standard-action constants, node pools/parcel/dispatch stay outside this narrow owner.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};

pub(crate) const ROOT_ITEM_ID: i32 = i32::MAX - 1;
mod node;
pub(crate) use node::{action, node_id, AccessibilityNode, CollectionInfo, CollectionItem, HOST_VIEW_ID};

/// Original immutable custom action allocation and nullable label.
pub struct AccessibilityAction {
    /// Caller-supplied original action identifier.
    pub action_id:i32,
    /// Same immutable String label, including null.
    pub label:Option<Arc<Vec<u16>>>,
    /// Original custom-action serialization flag (-1), not a standard-action bit.
    pub serialization_flag:i64,
}
impl AccessibilityAction {
    /// Creates this original custom action without a standard-action lookup.
    pub fn new(action_id:i32,label:Option<Arc<Vec<u16>>>)->Arc<Self>{
        Arc::new(Self{action_id,label,serialization_flag:-1})
    }
}
// API: C:android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction#<init>(int,CharSequence)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<AccessibilityAction>());}
// API: C:android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction#<init>(int,CharSequence)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<AccessibilityAction>()));}
/// Original immutable String label selected by Context.getString. The returned
/// object retains its nullable label and -1 serialization flag; it is not a
/// standard-action lookup or a pre-rendered description of an action.
/// # Safety
/// Borrowed UTF16 label, present/null bit and writable owned output are paired.
// API: C:android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction#<init>(int,CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_accessibility_action_sdk_new(action_id:i32,label:*const u16,
    length:usize,present:bool,output:*mut Reference)->*mut c_void{
    let result=(||{
        let label=if present{
            let mut value=Vec::new();value.try_reserve_exact(length)
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            if length!=0{value.extend_from_slice(std::slice::from_raw_parts(label,length));}
            Some(Arc::new(value))
        }else{None};
        output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(AccessibilityAction::new(action_id,label)).cast(),retain,release) });
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
