// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobParameters' Android 14 Parcel order and callback identity for reached JobService jobs.
//! Non-null ClipData and triggered Uri payloads require their original owners; decoding those
//! shapes fails explicitly instead of dropping grants or content-trigger identities.

use binder::{binder_impl::BorrowedParcel, SpIBinder, StatusCode};
use crate::native_bundle::Bundle;
use crate::native_job_callback_client::JobCallback;
use native_network_client::Network;
use crate::native_persistable_bundle::PersistableBundle;
use std::{ops::Deref, sync::{Arc, Mutex}};

#[derive(Clone)]
/// The same original parameter object, including mutable stop reasons and network.
pub struct JobParameters(Arc<ParameterObject>);
struct ParameterObject { fields: JobParametersFields, state: Mutex<ParameterState> }
struct ParameterState {
    network: Option<Network>, stop_reason: i32, internal_stop_reason: i32,
    debug_stop_reason: Option<String>,
}
impl Deref for JobParameters {
    type Target = JobParametersFields;
    fn deref(&self) -> &Self::Target { &self.0.fields }
}

/// Immutable constructor fields of one original JobParameters object.
pub struct JobParametersFields {
    /// JobInfo ID within the calling UID and namespace.
    pub job_id: i32,
    /// Nullable JobScheduler namespace; null is the default namespace.
    pub namespace: Option<String>,
    /// Persistent application extras supplied when the job was scheduled.
    pub extras: PersistableBundle,
    /// Original nullable transient Bundle, including its lazy Parcel payload.
    pub transient_extras: Option<Bundle>,
    /// JobServiceContext's per-execution IJobCallback Binder identity.
    pub callback: Option<JobCallback>,
    /// Whether the execution began after its override deadline elapsed.
    pub override_deadline_expired: bool,
    /// Whether this execution is treated as expedited by JobScheduler.
    pub is_expedited: bool,
    /// Whether this execution is treated as user-initiated by JobScheduler.
    pub is_user_initiated: bool,
    /// `None` is a null Uri array; `Some(())` is the distinct empty Uri array.
    pub triggered_content_uris_empty: Option<()>,
    /// Nullable content authority array, preserving nullable entries and order.
    pub triggered_content_authorities: Option<Vec<Option<String>>>,
}

