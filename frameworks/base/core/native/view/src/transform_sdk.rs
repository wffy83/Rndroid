// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View transform getters/pivot setters over its SAME RenderNode.
//! No APP geometry or transformation mirror is created by these API calls.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// # Safety
/// Same complete View/RenderNode on the original serialized hierarchy owner.
// API: M:android.view.View#setRotation(float)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_rotation(value:*const Reference,degrees:f32)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(value, |read| read.view().set_rotation(degrees)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same complete View/source and writable nullable original int-array borrow.
// API: M:android.view.View#getLocationOnScreen(int[])
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_location_on_screen(value:*const Reference,output:*mut i32,length:usize)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(value,|read|{let array=if output.is_null(){None}else{Some(std::slice::from_raw_parts_mut(output,length))};read.receiver.receiver.inherited_view().location_on_screen(array)}).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same rooted View and writable nullable original int-array borrow.
// API: M:android.view.View#getLocationInWindow(int[])
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_location_in_window(value: *const Reference,
    output: *mut i32, length: usize) -> *mut c_void {
    let result = crate::native_view::object_owner::with_receiver_read(value, |read| {
        let array = if output.is_null() { None }
            else { Some(std::slice::from_raw_parts_mut(output, length)) };
        read.receiver.receiver.inherited_view().location_in_window(array)
    });
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same complete original View/hierarchy on its serialized callback owner.
// API: M:android.view.View#setBackgroundColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_background_color(value:*const Reference,color:u32)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(value,|read|read.receiver.receiver.inherited_view().set_background_color(color)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same live View and serialized hierarchy caller, or the original finite SA
/// capture read under its already-admitted complete source. This retains the
/// original HWUI/JNI getter contract and live observation order, not a new
/// worker setter/callback permission or an APP field/MAIN snapshot. Output is writable.
// API: M:android.view.View#getTranslationX(), M:android.view.View#getTranslationY(), M:android.view.View#getPivotX(), M:android.view.View#getPivotY(), M:android.view.View#getScaleX(), M:android.view.View#getScaleY()
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_transform_get(value:*const Reference,kind:u32,output:*mut f32)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(value,|read|{
        let node=read.view().constructor_render_node()?;
        let value=match kind{0=>node.get_translation_x(),1=>node.get_translation_y(),2=>node.get_pivot_x(),
            3=>node.get_pivot_y(),4=>node.get_scale_x(),5=>node.get_scale_y(),
            _=>return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,"invalid original View transform getter")))};
        output.write(value);Ok(())
    }).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original serialized View/source through both invalidations and RETURN.
// API: M:android.view.View#setPivotX(float), M:android.view.View#setPivotY(float)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_pivot(value:*const Reference,horizontal:bool,pivot:f32)->*mut c_void{
    crate::native_view::object_owner::with_receiver_read(value,|read|read.view().set_constructor_transform(if horizontal{crate::native_view::construction_properties::Transform::PivotX}else{crate::native_view::construction_properties::Transform::PivotY},pivot)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Reads original bounds into an immediate four-coordinate output.
/// # Safety
/// Receiver and four writable coordinates stay live over the original UI call.
// API: M:android.view.View#getBoundsOnScreen(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_bounds_on_screen(
    view: *const Reference, output: *mut i32,
) -> *mut c_void {
    let result = crate::native_view::object_owner::with_receiver_read(view, |read| {
        if let Some(rect) = read.receiver.receiver.inherited_view().bounds_on_screen()? {
            output.cast::<[i32; 4]>().write(rect);
        }
        Ok(())
    });
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

impl crate::native_view::View {
    pub(crate) unsafe fn set_rotation(&self, degrees: f32) -> Result<(), CallbackFailure> {
        self.set_constructor_transform(crate::native_view::construction_properties::Transform::Rotation, degrees)
    }
}
