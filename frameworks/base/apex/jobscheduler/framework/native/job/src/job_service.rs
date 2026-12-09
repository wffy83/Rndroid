// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/framework/java/android/app/job/JobService.java
// Copyright (C) 2014 The Android Open Source Project

//! Android 14 IJobService's one-way start/stop Binder wire. JobServiceEngine's application
//! main-Looper hop belongs to the concrete JobService owner, not to this transport.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION,
    FLAG_ONEWAY};
use binder::{declare_binder_interface, BinderFeatures, ExceptionCode, Interface, SpIBinder,
    Status, StatusCode, Strong};
use native_binder_death::proxy;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
pub use crate::native_job_parameters_client::JobParameters;
/// Original per-Service lazy engine and its main-Looper callback dispatch.
pub mod job_service_engine;
pub use job_service_engine::{JobServiceCallbacks, JobServiceEngine};
mod job_service_sdk_owner;

const DESCRIPTOR: &str = "android.app.job.IJobService";
const START: u32 = FIRST_CALL_TRANSACTION;
const STOP: u32 = FIRST_CALL_TRANSACTION + 1;
const NETWORK: u32 = FIRST_CALL_TRANSACTION + 2;

/// JobServiceEngine's original one-way Binder ingress, implemented by the concrete Service.
pub trait IJobService: Interface {
    /// Binder thread must post to the original app main Handler before calling onStartJob.
    fn start_job(&self, params: JobParameters) -> binder::Result<()>;
    /// Binder thread must post to the same Handler before calling onStopJob.
    fn stop_job(&self, params: JobParameters) -> binder::Result<()>;
    /// Posts the latest network-change parameters to the same original main Handler.
    fn on_network_changed(&self, params: JobParameters) -> binder::Result<()>;
}

declare_binder_interface! {
    IJobService[DESCRIPTOR] {
        native: BnJobService(on_transact), proxy: BpJobService {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IJobService for Binder<BnJobService> {
    fn start_job(&self, params: JobParameters) -> binder::Result<()> {
        self.0.start_job(params)
    }
    fn stop_job(&self, params: JobParameters) -> binder::Result<()> {
        self.0.stop_job(params)
    }
    fn on_network_changed(&self, params: JobParameters) -> binder::Result<()> {
        self.0.on_network_changed(params)
    }
}

/// The concrete SyncJobService/APP Service owns the Binder identity and Handler.
pub fn new_binder(service: impl IJobService + 'static) -> SpIBinder {
    BnJobService::new_binder(service, BinderFeatures::default()).as_binder()
}

#[derive(Clone)]
/// Oneway proxy to one bound JobService's IJobService Binder.
pub struct JobService { binder: SpIBinder, local: Option<Strong<dyn IJobService>> }
impl JobService {
    /// Retains the Binder received from the matching ServiceConnection generation.
    pub fn from_binder(binder: SpIBinder) -> Self {
        // queryLocalInterface checks only the local class; never associateClass or
        // issue a descriptor IPC before the original method call.
        let local: Option<Strong<dyn IJobService>> = Binder::<BnJobService>::try_from(binder.clone()).ok()
            .map(|local| Strong::<dyn IJobService>::new(Box::new(local)));
        Self { binder, local }
    }
    /// Borrows the exact bound service identity; this proxy does not own Service binding.
    pub fn as_binder(&self) -> &SpIBinder { &self.binder }
    /// Sends one original oneway startJob typed Parcelable transaction.
    pub fn start_job(&self, params: &JobParameters) -> binder::Result<()> {
        match &self.local { Some(local) => local.start_job(params.clone()),
            None => send(&self.binder, START, params) }
    }
    /// Sends one original oneway stopJob typed Parcelable transaction.
    pub fn stop_job(&self, params: &JobParameters) -> binder::Result<()> {
        match &self.local { Some(local) => local.stop_job(params.clone()),
            None => send(&self.binder, STOP, params) }
    }
    /// Original oneway onNetworkChanged, with direct dispatch for the same local endpoint.
    pub fn on_network_changed(&self, params: &JobParameters) -> binder::Result<()> {
        match &self.local { Some(local) => local.on_network_changed(params.clone()),
            None => send(&self.binder, NETWORK, params) }
    }
}
fn send(target: &SpIBinder, code: u32, params: &JobParameters) -> binder::Result<()> {
    proxy::transact_with_descriptor(target, &DESCRIPTOR.to_utf16_vec(),
        code, FLAG_ONEWAY, false, |mut parcel| {
            parcel.write(&1i32)?;
            params.write_to_parcel(&mut parcel)
        })?;
    Ok(())
}
impl IJobService for BpJobService {
    fn start_job(&self, params: JobParameters) -> binder::Result<()> {
        send(&self.binder, START, &params)
    }
    fn stop_job(&self, params: JobParameters) -> binder::Result<()> {
        send(&self.binder, STOP, &params)
    }
    fn on_network_changed(&self, params: JobParameters) -> binder::Result<()> {
        send(&self.binder, NETWORK, &params)
    }
}

fn endpoint(code: u32) -> Option<Endpoint> {
    let method_name = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => "startJob", 1 => "stopJob", 2 => "onNetworkChanged",
        3 => "getTransferredDownloadBytes", 4 => "getTransferredUploadBytes",
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.app.job.JobServiceEngine$JobInterface",
        method_name, transaction_code: code as i32, trace_name: None })
}
extern "C" fn before_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void)
    -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework_binder_dispatch_client::preopen(endpoint, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
fn on_transact(service: &dyn IJobService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut transaction = Transaction::enter(endpoint)?;
    let result = (|| {
        if !matches!(code, START | STOP | NETWORK) {
            // These require JobWorkItem/network change consumers. Oneway methods have no
            // reply channel: report the unsupported path locally, never acknowledge it.
            return transaction.recover_service_failure(&Status::new_exception_str(
                ExceptionCode::ILLEGAL_STATE,
                Some(&format!("IJobService {} has no admitted Native consumer",
                    endpoint.method_name))), reply);
        }
        let params = match (|| {
            if data.read::<i32>()? == 0 { return Err(StatusCode::BAD_VALUE); }
            JobParameters::read_from_parcel(data)
        })() {
            Ok(params) => params,
            Err(error) => return transaction.recover_parcel_decode_failure(error, reply),
        };
        if data.get_data_position() != data.get_data_size() {
            return transaction.recover_parcel_decode_failure(StatusCode::BAD_VALUE, reply);
        }
        let result = match code {
            START => service.start_job(params),
            STOP => service.stop_job(params),
            NETWORK => service.on_network_changed(params),
            _ => unreachable!(),
        };
        match result {
            Ok(()) => Ok(()),
            Err(error) => transaction.recover_service_failure(&error, reply),
        }
    })();
    transaction.finish(data, reply);
    result
}
