// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LocalService listeners retain the same complete Event, including fields not yet consumed.
//! Only this allocating owner interprets the object; consumers use narrow C operations.
use crate::native_usage_stats_service::proto::Event;
use crate::native_usage_stats_internal_client::{UsageEvent, UsageEventReference, UsageEventString};
use std::{ffi::c_void, sync::{Arc, Mutex}};

pub(in crate::native_usage_stats_service) fn from_shared(event: Arc<Mutex<Event>>) -> UsageEvent {
    unsafe extern "C" fn retain(data: *const c_void) {
        Arc::increment_strong_count(data.cast::<Mutex<Event>>());
    }
    unsafe extern "C" fn release(data: *const c_void) {
        drop(Arc::from_raw(data.cast::<Mutex<Event>>()));
    }
    unsafe extern "C" fn package(data: *const c_void, receive: UsageEventString, output: *mut c_void) {
        let package = crate::native_usage_stats_service::lock(&*data.cast::<Mutex<Event>>()).package.clone();
        receive(output, package.as_ptr(), package.len());
    }
    unsafe extern "C" fn event_type(data: *const c_void) -> i32 {
        crate::native_usage_stats_service::lock(&*data.cast::<Mutex<Event>>()).kind
    }
    unsafe extern "C" fn timestamp(data: *const c_void) -> i64 {
        crate::native_usage_stats_service::lock(&*data.cast::<Mutex<Event>>()).elapsed
    }
    unsafe extern "C" fn instance_id(data: *const c_void) -> i32 {
        crate::native_usage_stats_service::lock(&*data.cast::<Mutex<Event>>()).instance_id
    }
    // Pending memory, replay and listener leases all retain the same original Event.
    unsafe { UsageEvent::from_owned(UsageEventReference {
        data: Arc::into_raw(event).cast(), retain, release,
        package, event_type, timestamp, instance_id,
    }) }
}
