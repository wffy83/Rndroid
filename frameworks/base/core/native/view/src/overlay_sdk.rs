// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/ViewOverlay.java
//   Copyright (C) 2013 The Android Open Source Project

//! APP references to the original ViewOverlay/ViewGroupOverlay allocation.
use super::{
    object_owner::check_ui_owner, overlay::OverlayViewGroup, sdk::receiver, ViewReference,
};
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr, sync::Arc};

static OVERLAY_CLASS: DeclaredReferenceClass = DeclaredReferenceClass::new();

struct OverlayLease {
    host: ViewReference,
    overlay: Arc<OverlayViewGroup>,
    group: bool,
}

// API: M:android.view.View#getOverlay()
unsafe extern "C" fn retain(value: *const c_void) {
    unsafe { Arc::increment_strong_count(value.cast::<OverlayLease>()) };
}

// API: M:android.view.View#getOverlay()
unsafe extern "C" fn release(value: *const c_void) {
    drop(unsafe { Arc::from_raw(value.cast::<OverlayLease>()) });
}

fn checked_overlay(value: &Reference) -> Result<&OverlayLease, CallbackFailure> {
    if !value.has_class(OVERLAY_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    // Only getOverlay below issues this class on its owned OverlayLease.
    let value = unsafe { &*value.as_ptr().cast::<OverlayLease>() };
    check_ui_owner(value.host.view())?;
    Ok(value)
}

fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Live View reference on its UI owner. Both outputs are writable.
// API: M:android.view.View#getOverlay(), M:android.view.ViewGroup#getOverlay()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_get_overlay(
    view: *const Reference,
    group: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    complete((|| {
        let host = unsafe { receiver(view)? };
        check_ui_owner(host.view())?;
        let is_group = host.allocation()?.inherited_group().is_some();
        let overlay = unsafe { host.view().overlay()? };
        let value = Arc::new(OverlayLease {
            host,
            overlay,
            group: is_group,
        });
        unsafe {
            output.write(Reference::from_class_parts(
                Arc::into_raw(value).cast(),
                retain,
                release,
                OVERLAY_CLASS.identity(),
            ));
            group.write(is_group);
        }
        Ok(())
    })())
}

/// # Safety
/// Live original overlay and Drawable references on their owner through callbacks.
// API: M:android.view.ViewOverlay#add(android.graphics.drawable.Drawable), M:android.view.ViewOverlay#remove(android.graphics.drawable.Drawable)
#[no_mangle]
pub unsafe extern "C" fn native_view_overlay_sdk_drawable(
    overlay: &Reference,
    drawable: *const Reference,
    add: bool,
) -> *mut c_void {
    complete((|| {
        let overlay = &checked_overlay(overlay)?.overlay;
        let drawable = unsafe { drawable.as_ref() }
            .map(|drawable| unsafe { crate::native_graphics_drawable::sdk::acquire(drawable) })
            .transpose()?;
        if add {
            unsafe { overlay.add_drawable(drawable) }
        } else {
            unsafe { overlay.remove_drawable(drawable.as_ref()) }
        }
    })())
}

/// # Safety
/// Live original group overlay and child on their owner through reparenting.
// API: M:android.view.ViewGroupOverlay#add(android.view.View), M:android.view.ViewGroupOverlay#remove(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_view_group_overlay_sdk_child(
    overlay: &Reference,
    child: *const Reference,
    add: bool,
) -> *mut c_void {
    complete((|| {
        let overlay = checked_overlay(overlay)?;
        if !overlay.group {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        let child = if child.is_null() {
            None
        } else {
            let child = unsafe { receiver(child)? };
            check_ui_owner(child.view())?;
            Some(child)
        };
        if add {
            unsafe { overlay.overlay.add_view(child.as_ref()) }
        } else {
            unsafe { overlay.overlay.remove_view(child.as_ref()) }
        }
    })())
}

/// # Safety
/// Live original overlay on the owning Looper through removal and detach.
// API: M:android.view.ViewOverlay#clear()
#[no_mangle]
pub unsafe extern "C" fn native_view_overlay_sdk_clear(overlay: &Reference) -> *mut c_void {
    complete(checked_overlay(overlay).and_then(|overlay| unsafe { overlay.overlay.clear() }))
}
