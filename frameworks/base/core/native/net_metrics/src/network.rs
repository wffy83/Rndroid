// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkMetrics/ConnectStats/DnsEvent. Netd's original monitor serializes these fields.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_int_array::IntArray;
use crate::native_sparse_int_array::SparseIntArray;
use crate::native_token_bucket::TokenBucket;
use std::{ffi::c_void,sync::{Arc,Mutex}};

#[derive(Clone)]
struct Metric{sum:f64,max:f64,count:i32}
impl Metric{
    fn new()->Self{Self{sum:0.0,max:f64::from_bits(1),count:0}}
    fn count(&mut self,value:f64,n:i32){self.count=self.count.wrapping_add(n);self.sum+=value;
        // Values on this selected integral statistics path are never NaN.
        self.max=self.max.max(value);}
    fn merge(&mut self,other:&Self){self.count=self.count.wrapping_add(other.count);self.sum+=other.sum;self.max=self.max.max(other.max);}
}
/// The same per-network pending/running summary, including the original merge's five metrics.
#[derive(Clone)]
pub struct Summary{net_id:i32,transports:i64,dns_latency:Metric,dns_error:Metric,connect_latency:Metric,
    connect_error:Metric,tcp_loss:Metric,rtt_us:Metric,sent_ack_ms:Metric}
impl Summary{
    fn new(net_id:i32,transports:i64)->Self{Self{net_id,transports,dns_latency:Metric::new(),dns_error:Metric::new(),
        connect_latency:Metric::new(),connect_error:Metric::new(),tcp_loss:Metric::new(),rtt_us:Metric::new(),sent_ack_ms:Metric::new()}}
    fn merge(&mut self,other:&Self){self.dns_latency.merge(&other.dns_latency);self.dns_error.merge(&other.dns_error);
        self.connect_latency.merge(&other.connect_latency);self.connect_error.merge(&other.connect_error);self.tcp_loss.merge(&other.tcp_loss);}
    /// Original associated Network id.
    pub fn net_id(&self)->i32{self.net_id}
    /// Original associated transport bitmap, not recomputed at snapshot readout.
    pub fn transports(&self)->i64{self.transports}
}
struct DnsEvent{event_count:i32,success_count:i32,event_types:Vec<i8>,return_codes:Vec<i8>,latencies:Vec<i32>}
fn array<T:Clone>(length:i32,zero:T)->Result<Vec<T>,CallbackFailure>{
    if length<0{return Err(native_throwable_sdk::negative_array_size_message(Some(&length.to_string().to_utf16_vec())));}
    let mut result=Vec::new();result.try_reserve_exact(length as usize).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    result.resize(length as usize,zero);Ok(result)
}
fn copy_array<T:Clone>(source:&[T],length:i32,zero:T)->Result<Vec<T>,CallbackFailure>{
    let mut result=array(length,zero)?;let count=source.len().min(result.len());result[..count].clone_from_slice(&source[..count]);Ok(result)
}
impl DnsEvent{
    fn new()->Result<Self,CallbackFailure>{Ok(Self{event_count:0,success_count:0,event_types:array(100,0)?,return_codes:array(100,0)?,latencies:array(100,0)?})}
    fn add(&mut self,event_type:i32,return_code:i32,latency:i32)->Result<bool,CallbackFailure>{
        let event_type=event_type as i8;let return_code=return_code as i8;let success=return_code==0;
        if self.event_count>=20000{return Ok(success);}
        if self.event_count==self.event_types.len() as i32{let length=(1.4*f64::from(self.event_count)) as i32;
            // Original three assignments are separate: a later OOME does not roll back an earlier array.
            self.event_types=copy_array(&self.event_types,length,0)?;
            self.return_codes=copy_array(&self.return_codes,length,0)?;
            self.latencies=copy_array(&self.latencies,length,0)?;
        }
        // A previous resize may have committed only its earlier arrays before
        // OOME. Each original array store checks that array, in source order;
        // later failure preserves earlier writes and leaves both counts alone.
        let index=self.event_count;
        let length=self.event_types.len();
        *self.event_types.get_mut(index as usize).ok_or_else(||
            native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("length={length}; index={index}").to_utf16_vec())))?=event_type;
        let length=self.return_codes.len();
        *self.return_codes.get_mut(index as usize).ok_or_else(||
            native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("length={length}; index={index}").to_utf16_vec())))?=return_code;
        let length=self.latencies.len();
        *self.latencies.get_mut(index as usize).ok_or_else(||
            native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("length={length}; index={index}").to_utf16_vec())))?=latency;
        self.event_count=self.event_count.wrapping_add(1);
        if success{self.success_count=self.success_count.wrapping_add(1);}Ok(success)
    }
}
struct ConnectStats{errnos:SparseIntArray,latencies:IntArray,latency_bucket:Arc<Mutex<TokenBucket>>,
    event_count:i32,connect_count:i32,blocking_count:i32,ipv6_count:i32}
