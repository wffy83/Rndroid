// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IpConnectivityMetrics mLock-protected event log, upload buffer and buckets.
//! This is part of the same service allocation, not a logger registry or second buffer owner.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use native_core_oj::native_array_list::{ArrayList,Element};
use native_framework::{native_array_map::ArrayMap,native_context_impl::NativeApplicationContext,
    native_content_settings_client::NativeSettingsIntClient,native_net_metrics::{ConnectivityMetricsEvent,
    RateLimitKey,event_reference},native_ring_buffer::RingBuffer,native_token_bucket::TokenBucket};
use native_monitor_client::Monitor;
use std::sync::{Arc,Mutex};
use super::{lock,Result};

struct Fields{
    event_log:RingBuffer<Arc<ConnectivityMetricsEvent>>,
    buffer:Option<Arc<ArrayList>>,
    dropped:i32,
    capacity:i32,
    buckets:ArrayMap<RateLimitKey,TokenBucket>,
}
pub(super) struct MetricsBuffer{monitor:Monitor,fields:Mutex<Fields>}
impl MetricsBuffer{
    // The caller allocates the original mLock before the original Impl Stub.
    // These subsequent field initializers run after that Stub and before the
    // service's DefaultNetworkMetrics/capacityGetter constructor body.
    pub(super) fn initialize_fields(monitor:Monitor)->Result<Self>{
        let event_log=RingBuffer::new(500)?;
        let mut buckets=ArrayMap::new();
        let bucket=TokenBucket::full(60000,50)?;
        buckets.try_insert(RateLimitKey::FrameworkApfProgramEvent,bucket)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        Ok(Self{monitor,fields:Mutex::new(Fields{event_log,buffer:None,dropped:0,capacity:0,buckets})})
    }
    pub(super) fn configured_capacity(context:&NativeApplicationContext)->Result<i32>{
        let resolver=context.content_resolver().map_err(|error|native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,error)))?;
        let size=NativeSettingsIntClient::from_resolver(resolver)
            .global("connectivity_metrics_buffer_size",2000)?;
        Ok(if size<=0{2000}else{size.min(20000)})
    }
    // Original initBuffer commits dropped/capacity before ArrayList(capacity).
    // A failed lookup/allocation preserves precisely that prefix and old list.
    pub(super) fn initialize(&self,context:&NativeApplicationContext)->Result<()>{
        let _monitor=self.monitor.enter();
        lock(&self.fields).dropped=0;
        let capacity=Self::configured_capacity(context)?;
        lock(&self.fields).capacity=capacity;
        let buffer=ArrayList::with_capacity(capacity)?;
        let retired={let mut fields=lock(&self.fields);fields.buffer.replace(buffer)};
        drop(retired);Ok(())
    }
    pub(super) fn append(&self,event:Option<Arc<ConnectivityMetricsEvent>>)->Result<i32>{
        let _monitor=self.monitor.enter();
        let retired=lock(&self.fields).event_log.append(event.clone());
        drop(retired);
        let (capacity,buffer)={let fields=lock(&self.fields);(fields.capacity,fields.buffer.clone())};
        let buffer=buffer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let left=capacity.wrapping_sub(buffer.size());
        let Some(event)=event else{return Ok(left);};
        // This original data.getClass point is after eventLog/left/null-event,
        // and before full-buffer/drop. Null data therefore still throws here.
        let key=event.rate_limit_key()?;
        let rate_limited={let mut fields=lock(&self.fields);match key{
            None=>false,Some(key)=>fields.buckets.get_mut(&key).map_or(false,|bucket|!bucket.get())}};
        if rate_limited{return Ok(-1);}
        if left==0{let mut fields=lock(&self.fields);fields.dropped=fields.dropped.wrapping_add(1);return Ok(0);}
        let identity=Arc::as_ptr(&event)as usize as u64;
        // Actual event allocation and counter operations are resident Framework
        // code. Optional-code Core transport carries no fake Context/payload lease.
        let element=unsafe{Element::new_with_original_identity(event_reference(&event),identity)};
        buffer.add(Some(element))?;
        Ok(left.wrapping_sub(1))
    }
}
