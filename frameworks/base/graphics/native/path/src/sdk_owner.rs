// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Path.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Path API issuance over the one shared HWUI Path owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_path_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_matrix_client;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_path;
#[cfg(not(native_framework_libcore))]
extern crate native_path_parser;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use crate::native_graphics_path::Path;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::{Arc,Mutex}};

/// # Safety
/// The same original UTF-16 String is borrowed, and the result slot is exclusive.
// API: M:android.util.PathParser#createPathFromPathData(java.lang.String)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_parse_data(
    text: *const u16, length: usize, present: bool, result: *mut Reference,
) -> *mut c_void {
    let text = present.then(|| if length == 0 { &[] } else { std::slice::from_raw_parts(text, length) });
    match crate::native_path_parser::create_path_from_path_data(text) {
        Ok(path) => { result.write(reference(path)); std::ptr::null_mut() },
        Err(failure) => failure.into_failure().into_owned_handle(),
    }
}

/// # Safety
/// Same live Path and exclusive writable RectF fields.
// API: M:android.graphics.Path#computeBounds(android.graphics.RectF,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_compute_bounds(source: *const Reference, output: *mut [f32; 4])
    -> *mut c_void {
    argument(source).map(|source| output.write(source.lock().unwrap().bounds()))
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same live Path under the original graphics serialization.
// API: M:android.graphics.Path#addRect(float,float,float,float,android.graphics.Path.Direction)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_add_rect(source: *const Reference,
    bounds: *const [f32; 4], dir: i32, present: bool) -> *mut c_void {
    let result = (|| {
        let source = argument(source)?;
        let dir = direction(dir, present)?;
        source.lock().unwrap().add_rect(*bounds, dir);
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original native convexity query on the same Path.
/// # Safety
/// source remains retained and graphics-serialized; output is writable.
// API: M:android.graphics.Path#isConvex()
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_is_convex(source:*const Reference,output:*mut bool)->*mut c_void{
    argument(source).map(|source|output.write(source.lock().unwrap().is_convex())).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Path.transform over the same Matrix and nullable output Path.
/// # Safety
/// All arguments stay retained and serialized through the mature native call.
// API: M:android.graphics.Path#transform(android.graphics.Matrix,android.graphics.Path)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_transform(source:*const Reference,matrix:*const Reference,
    destination:*const Reference)->*mut c_void{
    let result=(||{
        let source=argument(source)?;
        let matrix=crate::native_graphics_matrix_client::sdk::acquire(matrix.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let destination=destination.as_ref().map(|value|acquire(value)).transpose()?;
        let mut matrix=matrix.lock().unwrap();let matrix=matrix.native_handle_for_render_node();
        match destination{
            None=>source.lock().unwrap().transform_native(matrix,std::ptr::null_mut()),
            Some(destination) if Arc::ptr_eq(&source,&destination)=>{
                let mut source=source.lock().unwrap();let output=source.as_native_handle();
                source.transform_native(matrix,output);
            },
            Some(destination) if (Arc::as_ptr(&source)as usize)<(Arc::as_ptr(&destination)as usize)=>{
                let source=source.lock().unwrap();let mut destination=destination.lock().unwrap();
                source.transform_native(matrix,destination.as_native_handle());
            },
            Some(destination)=>{
                let mut destination=destination.lock().unwrap();let source=source.lock().unwrap();
                source.transform_native(matrix,destination.as_native_handle());
            },
        }
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
// API: C:android.graphics.Path#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Mutex<Path>>());}
// API: C:android.graphics.Path#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Mutex<Path>>()));}
fn reference(path:Path)->Reference{
    reference_for_shared(&Arc::new(Mutex::new(path)))
}
/// Same original Path field returned by AdaptiveIconDrawable.getIconMask.
/// This does not copy Path geometry or expose its private Rust representation.
pub fn reference_for_shared(path:&Arc<Mutex<Path>>)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(path.clone()).cast(),retain,release, REFERENCE_CLASS.identity()) }
}
fn boundary(message:&'static str)->CallbackFailure{
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,message))
}
fn direction(raw:i32,present:bool)->Result<crate::native_graphics_path::Direction,CallbackFailure>{
    if !present{return Err(native_throwable_sdk::null_pointer_failure());}
    match raw{0=>Ok(crate::native_graphics_path::Direction::Clockwise),1=>Ok(crate::native_graphics_path::Direction::CounterClockwise),
        _=>Err(boundary("Path.Direction is not an original enum value"))}
}
/// Original reset on the same mutable Path, including fill-type preservation.
/// # Safety
/// Same original graphics serialization and retained receiver.
// API: M:android.graphics.Path#reset()
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_reset(source:*const Reference)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().reset()).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original addCircle; a null Direction fails before the mature native call.
/// # Safety
/// Same original graphics serialization and retained receiver.
// API: M:android.graphics.Path#addCircle(float,float,float,android.graphics.Path.Direction)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_add_circle(source:*const Reference,x:f32,y:f32,r:f32,
    dir:i32,present:bool)->*mut c_void{
    let result=(||{let source=argument(source)?;let dir=direction(dir,present)?;
        source.lock().unwrap().add_circle(x,y,r,dir);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original scalar-radius addRoundRect on the same mutable Path.
/// # Safety
/// Same original graphics serialization and retained receiver.
// API: M:android.graphics.Path#addRoundRect(float,float,float,float,float,float,android.graphics.Path.Direction)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_add_round_rect(source:*const Reference,l:f32,t:f32,r:f32,b:f32,
    rx:f32,ry:f32,dir:i32,present:bool)->*mut c_void{
    let result=(||{let source=argument(source)?;let dir=direction(dir,present)?;
        source.lock().unwrap().add_round_rect([l,t,r,b],rx,ry,dir);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original array-radius overload, retaining null/length before Direction order.
/// # Safety
/// Radii is borrowed synchronously for its actual array length, no pointer escapes.
// API: M:android.graphics.Path#addRoundRect(float,float,float,float,float[],android.graphics.Path.Direction)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_add_round_rect_radii(source:*const Reference,l:f32,t:f32,r:f32,b:f32,
    radii:*const f32,length:usize,array_present:bool,dir:i32,present:bool)->*mut c_void{
    let result=(||{let source=argument(source)?;
        if !array_present{return Err(native_throwable_sdk::null_pointer_failure());}
        if length<8{return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &"radii[] needs 8 values".to_utf16_vec())));}
        let dir=direction(dir,present)?;
        source.lock().unwrap().add_round_rect_radii([l,t,r,b],&*radii.cast::<[f32;8]>(),dir);
        Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Path.rMoveTo, on its same mature SkPath allocation.
/// # Safety
/// Caller retains the same original Path and serialized graphics owner through return.
// API: M:android.graphics.Path#rMoveTo(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_r_move_to(source:*const Reference,x:f32,y:f32)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().r_move_to(x,y)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Path.rLineTo, on its same mature SkPath allocation.
/// # Safety
/// Caller retains the same original Path and serialized graphics owner through return.
// API: M:android.graphics.Path#rLineTo(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_r_line_to(source:*const Reference,x:f32,y:f32)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().r_line_to(x,y)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Path.quadTo, on its same mature SkPath allocation.
/// # Safety
/// Caller retains the same original Path and serialized graphics owner through return.
// API: M:android.graphics.Path#quadTo(float,float,float,float)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_quad_to(source:*const Reference,x1:f32,y1:f32,x2:f32,y2:f32)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().quad_to(x1,y1,x2,y2)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Path.rQuadTo, on its same mature SkPath allocation.
/// # Safety
/// Caller retains the same original Path and serialized graphics owner through return.
// API: M:android.graphics.Path#rQuadTo(float,float,float,float)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_r_quad_to(source:*const Reference,x1:f32,y1:f32,x2:f32,y2:f32)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().r_quad_to(x1,y1,x2,y2)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Path.cubicTo, on its same mature SkPath allocation.
/// # Safety
/// Caller retains the same original Path and serialized graphics owner through return.
// API: M:android.graphics.Path#cubicTo(float,float,float,float,float,float)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_cubic_to(source:*const Reference,x1:f32,y1:f32,x2:f32,y2:f32,x3:f32,y3:f32)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().cubic_to(x1,y1,x2,y2,x3,y3)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Path.rCubicTo, on its same mature SkPath allocation.
/// # Safety
/// Caller retains the same original Path and serialized graphics owner through return.
// API: M:android.graphics.Path#rCubicTo(float,float,float,float,float,float)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_r_cubic_to(source:*const Reference,x1:f32,y1:f32,x2:f32,y2:f32,x3:f32,y3:f32)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().r_cubic_to(x1,y1,x2,y2,x3,y3)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Acquires only this same original Path issuer, never an APP layout or copied path.
/// # Safety
/// reference is borrowed and kept live for this synchronous original API operation.
pub unsafe fn acquire(reference:&Reference)->Result<Arc<Mutex<Path>>,CallbackFailure>{
    if !reference.has_class(REFERENCE_CLASS.identity()){
        return Err(boundary("Native Path argument is not its original allocating API object"));
    }
    Arc::increment_strong_count(reference.as_ptr().cast::<Mutex<Path>>());
    Ok(Arc::from_raw(reference.as_ptr().cast::<Mutex<Path>>()))
}
unsafe fn argument(value:*const Reference)->Result<Arc<Mutex<Path>>,CallbackFailure>{
    acquire(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
/// Original nullable-source copy constructor.
/// # Safety
/// Same original source Path and writable output, serialized through copy.
// API: C:android.graphics.Path#<init>(android.graphics.Path)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_copy(source:*const Reference,output:*mut Reference)->*mut c_void{
    let result=(||{
        let source=source.as_ref().map(|source|acquire(source)).transpose()?;
        let path=match source{
            Some(source)=>Path::copy_of(&source.lock().unwrap()),None=>Path::new(),
        }.map_err(|error|CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,error)))?;
        output.write(reference(path));Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original empty constructor.
/// # Safety
/// output is an exclusive uninitialized SDK result slot.
// API: C:android.graphics.Path#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_new(output:*mut Reference)->*mut c_void{
    match Path::new(){Ok(path)=>{output.write(reference(path));std::ptr::null_mut()},
        Err(message)=>CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,message)).into_owned_handle()}
}
/// Original Path.moveTo.
/// # Safety
/// source is an original live graphics-serialized API object.
// API: M:android.graphics.Path#moveTo(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_move_to(source:*const Reference,x:f32,y:f32)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().move_to(x,y)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Path.lineTo.
/// # Safety
/// source is an original live graphics-serialized API object.
// API: M:android.graphics.Path#lineTo(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_line_to(source:*const Reference,x:f32,y:f32)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().line_to(x,y)).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Path.close.
/// # Safety
/// source is an original live graphics-serialized API object.
// API: M:android.graphics.Path#close()
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_close(source:*const Reference)->*mut c_void{
    argument(source).map(|source|source.lock().unwrap().close()).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original in-place op; path is read before nullable Op.nativeInt. Identical
/// arguments keep the same object rather than attempting to lock it twice.
/// # Safety
/// both arguments are live original Path API objects and output is exclusive.
// API: M:android.graphics.Path#op(android.graphics.Path,android.graphics.Path.Op)
#[no_mangle]
pub unsafe extern "C" fn native_path_sdk_op(source:*const Reference,other:*const Reference,
    operation:i32,present:bool,output:*mut bool)->*mut c_void{
    let result=(||{
        let source=argument(source)?;let other=argument(other)?;
        if !present{return Err(native_throwable_sdk::null_pointer_failure());}
        if !(0..=4).contains(&operation){return Err(boundary("Native Path.Op is not an original enum value"));}
        let value=if Arc::ptr_eq(&source,&other){
            let mut source=source.lock().unwrap();let raw=source.as_native_handle();
            source.op_native(raw,operation)
        }else if (Arc::as_ptr(&source) as usize)<(Arc::as_ptr(&other) as usize){
            let mut source=source.lock().unwrap();let mut other=other.lock().unwrap();
            source.op_native(other.as_native_handle(),operation)
        }else{
            let mut other=other.lock().unwrap();let mut source=source.lock().unwrap();
            source.op_native(other.as_native_handle(),operation)
        };
        output.write(value);Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