impl ConnectStats{
    fn new(bucket:Arc<Mutex<TokenBucket>>)->Result<Self,CallbackFailure>{Ok(Self{errnos:SparseIntArray::try_new()?,latencies:IntArray::new(),
        latency_bucket:bucket,event_count:0,connect_count:0,blocking_count:0,ipv6_count:0})}
    fn nonblocking(errno:i32)->bool{errno==libc::EINPROGRESS||errno==libc::EALREADY}
    fn add(&mut self,errno:i32,latency:i32,address:Option<&[u16]>)->Result<bool,CallbackFailure>{
        self.event_count=self.event_count.wrapping_add(1);let success=errno==0||Self::nonblocking(errno);
        if success{self.connect_count=self.connect_count.wrapping_add(1);
            if !Self::nonblocking(errno){self.blocking_count=self.blocking_count.wrapping_add(1);}
            let address=address.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if address.contains(&(b':' as u16)){self.ipv6_count=self.ipv6_count.wrapping_add(1);}
            if Self::nonblocking(errno){return Ok(true);}
            if !self.latency_bucket.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(){return Ok(true);}
            if self.latencies.size()<20000{self.latencies.add(latency)?;}
        }else{let count=self.errnos.get(errno,0).wrapping_add(1);self.errnos.put(errno,count)?;}
        Ok(success)
    }
}
/// One original network's statistics and pending summary. All mutation is by the Netd authority.
pub struct NetworkMetrics{net_id:i32,transports:i64,connect:ConnectStats,dns:DnsEvent,summary:Summary,pending:Option<Arc<Mutex<Summary>>>}
impl NetworkMetrics{
    /// Original constructor order: ConnectStats, DnsEvent(initial100), then Summary.
    pub fn new(net_id:i32,transports:i64,bucket:Arc<Mutex<TokenBucket>>)->Result<Self,CallbackFailure>{
        let connect=ConnectStats::new(bucket)?;let dns=DnsEvent::new()?;
        Ok(Self{net_id,transports,connect,dns,summary:Summary::new(net_id,transports),pending:None})
    }
    /// Captured transport bitmap used to detect a network's transport transition.
    pub fn transports(&self)->i64{self.transports}
    fn pending(&mut self)->Arc<Mutex<Summary>>{self.pending.get_or_insert_with(||Arc::new(Mutex::new(Summary::new(self.net_id,self.transports)))).clone()}
    /// Removes the same pending object before merging it into the running summary.
    pub fn take_pending(&mut self)->Option<Arc<Mutex<Summary>>>{let pending=self.pending.take();if let Some(pending)=&pending{
        self.summary.merge(&pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner));}pending}
    /// Original byte narrowing, capped raw batch and summary updates.
    pub fn add_dns(&mut self,event_type:i32,return_code:i32,latency:i32)->Result<(),CallbackFailure>{
        self.pending();let success=self.dns.add(event_type,return_code,latency)?;let pending=self.pending();
        let mut pending=pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.dns_latency.count(f64::from(latency),1);pending.dns_error.count(if success{0.0}else{1.0},1);Ok(())
    }
    /// Original success/errno counts, shared latency bucket and summary update order.
    pub fn add_connect(&mut self,errno:i32,latency:i32,address:Option<&[u16]>)->Result<(),CallbackFailure>{
        self.pending();let success=self.connect.add(errno,latency,address)?;let pending=self.pending();
        let mut pending=pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.connect_error.count(if success{0.0}else{1.0},1);
        if ConnectStats::nonblocking(errno){pending.connect_latency.count(f64::from(latency),1);}Ok(())
    }
    /// Same per-entry TCP poll accumulation, including the original sent subcount.
    pub fn add_tcp(&mut self,sent:i32,lost:i32,rtt:i32,sent_ack:i32){let pending=self.pending();
        let mut pending=pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.tcp_loss.count(f64::from(lost),sent);pending.rtt_us.count(f64::from(rtt),1);pending.sent_ack_ms.count(f64::from(sent_ack),1);}
}
/// Same pending Summary allocation retained by the original snapshot ArrayList.
pub fn summary_reference(value:&Arc<Mutex<Summary>>)->native_application_abi::Reference{
    unsafe { native_application_abi::Reference::from_raw_parts(Arc::into_raw(value.clone()).cast(),retain_summary,release_summary) }
}
// API: C:java.lang.Object#<init>()
unsafe extern "C" fn retain_summary(value:*const c_void){Arc::increment_strong_count(value.cast::<Mutex<Summary>>());}
// API: C:java.lang.Object#<init>()
unsafe extern "C" fn release_summary(value:*const c_void){drop(Arc::from_raw(value.cast::<Mutex<Summary>>()));}
