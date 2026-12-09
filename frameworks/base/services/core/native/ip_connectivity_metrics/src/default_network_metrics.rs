// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DefaultNetworkMetrics state/monitor and the same Framework event objects.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use native_framework::{native_ring_buffer::RingBuffer,
    native_net_metrics::{DefaultNetworkEvent,default_event_reference},native_system_clock_client};
use native_core_oj::native_array_list::{ArrayList,Element};
use native_monitor_client::Monitor;
use std::sync::{Arc,Mutex};
use super::{Result,lock};
struct Fields{current:Arc<Mutex<DefaultNetworkEvent>>,valid:bool,last_validation:i64,last_transports:i32}
/// The one DefaultNetworkMetrics published by IpConnectivityMetrics.Logger.
pub struct DefaultNetworkMetrics{creation_time_ms:i64,monitor:Monitor,events:Arc<ArrayList>,
    event_log:Mutex<RingBuffer<Arc<Mutex<DefaultNetworkEvent>>>>,fields:Mutex<Fields>}
impl DefaultNetworkMetrics{
    pub(super) fn new()->Result<Arc<Self>>{
        let creation_time_ms=native_system_clock_client::elapsed_realtime();
        let events=ArrayList::new();let event_log=RingBuffer::new(64)?;
        let mut current=DefaultNetworkEvent::new(creation_time_ms);
        // Original newDefaultNetwork assigns durationMs=timeMs, not zero, until its later update.
        current.duration_ms=creation_time_ms;
        Ok(Arc::new(Self{creation_time_ms,monitor:Monitor::new(),events,event_log:Mutex::new(event_log),
            fields:Mutex::new(Fields{current:Arc::new(Mutex::new(current)),valid:false,last_validation:0,last_transports:0})}))
    }
    /// Original immutable elapsedRealtime captured before the constructor's other fields.
    pub fn creation_time_ms(&self)->i64{self.creation_time_ms}
    /// Original synchronized validation transition and validated-time accumulation.
    pub fn log_validity(&self,time_ms:i64,valid:bool){let _monitor=self.monitor.enter();
        let (was_valid,current,last)={let fields=lock(&self.fields);(fields.valid,fields.current.clone(),fields.last_validation)};
        if !valid&&was_valid{lock(&self.fields).valid=false;let mut current=lock(&current);
            current.validated_ms=current.validated_ms.wrapping_add(time_ms.wrapping_sub(last));}
        let mut fields=lock(&self.fields);if valid&&!fields.valid{fields.valid=true;fields.last_validation=time_ms;}
    }
    /// Original old-event logging followed by creation/commit of the new event.
    /// Positive LinkProperties still requires its actual owner readout; all
    /// preceding original event/validation mutations remain committed on failure.
    pub fn log_event(&self,time_ms:i64,value:&native_framework::native_net_metrics::connmetrics::DefaultEvent)->Result<()>{
        let _monitor=self.monitor.enter();
        let (valid,last,current,transports)={let fields=lock(&self.fields);
            (fields.valid,fields.last_validation,fields.current.clone(),fields.last_transports)};
        {let mut event=lock(&current);if valid{event.validated_ms=event.validated_ms.wrapping_add(time_ms.wrapping_sub(last));}
            event.update_duration(time_ms);event.previous_transports=transports;}
        if let Some(network)=&value.previous{
            Self::fill_link_info(&current,network,value.previous_properties.as_ref(),value.previous_capabilities.as_ref())?;
            lock(&current).final_score=value.previous_score;
        }
        let old_transports=lock(&current).transports;if old_transports!=0{lock(&self.fields).last_transports=old_transports;}
        let reference=default_event_reference(&current);
        let element=unsafe{Element::new_with_original_identity(reference,Arc::as_ptr(&current)as usize as u64)};
        // Core's original add may change modCount/grow then throw. The old event/field
        // remains independently retained across that failure; no rollback or ring append.
        self.events.add(Some(element))?;
        let retired=lock(&self.event_log).append(Some(current));drop(retired);
        let mut next=DefaultNetworkEvent::new(time_ms);next.duration_ms=time_ms;
        let next=Arc::new(Mutex::new(next));
        if let Some(network)=&value.network{
            Self::fill_link_info(&next,network,value.properties.as_ref(),value.capabilities.as_ref())?;
            lock(&next).initial_score=value.score;
            if value.validated{let mut fields=lock(&self.fields);fields.valid=true;fields.last_validation=time_ms;}
        }else{lock(&self.fields).valid=false;}
        let retired=std::mem::replace(&mut lock(&self.fields).current,next);drop(retired);Ok(())
    }
    fn fill_link_info(event:&Arc<Mutex<DefaultNetworkEvent>>,network:&native_network_client::Network,
        properties:Option<&native_bundle_object_client::Parcelable>,
        capabilities:Option<&native_network_request_client::NetworkCapabilities>)->Result<()>{
        lock(event).net_id=network.net_id();
        let capabilities=capabilities.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        lock(event).transports|=capabilities.transport_bits()as i32;
        let _properties=properties.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // This is the exact next lp.hasIpv4Address() read. Its original address
        // and route collections/CREATOR are not yet paired; do not fake flags
        // or roll back the already written netId/transports and old-event prefix.
        Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,"Original LinkProperties address/route metrics getters are not paired"
        )))
    }
    /// Retains original chronological event references for the diagnostic reader.
    pub fn recent_events(&self)->Result<Vec<Option<Arc<Mutex<DefaultNetworkEvent>>>>>{
        let _monitor=self.monitor.enter();lock(&self.event_log).to_array()
    }
}
