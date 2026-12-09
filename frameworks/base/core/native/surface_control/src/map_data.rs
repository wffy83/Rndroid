// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Surface value transport over its actual retained Native wrapper.
use super::SurfaceControl;
use native_array_map_sdk::data::{Borrowed, EqualsPlan, Input, TextPlan, TextReceive};
use native_array_map_sdk::{MapCompare, MapData, MapText};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
unsafe impl MapData for SurfaceControl {
    fn with_input<R>(
        &self,
        receive: impl FnOnce(&Input<'_>) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        receive(&unsafe { Input::resident(self.as_reference(), std::ptr::null(), 0, 0) })
    }
    unsafe fn from_borrowed(value: &Borrowed<'_>) -> Result<Self, CallbackFailure> {
        Ok(Self::from_reference(
            value.reference().expect("actual resident SurfaceControl"),
        ))
    }
}
// API: M:android.util.ArrayMap#containsValue(Object), M:java.lang.Object#equals(Object)
unsafe extern "C" fn equals(
    value: *const Borrowed<'_>,
    other: *const Borrowed<'_>,
    _shortcut: bool,
    out: *mut bool,
) -> *mut c_void {
    // Both values are this same admitted Native type. Wrapper identity is
    // independent of its released handle or native layer identity.
    out.write(other.as_ref().is_some_and(|other| {
        (*value).reference().unwrap().as_ptr() == other.reference().unwrap().as_ptr()
    }));
    std::ptr::null_mut()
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
        error: Option<CallbackFailure>,
    }
    // API: M:java.lang.Object#toString()
    unsafe extern "C" fn output(context: *mut c_void, data: *const u16, length: usize) {
        let out = &mut *context.cast::<Output>();
        let error = (out.receive)(out.context, data, length, true);
        if !error.is_null() {
            out.error = Some(CallbackFailure::from_owned_handle(error));
        }
    }
    let mut out = Output {
        context,
        receive,
        error: None,
    };
    let owner = (*value)
        .reference()
        .expect("same actual SurfaceControl loan");
    let failure =
        super::native_surface_control_sdk_string(owner, output, (&mut out as *mut Output).cast());
    if !failure.is_null() {
        return failure;
    }
    out.error
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe impl MapCompare for SurfaceControl {
    fn equals_plan() -> EqualsPlan {
        EqualsPlan::Native(equals)
    }
}
unsafe impl MapText for SurfaceControl {
    fn text_plan() -> TextPlan {
        TextPlan::Native(text)
    }
}
