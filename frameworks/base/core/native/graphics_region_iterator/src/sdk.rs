// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RegionIterator API endpoints retain the original iterator owner and private region.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_graphics_region_iterator::RegionIterator;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::{Arc,Mutex}};
// API: C:android.graphics.RegionIterator#<init>(android.graphics.Region)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Mutex<RegionIterator>>());}
// API: C:android.graphics.RegionIterator#<init>(android.graphics.Region)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Mutex<RegionIterator>>()));}
unsafe fn argument(reference:*const Reference)->Result<Arc<Mutex<RegionIterator>>,CallbackFailure>{
    let reference=reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !reference.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "Native RegionIterator argument is not its original allocating API object")));
    }
    Arc::increment_strong_count(reference.as_ptr().cast::<Mutex<RegionIterator>>());
    Ok(Arc::from_raw(reference.as_ptr().cast::<Mutex<RegionIterator>>()))
}
/// Original constructor snapshots the same original Region in mature RgnIterPair.
/// # Safety
/// region remains retained and output is exclusive uninitialized storage.
// API: C:android.graphics.RegionIterator#<init>(android.graphics.Region)
#[no_mangle]
pub unsafe extern "C" fn native_region_iterator_sdk_new(region:*const Reference,
    output:*mut Reference)->*mut c_void{
    let result=(||{
        let region=crate::native_graphics_region_client::sdk::acquire(region.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let iterator=RegionIterator::new(&region.lock().unwrap());
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Mutex::new(iterator))).cast(),retain,release, REFERENCE_CLASS.identity()) });
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original null check precedes iterator advancement; exhaustion does not alter Rect.
/// # Safety
/// Original iterator is retained and any nonnull output Rect has four writable fields.
// API: M:android.graphics.RegionIterator#next(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_region_iterator_sdk_next(source:*const Reference,
    rectangle:*mut[i32;4],output:*mut bool)->*mut c_void{
    let result=(||{
        let source=argument(source)?;
        let Some(rectangle)=rectangle.as_mut() else{
            return Err(native_throwable_sdk::null_pointer_message(Some(
                &"The Rect must be provided".to_utf16_vec())));
        };
        let mut rect=crate::native_rect::Rect::default();
        let next=source.lock().unwrap().next(Some(&mut rect))?;
        if next{*rectangle=[rect.left,rect.top,rect.right,rect.bottom];}
        output.write(next);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
