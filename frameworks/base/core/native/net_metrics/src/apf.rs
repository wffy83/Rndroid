// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original final Framework ApfProgramEvent and its declared CREATOR/Parcelable owner.
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_bundle_object_abi::{ParcelableOps,ParcelableReference,ParcelResult,Text};
use native_bundle_object_client::Parcelable;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};

/// Original immutable APF program event. No APF engine or service state belongs here.
pub struct ApfProgramEvent{
    /// Maximum program lifetime in seconds.
    pub lifetime:i64,
    /// Effective program lifetime in seconds.
    pub actual_lifetime:i64,
    /// RAs filtered by this program.
    pub filtered_ras:i32,
    /// RAs present at generation.
    pub current_ras:i32,
    /// Program byte length.
    pub program_length:i32,
    /// Original has-IPv4/multicast bitfield.
    pub flags:i32,
}
/// Original default Builder fields, prior to creating its immutable event.
#[derive(Default)]
pub struct Builder{lifetime:i64,actual_lifetime:i64,filtered_ras:i32,current_ras:i32,program_length:i32,flags:i32}
impl Builder{
    /// Original empty default constructor.
    pub fn new()->Self{Self::default()}
    /// Original lifetime assignment, returning this same Builder.
    pub fn set_lifetime(&mut self,value:i64)->&mut Self{self.lifetime=value;self}
    /// Original effective-lifetime assignment.
    pub fn set_actual_lifetime(&mut self,value:i64)->&mut Self{self.actual_lifetime=value;self}
    /// Original filtered-RA count assignment.
    pub fn set_filtered_ras(&mut self,value:i32)->&mut Self{self.filtered_ras=value;self}
    /// Original current-RA count assignment.
    pub fn set_current_ras(&mut self,value:i32)->&mut Self{self.current_ras=value;self}
    /// Original program-length assignment.
    pub fn set_program_length(&mut self,value:i32)->&mut Self{self.program_length=value;self}
    /// Original flagsFor: IPv4 is bit 1 and multicast filtering is bit 0.
    pub fn set_flags(&mut self,has_ipv4:bool,multicast_filter_on:bool)->&mut Self{
        self.flags=(i32::from(has_ipv4)<<1)|i32::from(multicast_filter_on);self
    }
    /// Original Builder.build creates a fresh immutable event, without another Builder/cache.
    pub fn build(&self)->Arc<ApfProgramEvent>{Arc::new(ApfProgramEvent{lifetime:self.lifetime,
        actual_lifetime:self.actual_lifetime,filtered_ras:self.filtered_ras,current_ras:self.current_ras,
        program_length:self.program_length,flags:self.flags})}
}
impl ApfProgramEvent{
    /// Original CREATOR invokes the same ordered six-field Parcel constructor.
    pub fn create_from_parcel(parcel:&BorrowedParcel<'_>)->Arc<Self>{Arc::new(Self{
        lifetime:proxy::read_long(parcel),actual_lifetime:proxy::read_long(parcel),filtered_ras:proxy::read_int(parcel),
        current_ras:proxy::read_int(parcel),program_length:proxy::read_int(parcel),flags:proxy::read_int(parcel)})}
    /// Original field-only writeToParcel on this immutable event.
    pub fn write(&self,parcel:&mut BorrowedParcel<'_>)->Result<(),CallbackFailure>{
        use native_binder_failure_sdk::{write_int,write_long};
        write_long(parcel,self.lifetime)?;write_long(parcel,self.actual_lifetime)?;
        write_int(parcel,self.filtered_ras)?;write_int(parcel,self.current_ras)?;
        write_int(parcel,self.program_length)?;write_int(parcel,self.flags)
    }
    /// Same original event allocation retained by its Framework Parcelable operations.
    pub fn parcelable(self:&Arc<Self>)->Parcelable{unsafe{Parcelable::from_owned(ParcelableReference{
        object:Arc::into_raw(self.clone()).cast(),operations:&OPERATIONS})}}
}
/// Typed owner authorization only. Operation-table identity is never a Java
/// Class identity/hash or an Android object comparison. A different issuer with
/// duplicate class-name text does not become an APF declaration.
pub(super) fn is_declared_apf(value:&Parcelable)->bool{
    let reference=value.as_borrowed();!reference.object.is_null()&&std::ptr::eq(reference.operations,&OPERATIONS)
}
// API: M:android.net.metrics.ApfProgramEvent.Builder#build(), M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn clone_reference(data:*const c_void)->*const c_void{
    Arc::increment_strong_count(data.cast::<ApfProgramEvent>());data
}
// API: M:android.net.metrics.ApfProgramEvent.Builder#build(), M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<ApfProgramEvent>()));}
// API: M:java.lang.Object#getClass()
unsafe extern "C" fn class_name(_: *const c_void)->Text{
    const NAME:&[u8]=b"android.net.metrics.ApfProgramEvent";Text{data:NAME.as_ptr(),length:NAME.len()}
}
// API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn write(data:*const c_void,parcel:*mut c_void,_flags:i32)->ParcelResult{
    let result=(||{let mut parcel=BorrowedParcel::from_raw(parcel.cast())
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;(*data.cast::<ApfProgramEvent>()).write(&mut parcel)})();
    match result{Ok(())=>ParcelResult::success(),Err(error)=>ParcelResult{status:0,failure:error.into_owned_handle()}}
}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn describe_contents(_: *const c_void)->i32{0}
static OPERATIONS:ParcelableOps=ParcelableOps{clone_reference,release,class_name,write,describe_contents};
