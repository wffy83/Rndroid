// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual SimpleOnGestureListener subclass metadata for the constructor API.
//! Non-overridden methods keep the original SimpleOnGestureListener bodies.
use native_application_abi::Reference;
use std::ffi::c_void;
/// Same original SimpleOnGestureListener subclass and its actual capture metadata.
#[repr(C)]
pub struct SimpleListener{
    /// Original opaque listener allocation issued by its constructor.
    pub instance:Reference,
    /// Resident same-object ancestry for this listener's private detector field.
    pub enclosing:*const c_void,
    /// Borrowed actual MotionEvent, nullable according to the original listener API.
    pub on_long_press:unsafe extern "C" fn(*const c_void,*const c_void)->*mut c_void,
}
