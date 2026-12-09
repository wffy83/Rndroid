// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Region API issuance over the process-shared HWUI SkRegion owner.
use crate::native_graphics_region_client::Region;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::{Arc,Mutex}};
// API: C:android.graphics.Region#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Mutex<Region>>());}
// API: C:android.graphics.Region#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Mutex<Region>>()));}
fn reference(region:Region)->Reference{
    reference_shared(Arc::new(Mutex::new(region)))
}
/// Original existing Region field returned by a callback, not a geometry copy.
pub fn reference_shared(region:Arc<Mutex<Region>>)->Reference{
    unsafe { Reference::from_class_parts(Arc::into_raw(region).cast(),retain,release, REFERENCE_CLASS.identity()) }
}
/// Borrows the same canonical Region; no geometry crosses the APP ABI.
/// # Safety
/// The reference remains live throughout the serialized graphics operation.
pub unsafe fn acquire(reference:&Reference)->Result<Arc<Mutex<Region>>,CallbackFailure>{
    if !reference.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "Native Region argument is not its original allocating API object")));
    }
    Arc::increment_strong_count(reference.as_ptr().cast::<Mutex<Region>>());
    Ok(Arc::from_raw(reference.as_ptr().cast::<Mutex<Region>>()))
}
unsafe fn argument(reference:*const Reference)->Result<Arc<Mutex<Region>>,CallbackFailure>{
    acquire(reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
/// Original in-place Region.op with same-object alias and nullable Op order.
/// # Safety
/// Same original retained graphics objects, serialized through return.
// API: M:android.graphics.Region#op(android.graphics.Region,android.graphics.Region.Op)
#[no_mangle]
pub unsafe extern "C" fn native_region_sdk_op(source:*const Reference,other:*const Reference,
    operation:i32,present:bool,output:*mut bool)->*mut c_void{
    let result=(||{
        let source=argument(source)?;let other=argument(other)?;
        if !present{return Err(native_throwable_sdk::null_pointer_failure());}
        if !(0..=5).contains(&operation){return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,"Region.Op is not an original enum value")));}
        let value=if Arc::ptr_eq(&source,&other){
            let mut source=source.lock().unwrap();let same=source.borrowed_native_handle();
            source.op_region_native(same,operation)
        }else if (Arc::as_ptr(&source)as usize)<(Arc::as_ptr(&other)as usize){
            let mut source=source.lock().unwrap();let other=other.lock().unwrap();source.op_region(&other,operation)
        }else{let other=other.lock().unwrap();let mut source=source.lock().unwrap();source.op_region(&other,operation)};
        output.write(value);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original empty Region constructor.
/// # Safety
/// output is an exclusive uninitialized result slot.
// API: C:android.graphics.Region#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_region_sdk_new(output:*mut Reference){output.write(reference(Region::new()));}
/// Original four-coordinate Region constructor; native setRect's bool is ignored.
/// # Safety
/// output is an exclusive uninitialized result slot.
// API: C:android.graphics.Region#<init>(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_region_sdk_from_bounds(l:i32,t:i32,r:i32,b:i32,output:*mut Reference){
    let mut region=Region::new();region.set_rect(l,t,r,b);output.write(reference(region));
}
/// Original setPath uses the same Path and clip allocations, including receiver==clip.
/// # Safety
/// Every argument is retained and graphics-serialized; output is exclusive.
// API: M:android.graphics.Region#setPath(android.graphics.Path,android.graphics.Region)
#[no_mangle]
pub unsafe extern "C" fn native_region_sdk_set_path(source:*const Reference,path:*const Reference,
    clip:*const Reference,output:*mut bool)->*mut c_void{
    let result=(||{
        let source=argument(source)?;
        // Java evaluates path.readOnlyNI() before clip.mNativeRegion.
        let path=crate::native_graphics_path_sdk_owner::acquire(path.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let clip=argument(clip)?;
        let mut path=path.lock().unwrap();
        let value=if Arc::ptr_eq(&source,&clip){
            let mut source=source.lock().unwrap();let clip=source.borrowed_native_handle();
            source.set_path_native(path.as_native_handle(),clip)
        }else if (Arc::as_ptr(&source)as usize)<(Arc::as_ptr(&clip)as usize){
            let mut source=source.lock().unwrap();let clip=clip.lock().unwrap();
            source.set_path_native(path.as_native_handle(),clip.borrowed_native_handle())
        }else{
            let clip=clip.lock().unwrap();let mut source=source.lock().unwrap();
            source.set_path_native(path.as_native_handle(),clip.borrowed_native_handle())
        };
        output.write(value);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original getBounds fills all four public Rect fields, including an empty Region.
/// # Safety
/// source is retained and output has four exclusive writable coordinates.
// API: M:android.graphics.Region#getBounds()
#[no_mangle]
pub unsafe extern "C" fn native_region_sdk_bounds(source:*const Reference,output:*mut[i32;4])->*mut c_void{
    argument(source).map(|source|output.write(source.lock().unwrap().bounds())).err()
        .map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original contains checks the same SkRegion, including holes.
/// # Safety
/// The source is retained and output is an exclusive writable boolean.
// API: M:android.graphics.Region#contains(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_region_sdk_contains(source: *const Reference,
    x: i32, y: i32, output: *mut bool) -> *mut c_void {
    argument(source).map(|source| {
        let region = source.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        output.write(region.contains(x, y));
    }).err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Region.CREATOR body over the real incoming Parcel and SkRegion.
/// # Safety
/// parcel is a live Framework Parcel and output is an exclusive result slot.
// API: F:android.graphics.Region#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_region_sdk_read_from_parcel(
    parcel: *const c_void, output: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let region = Region::read_from_parcel(&parcel)?;
        output.write(reference(region));
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Region.writeToParcel over the same original region.
/// # Safety
/// The retained Region survives the call and the destination Parcel is exclusively borrowed.
// API: M:android.graphics.Region#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_region_sdk_write_to_parcel(
    region: *const Reference, parcel: *mut c_void, _flags: i32,
) -> *mut c_void {
    let result = (|| {
        let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let region = argument(region)?;
        let result = region.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .write_to_parcel(&mut parcel);
        result
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