impl JobParameters {
    /// Same resident parameter allocation through only its original public API projections.
    pub fn sdk_reference(&self) -> native_job_service_sdk_abi::JobParametersReference {
        use native_application_abi::Reference;
        use std::ffi::c_void;
        // API: M:android.app.job.JobParameters#getJobId()
        unsafe extern "C" fn retain(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<ParameterObject>());
        }
        // API: M:android.app.job.JobParameters#getJobId()
        unsafe extern "C" fn release(data: *const c_void) {
            Arc::decrement_strong_count(data.cast::<ParameterObject>());
        }
        // API: M:android.app.job.JobParameters#getJobId()
        unsafe extern "C" fn job_id(data: *const c_void) -> i32 {
            (*data.cast::<ParameterObject>()).fields.job_id
        }
        // API: M:android.app.job.JobParameters#getExtras()
        unsafe extern "C" fn extras(data: *const c_void, output: *mut Reference) {
            output.write((*data.cast::<ParameterObject>()).fields.extras.as_reference());
        }
        native_job_service_sdk_abi::JobParametersReference { object: unsafe { Reference::from_raw_parts(
            Arc::into_raw(self.0.clone()).cast(), retain, release ) }, job_id, extras }
    }
    /// Constructs the original object; clones retain it rather than copying mutable fields.
    pub fn new(fields: JobParametersFields, network: Option<Network>) -> Self {
        Self(Arc::new(ParameterObject { fields, state: Mutex::new(ParameterState {
            network, stop_reason: 0, internal_stop_reason: -1, debug_stop_reason: None,
        }) }))
    }
    /// Original getNetwork, retaining the selected Network owner lease.
    pub fn network(&self) -> Option<Network> {
        self.0.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).network.clone()
    }
    /// Original setNetwork updates the object also retained by a local Service.
    pub fn set_network(&self, network: Option<Network>) {
        self.0.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).network = network;
    }
    /// Original getStopReason.
    pub fn stop_reason(&self) -> i32 {
        self.0.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).stop_reason
    }
    /// Original getInternalStopReasonCode.
    pub fn internal_stop_reason(&self) -> i32 {
        self.0.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).internal_stop_reason
    }
    /// Original nullable getDebugStopReason.
    pub fn debug_stop_reason(&self) -> Option<String> {
        self.0.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).debug_stop_reason.clone()
    }
    /// Updates the original three stop fields together without holding a lock through callbacks.
    pub fn set_stop_reason(&self, public: i32, internal: i32, debug: Option<String>) {
        let mut state = self.0.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.stop_reason = public; state.internal_stop_reason = internal;
        state.debug_stop_reason = debug;
    }
    /// Reads one Parcelable body after the AIDL typed-object presence marker.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let job_id = parcel.read()?;
        let namespace = parcel.read()?;
        let extras = PersistableBundle::read_nullable(parcel)?.ok_or(StatusCode::BAD_VALUE)?;
        let transient_extras = Bundle::read_nullable(parcel)?;
        // Original ClipData presence marker; a non-null value cannot be silently skipped,
        // since it carries Uri grants as well as serialized content.
        if parcel.read::<i32>()? != 0 { return Err(StatusCode::BAD_VALUE); }
        let callback = parcel.read::<Option<SpIBinder>>()?.map(JobCallback::new);
        let override_deadline_expired = parcel.read::<i32>()? == 1;
        let is_expedited = parcel.read()?;
        let is_user_initiated = parcel.read()?;
        let uri_count: i32 = parcel.read()?;
        let triggered_content_uris_empty = match uri_count {
            -1 => None,
            0 => Some(()),
            _ => return Err(StatusCode::BAD_VALUE),
        };
        let authority_count: i32 = parcel.read()?;
        let triggered_content_authorities = if authority_count == -1 {
            None
        } else if authority_count >= 0 {
            let mut values = Vec::new();
            for _ in 0..authority_count { values.push(parcel.read()?); }
            Some(values)
        } else {
            return Err(StatusCode::BAD_VALUE);
        };
        let network = if parcel.read::<i32>()? != 0 {
            Some(Network::read_from_parcel(parcel)?)
        } else { None };
        let params = Self::new(JobParametersFields {
            job_id, namespace, extras, transient_extras, callback,
            override_deadline_expired, is_expedited, is_user_initiated,
            triggered_content_uris_empty, triggered_content_authorities,
        }, network);
        params.set_stop_reason(parcel.read()?, parcel.read()?, parcel.read()?);
        Ok(params)
    }

    /// Writes one Parcelable body after the caller's typed-object presence marker.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        parcel.write(&self.job_id)?;
        parcel.write(&self.namespace)?;
        PersistableBundle::write_nullable(parcel, Some(&self.extras))?;
        Bundle::write_nullable(parcel, self.transient_extras.as_ref())?;
        parcel.write(&0i32)?; // Actual null ClipData, not an omitted field.
        parcel.write(&self.callback.as_ref().map(|callback| callback.as_binder().clone()))?;
        parcel.write(&i32::from(self.override_deadline_expired))?;
        parcel.write(&self.is_expedited)?;
        parcel.write(&self.is_user_initiated)?;
        parcel.write(&if self.triggered_content_uris_empty.is_some() { 0i32 } else { -1i32 })?;
        match &self.triggered_content_authorities {
            None => parcel.write(&-1i32)?,
            Some(authorities) => {
                parcel.write(&(authorities.len() as i32))?;
                for authority in authorities { parcel.write(authority)?; }
            },
        }
        if let Some(network) = &self.network() {
            parcel.write(&1i32)?;
            network.write_to_parcel(parcel)?;
        } else { parcel.write(&0i32)?; }
        parcel.write(&self.stop_reason())?;
        parcel.write(&self.internal_stop_reason())?;
        parcel.write(&self.debug_stop_reason())
    }
}
