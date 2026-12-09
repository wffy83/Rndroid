// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original mutable DefaultNetworkEvent value. No default-network authority lives here.
use native_application_abi::Reference;
use std::{ffi::c_void,sync::{Arc,Mutex}};
/// The same framework event allocation can be retained in both original service buffers.
pub struct DefaultNetworkEvent{
    /// Original immutable creation elapsedRealtime.
    pub creation_time_ms:i64,
    /// Recorded Network id, or zero for no default network.
    pub net_id:i32,
    /// Recorded current transport bits.
    pub transports:i32,
    /// Previous nonempty transport bits.
    pub previous_transports:i32,
    /// Accumulated original IPv4 link-support flag.
    pub ipv4:bool,
    /// Accumulated original IPv6 link-support flag.
    pub ipv6:bool,
    /// Initial original legacy network score.
    pub initial_score:i32,
    /// Final original legacy network score.
    pub final_score:i32,
    /// Original mutable elapsed duration, not recomputed on field reads.
    pub duration_ms:i64,
    /// Original accumulated validated duration.
    pub validated_ms:i64,
}
impl DefaultNetworkEvent{
    /// Original constructor initializes all fields except creationTimeMs to zero/false.
    pub fn new(time_ms:i64)->Self{Self{creation_time_ms:time_ms,net_id:0,transports:0,previous_transports:0,
        ipv4:false,ipv6:false,initial_score:0,final_score:0,duration_ms:0,validated_ms:0}}
    /// Original long subtraction, including wrapping.
    pub fn update_duration(&mut self,time_ms:i64){self.duration_ms=time_ms.wrapping_sub(self.creation_time_ms);}
}
/// Same resident framework value, used by the original Core ArrayList field.
pub fn default_event_reference(value:&Arc<Mutex<DefaultNetworkEvent>>)->Reference{
    unsafe { Reference::from_raw_parts(Arc::into_raw(value.clone()).cast(),retain,release) }
}
// API: C:java.lang.Object#<init>()
unsafe extern "C" fn retain(value:*const c_void){Arc::increment_strong_count(value.cast::<Mutex<DefaultNetworkEvent>>());}
// API: C:java.lang.Object#<init>()
unsafe extern "C" fn release(value:*const c_void){drop(Arc::from_raw(value.cast::<Mutex<DefaultNetworkEvent>>()));}
