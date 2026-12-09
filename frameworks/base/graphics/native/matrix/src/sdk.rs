// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Matrix.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Matrix API endpoint over the same Framework-owned SkMatrix.
use crate::native_graphics_matrix_client::Matrix;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex}};
// API: C:android.graphics.Matrix#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Mutex<Matrix>>());}
// API: C:android.graphics.Matrix#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Mutex<Matrix>>()));}
/// Same original Matrix allocation, including View.TransformationInfo's Matrix.
/// This does not copy native values or replace the Matrix returned by getMatrix.
pub fn reference(value:Arc<Mutex<Matrix>>)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(),retain,release, REFERENCE_CLASS.identity()) }
}
/// Borrows only this canonical Matrix issuer, with its same native allocation.
/// # Safety
/// The reference remains live through this serialized graphics operation.
pub unsafe fn acquire(reference:&Reference)->Result<Arc<Mutex<Matrix>>,CallbackFailure>{
    if !reference.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "Native Matrix argument is not its original allocating API object")));
    }
    Arc::increment_strong_count(reference.as_ptr().cast::<Mutex<Matrix>>());
    Ok(Arc::from_raw(reference.as_ptr().cast::<Mutex<Matrix>>()))
}
unsafe fn argument(reference:*const Reference)->Result<Arc<Mutex<Matrix>>,CallbackFailure>{
    acquire(reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
/// Original identity constructor, retaining the same distinct native Matrix.
/// # Safety
/// output is an exclusive uninitialized result slot.
// API: C:android.graphics.Matrix#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_matrix_sdk_new(output:*mut Reference){
    output.write(reference(Arc::new(Mutex::new(Matrix::new()))));
}
/// # Safety
/// Same live original Matrix API argument and exclusive result slot.
// API: M:android.graphics.Matrix#isIdentity()
#[no_mangle]
pub unsafe extern "C" fn native_matrix_sdk_is_identity(source:*const Reference,output:*mut bool)->*mut c_void{
    argument(source).map(|source|output.write(source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_identity()))
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// The four fields are a bounded synchronous projection of the actual caller's
/// RectF storage; successful mapping writes back to that SAME argument.
/// # Safety
/// Source retained, rectangle points to exactly four writable live float fields.
// API: M:android.graphics.Matrix#mapRect(android.graphics.RectF)
#[no_mangle]
pub unsafe extern "C" fn native_matrix_sdk_map_rect(source:*const Reference,rectangle:*mut f32,output:*mut bool)->*mut c_void{
    let result=(||{let source=argument(source)?;
        if rectangle.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        let values=std::slice::from_raw_parts_mut(rectangle,4);
        let mut rectangle=crate::native_graphics_matrix_client::RectF{left:values[0],top:values[1],right:values[2],bottom:values[3]};
        let mapped=source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).map_rect(&mut rectangle);
        values.copy_from_slice(&[rectangle.left,rectangle.top,rectangle.right,rectangle.bottom]);
        output.write(mapped);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original reset of the same Matrix.
/// # Safety
/// source is retained and graphics-serialized through return.
// API: M:android.graphics.Matrix#reset()
#[no_mangle]
pub unsafe extern "C" fn native_matrix_sdk_reset(source:*const Reference)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().reset()).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original two-coordinate scale, with no clamping or replacement Matrix.
/// # Safety
/// source is retained and graphics-serialized through return.
// API: M:android.graphics.Matrix#setScale(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_matrix_sdk_set_scale(source:*const Reference,x:f32,y:f32)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().set_scale(x,y)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original same-Matrix pivot rotation.
/// # Safety
/// source remains retained and graphics-serialized through return.
// API: M:android.graphics.Matrix#setRotate(float,float,float)
#[no_mangle]
pub unsafe extern "C" fn native_matrix_sdk_set_rotate(source:*const Reference,degrees:f32,px:f32,py:f32)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().set_rotate(degrees,px,py)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original pivot postScale and Java's unconditional true return.
/// # Safety
/// source remains retained; output is a writable result slot.
// API: M:android.graphics.Matrix#postScale(float,float,float,float)
#[no_mangle]
pub unsafe extern "C" fn native_matrix_sdk_post_scale(source:*const Reference,x:f32,y:f32,px:f32,py:f32,
    output:*mut bool)->*mut c_void{
    argument(source).map(|source|output.write(source.lock().unwrap().post_scale(x,y,px,py))).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original postTranslate's true result follows the mature native mutation.
/// # Safety
/// source is retained and output is writable through return.
// API: M:android.graphics.Matrix#postTranslate(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_matrix_sdk_post_translate(source:*const Reference,x:f32,y:f32,
    output:*mut bool)->*mut c_void{
    argument(source).map(|source|output.write(source.lock().unwrap().post_translate(x,y))).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

unsafe fn matrix_pair(source:*const Reference,other:*const Reference,
    distinct:fn(&mut Matrix,&mut Matrix)->bool,alias:fn(&mut Matrix)->bool)->Result<bool,CallbackFailure>{
    let source=argument(source)?;let other=argument(other)?;
    if Arc::ptr_eq(&source,&other){return Ok(alias(&mut source.lock().unwrap_or_else(std::sync::PoisonError::into_inner)));}
    // Match aliases before locking; opposite caller order must not deadlock.
    if Arc::as_ptr(&source)<Arc::as_ptr(&other){
        let mut source=source.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut other=other.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(distinct(&mut source,&mut other))
    }else{
        let mut other=other.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut source=source.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(distinct(&mut source,&mut other))
    }
}
/// # Safety
/// Arguments are retained Matrix API references; output is an exclusive result slot.
// API: M:android.graphics.Matrix#postConcat(android.graphics.Matrix)
#[no_mangle]
pub unsafe extern "C" fn native_matrix_sdk_post_concat(source:*const Reference,other:*const Reference,output:*mut bool)->*mut c_void{
    matrix_pair(source,other,|source,other|source.post_concat(other),Matrix::post_concat_self)
        .map(|value|output.write(value)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same retained matrices; destination is mutated only if the original inverse succeeds.
// API: M:android.graphics.Matrix#invert(android.graphics.Matrix)
#[no_mangle]
pub unsafe extern "C" fn native_matrix_sdk_invert(source:*const Reference,destination:*const Reference,output:*mut bool)->*mut c_void{
    matrix_pair(source,destination,|source,destination|source.invert(destination),Matrix::invert_self)
        .map(|value|output.write(value)).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// # Safety
/// points is null or an exclusive Java float-array projection of length elements.
/// Source and the caller's array remain live until this synchronous call returns.
// API: M:android.graphics.Matrix#mapPoints(float[])
#[no_mangle]
pub unsafe extern "C" fn native_matrix_sdk_map_points(source:*const Reference,points:*mut f32,length:usize)->*mut c_void{
    let result=(||{
        let source=argument(source)?;
        if points.is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
        if length>i32::MAX as usize{return Err(native_throwable_sdk::array_index_out_of_bounds(i32::MAX));}
        // Java's length >> 1 leaves an odd final coordinate untouched.
        let pairs=std::slice::from_raw_parts_mut(points.cast::<[f32;2]>(),length/2);
        source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).map_points(pairs);
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
