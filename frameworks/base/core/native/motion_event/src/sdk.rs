// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/MotionEvent.java
// Copyright (C) 2007 The Android Open Source Project

//! Android MotionEvent APIs over its sole Framework allocation and recycler.
use crate::native_motion_event::MotionEvent;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_input_event::InputEvent;
use std::{ffi::c_void, sync::Arc};

pub(super) unsafe fn borrowed<'a>(event: *const c_void) -> Result<&'a MotionEvent, CallbackFailure> {
    event.cast::<MotionEvent>().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
}
pub(super) unsafe fn output<T>(result: Result<T, CallbackFailure>, destination: *mut T) -> *mut c_void {
    match result { Ok(value) => { destination.write(value); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle() }
}
fn done(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.view.MotionEvent#obtain(android.view.MotionEvent)
unsafe extern "C" fn retain(event: *const c_void) { Arc::increment_strong_count(event.cast::<MotionEvent>()); }
// API: M:android.view.MotionEvent#obtain(android.view.MotionEvent)
unsafe extern "C" fn release(event: *const c_void) { drop(Arc::from_raw(event.cast::<MotionEvent>())); }
fn reference(event: Arc<MotionEvent>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(event).cast(), retain, release, REFERENCE_CLASS.identity()) }
}

/// # Safety
/// The original event and writable Parcel remain live throughout this call.
// API: M:android.view.MotionEvent#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_write_to_parcel(event: *const c_void,
    parcel: *mut c_void) -> *mut c_void {
    use binder::binder_impl::BorrowedParcel;
    done((|| {
        let mut parcel = BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        borrowed(event)?.write_to_parcel(&mut parcel)
    })())
}

/// # Safety
/// The Parcel remains live and the output has room for the owned event reference.
// API: F:android.view.MotionEvent#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_create_from_parcel(parcel: *mut c_void,
    out: *mut Reference) -> *mut c_void {
    use binder::binder_impl::BorrowedParcel;
    let result = (|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        MotionEvent::create_from_parcel(&parcel).map(reference)
    })();
    output(result, out)
}

/// # Safety
/// Borrow the actual Frame event (or null), with writable output through RETURN.
// API: M:android.view.MotionEvent#getAction()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_action(event: *const c_void, out: *mut i32) -> *mut c_void {
    output(borrowed(event).map(|event| event.action()), out)
}

/// # Safety
/// Borrow the actual Frame event (or null), with writable output through RETURN.
// API: M:android.view.MotionEvent#getSource()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_source(event: *const c_void, out: *mut i32) -> *mut c_void {
    output(borrowed(event).map(|event| event.source()), out)
}

/// # Safety
/// Borrow the actual Frame event (or null), with writable output through RETURN.
// API: M:android.view.MotionEvent#getDeviceId()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_device_id(event: *const c_void, out: *mut i32) -> *mut c_void {
    output(borrowed(event).map(|event| event.device_id()), out)
}

/// # Safety
/// Borrow the actual Frame event (or null), with writable output through RETURN.
// API: M:android.view.MotionEvent#getPointerCount()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_pointer_count(event: *const c_void, out: *mut i32) -> *mut c_void {
    output(borrowed(event).map(|event| event.pointer_count()), out)
}

/// # Safety
/// Borrow the actual Frame event (or null), with writable output through RETURN.
// API: M:android.view.MotionEvent#getButtonState()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_button_state(event: *const c_void, out: *mut i32) -> *mut c_void {
    output(borrowed(event).map(|event| event.button_state()), out)
}

/// # Safety
/// Borrow the actual Frame event (or null), with writable output through RETURN.
// API: M:android.view.MotionEvent#getDownTime()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_down_time(event: *const c_void, out: *mut i64) -> *mut c_void {
    output(borrowed(event).map(|event| event.down_time()), out)
}

/// # Safety
/// Borrow the actual Frame event (or null), with writable output through RETURN.
// API: M:android.view.MotionEvent#getEventTime()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_event_time(event: *const c_void, out: *mut i64) -> *mut c_void {
    output(borrowed(event).map(|event| event.event_time()), out)
}

/// # Safety
/// Same live event and writable output; original pointer-index failures remain owned CFs.
// API: M:android.view.MotionEvent#getX(int)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_x(event: *const c_void, index: i32, out: *mut f32) -> *mut c_void {
    output(borrowed(event).and_then(|event| event.point(index)).map(|point| point.x), out)
}

/// # Safety
/// Same live event and writable output; original pointer-index failures remain owned CFs.
// API: M:android.view.MotionEvent#getY(int)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_y(event: *const c_void, index: i32, out: *mut f32) -> *mut c_void {
    output(borrowed(event).and_then(|event| event.point(index)).map(|point| point.y), out)
}

