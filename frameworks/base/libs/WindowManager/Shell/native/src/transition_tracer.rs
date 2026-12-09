// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Tracer's field initialization, retaining its true custom TraceBuffer.
use native_application_abi::{Reference, SharedReference};
use native_monitor_client::Monitor;
use native_trace_buffer_client::TraceBuffer;
use std::{collections::BTreeMap,ffi::c_void,sync::{Arc,Mutex,Weak}};
struct NanoProvider{_tracer:Weak<Tracer>}
struct RemovalConsumer{_tracer:Weak<Tracer>}
/// Original instance fields. No positive trace entry or trace command is invented.
pub struct Tracer{
    _enabled_lock:Monitor,_active:Mutex<bool>,_buffer:TraceBuffer,
    _removed:Mutex<BTreeMap<usize,SharedReference>>,
    _handler_ids:Mutex<BTreeMap<usize,i32>>,_uses:Mutex<BTreeMap<usize,i32>>,
}
impl Tracer{
    /// Original monitor/flag/provider/buffer/reset precede the three empty maps.
    pub fn new(code:&Reference)->Arc<Self>{
        Arc::new_cyclic(|same|{
            let enabled_lock=Monitor::new();
            let active=Mutex::new(false);
            let provider=reference(Arc::new(NanoProvider{_tracer:same.clone()}));
            let removed=reference(Arc::new(RemovalConsumer{_tracer:same.clone()}));
            let buffer=TraceBuffer::with_provider(15*1024,&provider,&removed,code);
            Self{_enabled_lock:enabled_lock,_active:active,_buffer:buffer,
                _removed:Mutex::new(BTreeMap::new()),_handler_ids:Mutex::new(BTreeMap::new()),
                _uses:Mutex::new(BTreeMap::new())}
        })
    }
}
fn reference<T>(owner:Arc<T>)->Reference{
    unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(),retain::<T>,release::<T>) }
}
// API: C:com.android.internal.util.TraceBuffer#<init>(int,ProtoProvider,Consumer)
unsafe extern "C" fn retain<T>(data:*const c_void){Arc::increment_strong_count(data.cast::<T>());}
// API: C:com.android.internal.util.TraceBuffer#<init>(int,ProtoProvider,Consumer)
unsafe extern "C" fn release<T>(data:*const c_void){drop(Arc::from_raw(data.cast::<T>()));}
