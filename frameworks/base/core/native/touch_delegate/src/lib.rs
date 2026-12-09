// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/TouchDelegate.java
// Copyright (C) 2008 The Android Open Source Project

//! Original TouchDelegate superclass construction, owned by Frame.
//! TransformingTouchDelegate's own coordinates stay in the Launcher subclass.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
use crate::native_view::{ViewBinding, ViewReference};
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};

/// Original TouchDelegate superclass construction state: the same bounds and
/// delegate View binding, computed touch slop and original targeted flag.
pub struct TouchDelegate {
    _bounds: Arc<Mutex<Rect>>,
    _slop: i32,
    _slop_bounds: Rect,
    _delegate_view: ViewBinding,
    _delegate_targeted: bool,
}
impl TouchDelegate {
    fn new(
        bounds: Arc<Mutex<Rect>>,
        view: &ViewReference,
    ) -> Result<Arc<Self>, CallbackFailure> {
        // TouchDelegate obtains configuration from delegateView.getContext,
        // rather than using the pool's Context or a cached View touch slop.
        let context = view
            .view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // The SDK admitted the original View owner and this View retains
        // its actual Context through the synchronous configuration lookup.
        let slop = unsafe {
            crate::native_view_configuration::ViewConfiguration::get(
                context.as_ref(),
                &crate::native_view::ConstructorResources::framework().configuration,
            )
        }?.scaled_touch_slop();
        // The original bounds copy is AFTER the real configuration lookup.
        let mut slop_bounds = *bounds
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slop_bounds.left = slop_bounds.left.wrapping_sub(slop);
        slop_bounds.top = slop_bounds.top.wrapping_sub(slop);
        slop_bounds.right = slop_bounds.right.wrapping_add(slop);
        slop_bounds.bottom = slop_bounds.bottom.wrapping_add(slop);
        let binding = view.inward_binding();
        Ok(Arc::new(Self {
            _bounds: bounds,
            _slop: slop,
            _slop_bounds: slop_bounds,
            _delegate_view: binding,
            _delegate_targeted: false,
        }))
    }
}
// API: C:android.view.TouchDelegate#<init>(android.graphics.Rect,android.view.View)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<TouchDelegate>());
}
// API: C:android.view.TouchDelegate#<init>(android.graphics.Rect,android.view.View)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<TouchDelegate>()));
}

/// The result holds the original inward delegate View. The enclosing
/// subclass keeps the complete source through construction and assignment.
/// # Safety
/// Non-null inputs are readable canonical bounds/View references on the original
/// constructor owner. The enclosing source must remain valid through this
/// call. The output is an exclusive writable uninitialized slot.
// API: C:android.view.TouchDelegate#<init>(android.graphics.Rect,android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_touch_delegate_sdk_new(
    bounds: *const Reference,
    view: *const Reference,
    object: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let bounds = crate::native_rect_sdk_owner::acquire(
            bounds
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        )?;
        let view = ViewReference::acquire_from_reference(
            view.as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        )?
        .ok_or_else(|| crate_failure("TouchDelegate requires the original View API issuer"))?;
        crate::native_view::object_owner::check_ui_owner(view.view())?;
        let value = TouchDelegate::new(bounds, &view)?;
        object.write(unsafe { Reference::from_raw_parts(
            Arc::into_raw(value).cast(),
            retain,
            release,
        ) });
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn crate_failure(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        message.to_owned(),
    ))
}
