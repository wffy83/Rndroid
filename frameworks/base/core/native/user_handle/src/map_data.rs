// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/UserHandle.java
// Copyright (C) 2011 The Android Open Source Project

//! Only the actual UserHandle data/key operations needed by typed Native maps.
use super::UserHandle;
use native_array_map_sdk::data::{
    Borrowed, EqualsPlan, HashPlan, Input, KeyOps, KeyPlan, TextPlan, TextReceive,
};
use native_array_map_sdk::{MapCompare, MapData, MapHash, MapKey, MapText};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
unsafe impl MapData for UserHandle {
    fn with_input<R>(
        &self,
        receive: impl FnOnce(&Input<'_>) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        receive(&unsafe { Input::resident(self.as_reference(), std::ptr::null(), 0, 0) })
    }
    unsafe fn from_borrowed(value: &Borrowed<'_>) -> Result<Self, CallbackFailure> {
        Ok(Self::from_borrowed_reference(
            value.reference().expect("actual resident UserHandle"),
        ))
    }
}
// API: M:android.util.ArrayMap#put(K,V), M:android.util.ArrayMap#get(Object)
unsafe extern "C" fn hash(value: *const Borrowed<'_>, out: *mut i32) -> *mut c_void {
    match UserHandle::from_borrowed(&*value).and_then(|value| value.hash_code()) {
        Ok(value) => {
            out.write(value);
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
// API: M:android.util.ArrayMap#put(K,V), M:android.util.ArrayMap#get(Object)
unsafe extern "C" fn equals(
    value: *const Borrowed<'_>,
    other: *const Borrowed<'_>,
    shortcut: bool,
    out: *mut bool,
) -> *mut c_void {
    let result = (|| {
        let value = UserHandle::from_borrowed(&*value)?;
        let other = other
            .as_ref()
            .map(|other| UserHandle::from_borrowed(other))
            .transpose()?;
        if shortcut
            && other
                .as_ref()
                .is_some_and(|other| value.as_reference().as_ptr() == other.as_reference().as_ptr())
        {
            return Ok(true);
        }
        value.equals(other.as_ref())
    })();
    match result {
        Ok(value) => {
            out.write(value);
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn text(
    value: *const Borrowed<'_>,
    context: *mut c_void,
    receive: TextReceive,
) -> *mut c_void {
    struct Output {
        context: *mut c_void,
        receive: TextReceive,
    }
    // API: M:java.lang.Object#toString()
    unsafe extern "C" fn output(
        context: *mut c_void,
        data: *const u16,
        length: usize,
    ) -> *mut c_void {
        let out = &*context.cast::<Output>();
        (out.receive)(out.context, data, length, true)
    }
    let mut out = Output { context, receive };
    native_user_handle_sdk_to_string(
        (*value).reference().expect("same actual UserHandle loan"),
        (&mut out as *mut Output).cast(),
        output,
    )
}
extern "C" {
    fn native_user_handle_sdk_to_string(
        value: *const native_application_abi::Reference,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void,
    ) -> *mut c_void;
}
static KEYS: KeyOps = unsafe { KeyOps::new(hash, equals) };
unsafe impl MapKey for UserHandle {
    fn key_plan() -> KeyPlan {
        KeyPlan::Native(&KEYS)
    }
}
unsafe impl MapCompare for UserHandle {
    fn equals_plan() -> EqualsPlan {
        EqualsPlan::Native(equals)
    }
}
unsafe impl MapHash for UserHandle {
    fn hash_plan() -> HashPlan {
        HashPlan::Native(hash)
    }
}
unsafe impl MapText for UserHandle {
    fn text_plan() -> TextPlan {
        TextPlan::Native(text)
    }
}
