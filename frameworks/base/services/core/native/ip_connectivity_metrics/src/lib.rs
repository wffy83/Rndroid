// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IpConnectivityMetrics lifecycle, two Binder authorities and Local Logger.
//! Metrics state stays in these original SS owners; no new thread or central logger.
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod buffer;
mod default_network_metrics;
mod netd;
mod logger;
pub use default_network_metrics::DefaultNetworkMetrics;
use buffer::MetricsBuffer;
use netd::NetdEventListenerService;
use native_application_abi::Reference;
use native_framework::{native_context_impl::NativeApplicationContext,
    native_net_metrics::{connmetrics,netd_callback::Callback,ConnectivityMetricsEvent},
    native_network_stack};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use crate::native_system_service::{SystemService,SystemServicePhaseFailure,PHASE_SYSTEM_SERVICES_READY};
use std::{ffi::c_void,sync::{Arc,Mutex,MutexGuard,Weak}};
type Result<T>=std::result::Result<T,CallbackFailure>;
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}

/// The original SystemService allocation. Its Impl metadata only weakly captures
/// this owner; its published Impl Binder and Local Logger independently retain it.
pub struct IpConnectivityMetrics{
    context:NativeApplicationContext,
    implementation:connmetrics::Stub,
    netd:Mutex<Option<Arc<NetdEventListenerService>>>,
    buffer:MetricsBuffer,
    defaults:Arc<DefaultNetworkMetrics>,
    original:Weak<Self>,
}
impl IpConnectivityMetrics{
    /// Same original known SystemServer constructor declaration.
    pub const CLASS_NAME:&'static str="com.android.server.connectivity.IpConnectivityMetrics";
    /// Original super Context, mLock, Impl, event fields/bucket and DefaultNetworkMetrics,
    /// followed by capacityGetter and initBuffer; failures do not roll back prior effects.
    pub fn new(context:NativeApplicationContext)->Result<Arc<Self>>{
        let monitor=Monitor::new();
        let body=Arc::new(Impl{owner:Mutex::new(Weak::new())});
        // Actual declaring functions stay loaded with the original platform
        // framework-connectivity dependency through callback and release RETURN.
        let implementation=connmetrics::Stub::new(body.clone(),connmetrics::DeclaredCreators{
            properties:|input|native_framework::native_connectivity_network_values::
                LinkProperties::create_from_parcel(input).map(|value|value.parcelable()),
            capabilities:native_framework::native_network_request::read_capabilities_parcelable,
        });
        let buffer=MetricsBuffer::initialize_fields(monitor)?;
        let defaults=DefaultNetworkMetrics::new()?;
        let owner=Arc::new_cyclic(|original|Self{context,implementation,netd:Mutex::new(None),
            buffer,defaults,original:original.clone()});
        *lock(&body.owner)=Arc::downgrade(&owner);
        // Capacity is read at this real constructor point, not deferred until publication.
        owner.buffer.initialize(&owner.context)?;
        Ok(owner)
    }
    fn phase(&self,phase:i32)->Result<()>{
        if phase!=PHASE_SYSTEM_SERVICES_READY{return Ok(());}
        let netd=NetdEventListenerService::new(&self.context)?;
        let retired=lock(&self.netd).replace(netd.clone());drop(retired);
        // Original assignment precedes the first publication. A later failure
        // neither unregisters the already accepted CM callback nor retracts a service.
        let implementation=self.implementation.as_binder()?;
        native_framework::native_framework_service_manager::add_service_original(
            &"connmetrics".to_utf16_vec(),&implementation)?;
        let listener=netd.as_binder()?;
        native_framework::native_framework_service_manager::add_service_original(
            &"netd_listener".to_utf16_vec(),&listener)?;
        let owner=self.original.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        logger::publish(owner)
    }
}
impl SystemService for IpConnectivityMetrics{
    fn name(&self)->&'static str{Self::CLASS_NAME}
    // DBG=false makes the original onStart empty; all publication is in phase500.
    fn on_start(&self)->std::result::Result<(),String>{Ok(())}
    fn on_start_typed(&self)->std::result::Result<(),SystemServicePhaseFailure>{Ok(())}
    fn on_boot_phase(&self,phase:i32)->std::result::Result<(),String>{
        self.phase(phase).map_err(|error|error.to_string())
    }
    fn on_boot_phase_typed(&self,phase:i32)->std::result::Result<(),SystemServicePhaseFailure>{
        self.phase(phase).map_err(SystemServicePhaseFailure::Original)
    }
}
struct Impl{owner:Mutex<Weak<IpConnectivityMetrics>>}
impl Impl{
    fn owner(&self)->Result<Arc<IpConnectivityMetrics>>{
        lock(&self.owner).upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn check_listener_permission()->Result<()>{
        let uid=native_binder_process::BinderTransactionContext::capture().calling_uid();
        if uid==1000{return Ok(());}
        Err(native_throwable_sdk::security_message(Some(
            &format!("Uid {uid} has no permission to listen for netd events.").to_utf16_vec()
        )))
    }
}
impl connmetrics::Handler for Impl{
    fn root(&self)->Result<Reference>{self.owner().map(reference)}
    fn log(&self,event:Option<Arc<ConnectivityMetricsEvent>>)->Result<i32>{
        let owner=self.owner()?;
        native_network_stack::check_network_stack_permission(&owner.context)?;
        owner.buffer.append(event)
    }
    fn validity(&self,valid:bool)->Result<()>{
        let owner=self.owner()?;
        native_network_stack::check_network_stack_permission(&owner.context)?;
        owner.defaults.log_validity(native_system_clock_client::elapsed_realtime(),valid);Ok(())
    }
    fn default_event(&self,event:connmetrics::DefaultEvent)->Result<()>{
        let owner=self.owner()?;
        native_network_stack::check_network_stack_permission(&owner.context)?;
        owner.defaults.log_event(native_system_clock_client::elapsed_realtime(),&event)
    }
    fn add_callback(&self,caller:i32,callback:Option<Callback>)->Result<bool>{
        Self::check_listener_permission()?;
        let owner=self.owner()?;let listener=lock(&owner.netd).clone();
        Ok(listener.map_or(false,|listener|listener.add_callback(caller,callback)))
    }
    fn remove_callback(&self,caller:i32)->Result<bool>{
        Self::check_listener_permission()?;
        let owner=self.owner()?;let listener=lock(&owner.netd).clone();
        Ok(listener.map_or(true,|listener|listener.remove_callback(caller)))
    }
}
fn reference(owner:Arc<IpConnectivityMetrics>)->Reference{
    unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(),retain,release) }
}
// API: C:java.lang.Object#<init>()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<IpConnectivityMetrics>());}
// API: C:java.lang.Object#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<IpConnectivityMetrics>()));}
