// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Point API constructor/set on the existing canonical Point issuer.
//! No second Point carrier or coordinates store is introduced.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::{Arc,Mutex}};
/// Creates the original zero-coordinate Point and transfers its canonical loan.
/// # Safety
/// `output` must be aligned, exclusively writable storage for one PointLoan.
/// On success the caller adopts that owned loan and keeps its owner code resident
/// through the loan's final release return.
// API: C:android.graphics.Point#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_graphics_point_sdk_new(output:*mut crate::native_graphics_point_sdk::PointLoan)->*mut c_void{
    let point=Arc::new(Mutex::new(crate::native_graphics_point_client::Point::default()));
    output.write(crate::native_graphics_point_client::object_loan::loan(&point));std::ptr::null_mut()
}
/// Assigns x then y on the same canonical Point.
/// # Safety
/// A non-null `input` must borrow a live Reference for the call, with its object
/// and owner code retained through mutation and failure transfer. Null input and
/// other issuers retain their original null-pointer and class-cast failures.
// API: M:android.graphics.Point#set(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_graphics_point_sdk_set(input:*const Reference,x:i32,y:i32)->*mut c_void{
    let result=(||{
        let input=input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let point=crate::native_graphics_point_client::object_loan::acquire(input).ok_or_else(||native_throwable_sdk::class_cast_message(None))?;
        point.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set(x,y);
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
