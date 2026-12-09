// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/PathMeasure.java
// Copyright (C) 2007 The Android Open Source Project

//! Original PathMeasure selected constructor/getPosTan over the mature shared
//! PathMeasurePair/SkPathMeasure owner. No APP copy of geometry or measure state.
use native_application_abi::Reference;
use crate::native_graphics_path::Path;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,ptr::NonNull,sync::{Arc,Mutex}};
extern "C"{
    // ABI-INTEROP: SkPathMeasureGlue::create
    fn native_hwui_path_measure_create(path:*const c_void,force_closed:bool)->*mut c_void;
    // ABI-INTEROP: SkPathMeasureGlue::destroy
    fn native_hwui_path_measure_destroy(peer:*mut c_void);
    // ABI-INTEROP: SkPathMeasureGlue::getPosTan
    fn native_hwui_path_measure_position_tangent(peer:*mut c_void,distance:f32,
        position:*mut f32,tangent:*mut f32)->bool;
}
struct Native(NonNull<c_void>);
// Unique non-thread-affine mature geometry; every operation is serialized by
// the same object's storage lock. No callback or thread-local owner is captured.
unsafe impl Send for Native{}
impl Drop for Native{fn drop(&mut self){unsafe{native_hwui_path_measure_destroy(self.0.as_ptr());}}}
struct PathMeasure{
    native:Mutex<Native>,
    // Last: preserve original mPath until the mature peer's final release returns.
    _path:Option<Arc<Mutex<Path>>>,
}
// API: C:android.graphics.PathMeasure#<init>(android.graphics.Path,boolean)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<PathMeasure>());}
// API: C:android.graphics.PathMeasure#<init>(android.graphics.Path,boolean)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<PathMeasure>()));}
fn boundary(message:&'static str)->CallbackFailure{
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,message))
}
unsafe fn argument(value:*const Reference)->Result<Arc<PathMeasure>,CallbackFailure>{
    let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()){
        return Err(boundary("Native PathMeasure argument is not its original API object"));
    }
    Arc::increment_strong_count(value.as_ptr().cast::<PathMeasure>());
    Ok(Arc::from_raw(value.as_ptr().cast::<PathMeasure>()))
}
/// Original nullable-Path constructor. mPath is retained independently of the
/// mature JNI Pair's defensive SkPath copy, exactly as the Java field does.
/// # Safety
/// path borrows its actual API object, output is exclusive and drawing is serialized.
// API: C:android.graphics.PathMeasure#<init>(android.graphics.Path,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_path_measure_sdk_new(path:*const Reference,force_closed:bool,
    output:*mut Reference)->*mut c_void{
    let result=(||{
        let path=path.as_ref().map(|path|crate::native_graphics_path_sdk_owner::acquire(path)).transpose()?;
        let raw=if let Some(path)=&path{
            let mut path=path.lock().unwrap();
            native_hwui_path_measure_create(path.as_native_handle(),force_closed)
        }else{native_hwui_path_measure_create(std::ptr::null(),force_closed)};
        // Same mature native new is an aborting allocation, not errno/OOME inference.
        let native=NonNull::new(raw).ok_or_else(||boundary("Native PathMeasure constructor returned null"))?;
        let value=Arc::new(PathMeasure{native:Mutex::new(Native(native)),_path:path});
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(),retain,release, REFERENCE_CLASS.identity()) });
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original array checks before mature getPosTan. False leaves both arrays
/// unchanged; true writes exactly two selected elements from the native result.
/// # Safety
/// Selected arrays borrow their declared writable lengths, with original graphics serialization.
// API: M:android.graphics.PathMeasure#getPosTan(float,float[],float[])
#[no_mangle]
pub unsafe extern "C" fn native_path_measure_sdk_get_pos_tan(source:*const Reference,distance:f32,
    position:*mut f32,position_len:usize,position_present:bool,
    tangent:*mut f32,tangent_len:usize,tangent_present:bool,output:*mut bool)->*mut c_void{
    let result=(||{
        if position_present&&position_len<2||tangent_present&&tangent_len<2{
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(None));
        }
        let source=argument(source)?;
        let native=source.native.lock().unwrap();
        output.write(native_hwui_path_measure_position_tangent(native.0.as_ptr(),distance,
            if position_present{position}else{std::ptr::null_mut()},
            if tangent_present{tangent}else{std::ptr::null_mut()}));
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