/// # Safety
/// Same live event and writable output; original pointer-index failures remain owned CFs.
// API: M:android.view.MotionEvent#getPointerId(int)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_pointer_id(event: *const c_void, index: i32, out: *mut i32) -> *mut c_void {
    output(borrowed(event).and_then(|event| event.point(index)).map(|point| point.id), out)
}

/// # Safety
/// Same live event and writable output; original pointer-index failures remain owned CFs.
// API: M:android.view.MotionEvent#getToolType(int)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_tool_type(event: *const c_void, index: i32, out: *mut i32) -> *mut c_void {
    output(borrowed(event).and_then(|event| event.point(index)).map(|point| point.tool_type), out)
}

/// # Safety
/// Same actual event and writable result through RETURN.
// API: M:android.view.MotionEvent#getAxisValue(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_axis(event: *const c_void, axis: i32, index: i32, out: *mut f32) -> *mut c_void {
    output(borrowed(event).and_then(|event| event.axis_value(axis, index)), out)
}
/// # Safety
/// Same actual event and writable result through RETURN.
// API: M:android.view.MotionEvent#findPointerIndex(int)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_find_pointer(event: *const c_void, id: i32, out: *mut i32) -> *mut c_void {
    output(borrowed(event).map(|event| event.find_pointer_index(id)), out)
}
/// # Safety
/// Same actual mutable Frame event, retained through RETURN.
// API: M:android.view.MotionEvent#setAction(int)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_set_action(event: *const c_void, action: i32) -> *mut c_void {
    done(borrowed(event).map(|event| event.set_action(action)))
}
/// # Safety
/// Same actual mutable Frame event, retained through RETURN.
// API: M:android.view.MotionEvent#offsetLocation(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_offset(event: *const c_void, x: f32, y: f32) -> *mut c_void {
    done(borrowed(event).map(|event| event.offset_location(x, y)))
}
/// # Safety
/// Same actual mutable Frame event, retained through RETURN.
// API: M:android.view.MotionEvent#setLocation(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_set_location(event: *const c_void, x: f32, y: f32) -> *mut c_void {
    done(borrowed(event).and_then(|event| event.set_location(x, y)))
}
/// # Safety
/// Same mutable event and readable matrix of nine values remain live through RETURN.
// API: M:android.view.MotionEvent#applyTransform(android.graphics.Matrix)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_apply_transform(event: *const c_void,
    matrix: *const [f32; 9]) -> *mut c_void {
    done(borrowed(event).and_then(|event| {
        let matrix = matrix.as_ref().ok_or_else(|| native_throwable_sdk::illegal_argument_message(
            Some(&"matrix must not be null".encode_utf16().collect::<Vec<_>>())))?;
        event.apply_transform(matrix);
        Ok(())
    }))
}

/// # Safety
/// Same live event and writable output through RETURN.
// API: M:android.view.MotionEvent#getSurfaceRotation()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_surface_rotation(event: *const c_void,
    out: *mut i32) -> *mut c_void {
    output(borrowed(event).map(MotionEvent::surface_rotation), out)
}
/// # Safety
/// Borrow the source through copying; output adopts one original-recycler event reference.
// API: M:android.view.MotionEvent#obtain(android.view.MotionEvent), M:android.view.MotionEvent#obtainNoHistory(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_copy(event: *const c_void, history: bool, out: *mut Reference) -> *mut c_void {
    output(borrowed(event).map(|event| reference(if history { event.copy_event() } else { event.obtain_no_history() })), out)
}
/// # Safety
/// The same owned Frame reference stays borrowed through recycle and error RETURN.
// API: M:android.view.MotionEvent#recycle()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_recycle(value: *const Reference) -> *mut c_void {
    done((|| {
        let value = value.as_ref().filter(|value| !value.as_ptr().is_null())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
                "MotionEvent SDK reference has a foreign issuer")));
        }
        let event = value.as_ptr().cast::<MotionEvent>();
        Arc::increment_strong_count(event);
        Arc::from_raw(event).recycle()
    })())
}

/// # Safety
/// Same borrowed Frame MotionEvent (or null) and writable scalar output.
// API: M:android.view.MotionEvent#getEdgeFlags()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_edge_flags(event:*const c_void,out:*mut i32)->*mut c_void{
    output(borrowed(event).map(|event|event.edge_flags()),out)
}

/// # Safety
/// Same borrowed Frame MotionEvent (or null) and writable scalar output.
// API: M:android.view.MotionEvent#getClassification()
#[no_mangle]
pub unsafe extern "C" fn native_motion_event_sdk_get_classification(event:*const c_void,out:*mut i32)->*mut c_void{
    output(borrowed(event).map(|event|event.classification()),out)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
