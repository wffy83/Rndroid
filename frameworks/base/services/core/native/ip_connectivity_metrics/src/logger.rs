// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IpConnectivityMetrics.LoggerImpl LocalService, not a separate metrics owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{DefaultNetworkMetrics,IpConnectivityMetrics,Result};
use native_framework::native_local_services::LocalService;
use std::{ffi::c_void,sync::Arc};
const NAME:&str="com.android.server.connectivity.IpConnectivityMetrics$Logger";
struct LoggerImpl{owner:Arc<IpConnectivityMetrics>}
#[repr(C)]
struct Table{defaults:unsafe fn(*mut c_void)->Arc<DefaultNetworkMetrics>}
static TABLE:Table=Table{defaults};
unsafe fn defaults(data:*mut c_void)->Arc<DefaultNetworkMetrics>{
    (&*data.cast::<LoggerImpl>()).owner.defaults.clone()
}
pub(super) fn publish(owner:Arc<IpConnectivityMetrics>)->Result<()>{
    let logger=Arc::new(LoggerImpl{owner});
    let result=unsafe{native_framework::native_local_services::add_service_owned(
        NAME,logger,(&TABLE as *const Table).cast())};
    if result==0{Ok(())}else{Err(native_throwable_sdk::illegal_state_message(Some(
        &"Overriding service registration".to_utf16_vec()
    )))}
}
/// An acquired reference to the original published LoggerImpl and same service.
/// No snapshot, second default-network monitor or independent static slot is created.
pub struct Logger{original:LocalService}
impl Logger{
    /// Original LocalServices.getService(Logger.class), including a genuine absent result.
    pub fn get()->Option<Self>{LocalService::get(NAME).map(|original|Self{original})}
    /// Same DefaultNetworkMetrics member of the actual publishing IpConnectivityMetrics.
    pub fn default_network_metrics(&self)->Arc<DefaultNetworkMetrics>{
        unsafe{(self.original.table::<Table>().defaults)(self.original.context())}
    }
}
