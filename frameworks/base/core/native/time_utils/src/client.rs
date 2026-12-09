// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/TimeUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Thin public TimeUtils SDK for the real CalendarProvider APP consumer.
//! Internal platform duration callers use their original shared Rust owner directly.
use std::ffi::c_void;
/// Original public getter, preserving its canonical owner initialization failure.
pub fn time_zone_database_version()->Result<String,native_handler_runtime::CallbackFailure>{
    extern "C"{fn native_time_utils_time_zone_database_version(context:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const u8,usize))->*mut c_void;}
    // API: M:android.util.TimeUtils#getTimeZoneDatabaseVersion()
    unsafe extern "C" fn receive(context:*mut c_void,data:*const u8,length:usize){
        *context.cast::<String>()=std::str::from_utf8_unchecked(std::slice::from_raw_parts(data,length)).to_owned();
    }
    let mut output=String::new();let error=unsafe{native_time_utils_time_zone_database_version((&mut output as *mut String).cast(),receive)};
    if error.is_null(){Ok(output)}else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(error)})}
}

#[repr(C)]
struct TimeZoneResult{object:*const c_void,release:Option<unsafe extern "C" fn(*const c_void)>}
/// Public getTimeZone SDK. Success adopts the same canonical java.util.TimeZone
/// allocation; its established SDK owns that original owner's release operation.
pub fn get_time_zone(offset:i32,dst:bool,when:i64,country:Option<&[u16]>)
    ->Result<Option<native_time_zone_client::TimeZone>,native_handler_runtime::CallbackFailure>{
    extern "C"{fn native_time_utils_get_time_zone(offset:i32,dst:bool,when:i64,country:*const u16,length:usize,output:*mut TimeZoneResult)->*mut c_void;}
    let (country,length)=country.map_or((std::ptr::null(),0),|s|(s.as_ptr(),s.len()));
    let mut output=TimeZoneResult{object:std::ptr::null(),release:None};
    let failure=unsafe{native_time_utils_get_time_zone(offset,dst,when,country,length,&mut output)};
    if !failure.is_null(){return Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)});}
    if output.object.is_null(){Ok(None)}else{
        // The paired producer supplies the original TimeZone release, identical to
        // the established standard API handle's resident release contract.
        debug_assert!(output.release.is_some());
        Ok(Some(unsafe{native_time_zone_client::TimeZone::from_retained_raw(output.object)}))
    }
}
/// APP-side immutable list result; callers may copy it without mutating this original list.
/// - ids / owned copied result / ordered UTF-16 IDs / final result drop.
#[derive(Debug,PartialEq,Eq)]
pub struct TimeZoneIds{ids:Box<[Vec<u16>]>}
impl std::ops::Deref for TimeZoneIds{type Target=[Vec<u16>];fn deref(&self)->&Self::Target{&self.ids}}
/// Public country-ID SDK. Only copied strings escape; the original list/data stays immutable.
pub fn time_zone_ids_for_country_code(country:Option<&[u16]>)->Result<Option<TimeZoneIds>,native_handler_runtime::CallbackFailure>{
    extern "C"{fn native_time_utils_time_zone_ids_for_country(country:*const u16,length:usize,found:*mut bool,context:*mut c_void,
        receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->bool)->*mut c_void;}
    // API: M:android.util.TimeUtils#getTimeZoneIdsForCountryCode(String)
    unsafe extern "C" fn receive(context:*mut c_void,text:*const u16,length:usize)->bool{
        let output=&mut *context.cast::<Vec<Vec<u16>>>();let mut value=Vec::new();
        if output.try_reserve(1).is_err()||value.try_reserve_exact(length).is_err(){return false;}
        if length!=0{value.extend_from_slice(std::slice::from_raw_parts(text,length));}output.push(value);true
    }
    let (country,length)=country.map_or((std::ptr::null(),0),|s|(s.as_ptr(),s.len()));
    let mut found=false;let mut values=Vec::new();
    let failure=unsafe{native_time_utils_time_zone_ids_for_country(country,length,&mut found,(&mut values as *mut Vec<Vec<u16>>).cast(),receive)};
    if !failure.is_null(){return Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)});}
    Ok(found.then(||TimeZoneIds{ids:values.into_boxed_slice()}))
}
/// Public LocalTime comparison SDK. The actual nano-of-day values cross the C boundary.
pub fn is_time_between(reference:Option<u64>,start:Option<u64>,end:Option<u64>)->Result<bool,native_handler_runtime::CallbackFailure>{
    extern "C"{fn native_time_utils_is_time_between(reference:*const u64,start:*const u64,end:*const u64,output:*mut bool)->*mut c_void;}
    let mut output=false;
    let failure=unsafe{native_time_utils_is_time_between(reference.as_ref().map_or(std::ptr::null(),|v|v),
        start.as_ref().map_or(std::ptr::null(),|v|v),end.as_ref().map_or(std::ptr::null(),|v|v),&mut output)};
    if failure.is_null(){Ok(output)}else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)})}
}
