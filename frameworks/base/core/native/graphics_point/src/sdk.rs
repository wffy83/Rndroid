// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure Point API view of a retained original Framework mutable object.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_point_sdk;

use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;

/// Same Point allocation and the original reached API field/comparison reads.
#[repr(C)]
#[derive(Clone)]
pub struct PointLoan {
    /// Same allocating Point object, not a coordinates snapshot.
    pub object: SharedReference,
    /// Original public x field read.
    pub x: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original public y field read.
    pub y: unsafe extern "C" fn(*const c_void) -> i32,
    /// Original Point.equals(Object), including identity/null/type short circuit.
    pub equals: unsafe extern "C" fn(*const c_void, *const Reference) -> bool,
}

/// Stateless consumer holding the same owner-issued Point reference.
#[derive(Clone)]
pub struct Point(PointLoan);
impl Point {
    /// Original public no-arg constructor, using the SAME canonical owner and
    /// PointLoan as InsetsSourceControl and TaskInfo consumers.
    pub fn new()->Result<Self,native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_graphics_point_sdk_new(output:*mut PointLoan)->*mut c_void;}
        let mut output=std::mem::MaybeUninit::uninit();
        let failure=unsafe{native_graphics_point_sdk_new(output.as_mut_ptr())};
        if failure.is_null(){Ok(Self(unsafe{output.assume_init()}))}
        else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original sequential public x/y reads on this actual Point.
    pub fn values(&self)->Result<[i32;2],native_handler_runtime::CallbackFailure>{Ok([self.x(),self.y()])}
    /// Assigns the original x/y fields on this same canonical Point object.
    pub fn set(&self,values:[i32;2])->Result<(),native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_graphics_point_sdk_set(input:*const Reference,x:i32,y:i32)->*mut c_void;}
        let failure=unsafe{native_graphics_point_sdk_set(self.0.object.as_reference(),values[0],values[1])};
        if failure.is_null(){Ok(())}else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)})}
    }
    /// Adopt the one owner-issued API reference, without another retain or copy.
    /// # Safety
    /// Loan is the live same-version allocating Point owner's issued table;
    /// its readers and reference obey their synchronous lifetime contract.
    pub unsafe fn from_owned_loan(loan: PointLoan) -> Self { Self(loan) }
    /// Original live public x field, not a value captured at getter time.
    pub fn x(&self) -> i32 { unsafe { (self.0.x)(self.0.object.as_ptr()) } }
    /// Original live public y field.
    pub fn y(&self) -> i32 { unsafe { (self.0.y)(self.0.object.as_ptr()) } }
    /// Original virtual equals on these actual Point allocations.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        unsafe { (self.0.equals)(self.0.object.as_ptr(),
            other.map_or(std::ptr::null(), |other| other.0.object.as_reference() as *const Reference)) }
    }
}
