// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Region and RegionIterator API handles; all geometry remains in Framework/libhwui.
#![deny(warnings)]
#![deny(missing_docs)]
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use native_application_abi::{Reference, SharedReference};
use native_graphics_path_sdk::Path;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
extern "C"{
    fn native_region_sdk_new(output:*mut Reference);
    fn native_region_sdk_from_bounds(l:i32,t:i32,r:i32,b:i32,output:*mut Reference);
    fn native_region_sdk_set_path(source:*const Reference,path:*const Reference,clip:*const Reference,
        output:*mut bool)->*mut c_void;
    fn native_region_sdk_bounds(source:*const Reference,output:*mut[i32;4])->*mut c_void;
    fn native_region_sdk_contains(source: *const Reference, x: i32, y: i32, output: *mut bool) -> *mut c_void;
    fn native_region_iterator_sdk_new(region:*const Reference,output:*mut Reference)->*mut c_void;
    fn native_region_iterator_sdk_next(iterator:*const Reference,rect:*mut[i32;4],output:*mut bool)->*mut c_void;
}
/// Same canonical Region object, not an APP region implementation.
#[derive(Clone)]
pub struct Region(SharedReference);
/// Original Region.Op native values.
#[derive(Clone,Copy)]
#[repr(i32)]
pub enum Op{
    /// Subtract the operand.
    Difference=0,
    /// Keep the intersection.
    Intersect=1,
    /// Keep the union.
    Union=2,
    /// Keep the exclusive-or.
    Xor=3,
    /// Subtract the receiver from the operand.
    ReverseDifference=4,
    /// Replace with the operand.
    Replace=5,
}
impl Region{
    /// Original callback/API object, borrowed without copying its geometry.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
    /// # Safety
    /// value is issued by this cohort's canonical Region owner and stays live
    /// across this retain. It is not an arbitrary Reference or rectangle DTO.
    pub unsafe fn from_borrowed_reference(value:&Reference)->Self{Self(SharedReference::from_owned(value.clone()))}
    /// Original in-place Region operation on the same objects, not their bounds.
    pub fn op(&self,other:Option<&Region>,operation:Option<Op>)->Result<bool,CallbackFailure>{
        extern "C"{fn native_region_sdk_op(source:*const Reference,other:*const Reference,
            operation:i32,present:bool,output:*mut bool)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        completed(unsafe{native_region_sdk_op(self.0.as_reference(),other.map_or(std::ptr::null(),|r|r.as_reference()),
            operation.map_or(0,|op|op as i32),operation.is_some(),output.as_mut_ptr())})?;
        Ok(unsafe{output.assume_init()})
    }
    /// Original empty Region constructor.
    pub fn new()->Result<Self,CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        unsafe{native_region_sdk_new(output.as_mut_ptr());Ok(Self(SharedReference::from_owned(output.assume_init())))}
    }
    /// Original coordinate constructor, without coordinate normalization.
    pub fn from_bounds(b:[i32;4])->Result<Self,CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        unsafe{native_region_sdk_from_bounds(b[0],b[1],b[2],b[3],output.as_mut_ptr());Ok(Self(SharedReference::from_owned(output.assume_init())))}
    }
    /// Original nullable arguments retain their actual null-dereference order.
    pub fn set_path(&self,path:Option<&Path>,clip:Option<&Region>)->Result<bool,CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        completed(unsafe{native_region_sdk_set_path(self.0.as_reference(),path.map_or(std::ptr::null(),|path|path.as_reference() as *const Reference),
            clip.map_or(std::ptr::null(),|clip|clip.as_reference()),output.as_mut_ptr())})?;
        Ok(unsafe{output.assume_init()})
    }
    /// Original Region.CREATOR after a typed object's presence marker.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_region_sdk_read_from_parcel(parcel: *const c_void, output: *mut Reference)
                -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        completed(unsafe { native_region_sdk_read_from_parcel(
            parcel.as_native().cast(), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }

    /// Original Region.writeToParcel body on this same graphics object.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_region_sdk_write_to_parcel(region: *const Reference, parcel: *mut c_void,
                flags: i32) -> *mut c_void;
        }
        completed(unsafe { native_region_sdk_write_to_parcel(self.0.as_reference(), parcel.as_native_mut().cast(), flags) })
    }
    /// Original fresh Rect result's four public fields.
    pub fn bounds(&self)->Result<[i32;4],CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        completed(unsafe{native_region_sdk_bounds(self.0.as_reference(),output.as_mut_ptr())})?;
        Ok(unsafe{output.assume_init()})
    }
    /// Original Region.contains on the same geometry.
    pub fn contains(&self, x: i32, y: i32) -> Result<bool, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        completed(unsafe { native_region_sdk_contains(self.0.as_reference(), x, y, output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
}
/// Same original iterator with its mature private SkRegion copy.
#[derive(Clone)]
pub struct RegionIterator(Reference);
impl RegionIterator{
    /// Original constructor; a null Region is not an empty iterator.
    pub fn new(region:Option<&Region>)->Result<Self,CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        completed(unsafe{native_region_iterator_sdk_new(region.map_or(std::ptr::null(),|region|region.as_reference()),
            output.as_mut_ptr())})?;
        Ok(Self(unsafe{output.assume_init()}))
    }
    /// Original next leaves the same caller Rect unchanged when exhausted.
    pub fn next(&self,rectangle:&mut[i32;4])->Result<bool,CallbackFailure>{
        self.next_nullable(Some(rectangle))
    }
    /// Original nullable Rect argument and its same failure before visiting.
    pub fn next_nullable(&self,rectangle:Option<&mut[i32;4]>)->Result<bool,CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        completed(unsafe{native_region_iterator_sdk_next(&self.0,
            rectangle.map_or(std::ptr::null_mut(),|r|r),output.as_mut_ptr())})?;
        Ok(unsafe{output.assume_init()})
    }
}
fn completed(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
