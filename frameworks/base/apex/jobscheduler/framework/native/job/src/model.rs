// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 JobInfo construction and Parcel body for the persisted Sync consumer.
//! Scheduling, attribution, constraints becoming satisfied, and persistence are service owners.

use crate::native_job_info::{Error, Fields, Result};
use binder::binder_impl::BorrowedParcel;
use crate::native_bundle::Bundle;
use native_network_request_client::NetworkRequest;
use crate::native_persistable_bundle::PersistableBundle;

pub(super) struct JobInfo {
    pub(super) fields: Fields,
    pub(super) service: Option<(String, String)>,
    pub(super) extras: PersistableBundle,
    pub(super) transient_extras: Option<Bundle>,
    pub(super) network: Option<NetworkRequest>,
}

pub struct Builder {
    pub(super) fields: Fields,
    pub(super) service: Option<(String, String)>,
    pub(super) extras: Option<PersistableBundle>,
    pub(super) default_empty_extras: bool,
    pub(super) transient_extras: Option<Bundle>,
    pub(super) network: Option<NetworkRequest>,
    pub(super) backoff_set: bool,
}
impl Builder {
    pub fn new(id: i32, service: Option<(&str, &str)>) -> Self {
        Self {
            fields: Fields::new(id),
            service: service.map(|(package, class)| (package.to_owned(), class.to_owned())),
            extras: None,
            default_empty_extras: true,
            transient_extras: Some(Bundle::empty()),
            network: None,
            backoff_set: false,
        }
    }
    pub fn from_job(job: &super::JobInfo) -> Self {
        let job = &job.0;
        Self {
            fields: job.fields,
            service: job.service.clone(),
            extras: Some(job.extras.clone()),
            default_empty_extras: false,
            transient_extras: job.transient_extras.clone(),
            network: job.network.clone(),
            backoff_set: false,
        }
    }
    pub fn set_required_network_type(&mut self, network_type: i32) -> Result<()> {
        use native_network_request_client::*;
        self.network = if network_type == 0 {
            None
        } else {
            let mut network = NetworkRequestBuilder::new();
            network.add_capability(NET_CAPABILITY_INTERNET)?;
            network.add_capability(NET_CAPABILITY_VALIDATED)?;
            network.remove_capability(NET_CAPABILITY_NOT_VPN)?;
            network.remove_capability(NET_CAPABILITY_NOT_RESTRICTED)?;
            match network_type {
                2 => {
                    network.add_capability(NET_CAPABILITY_NOT_METERED)?;
                }
                3 => {
                    network.add_capability(NET_CAPABILITY_NOT_ROAMING)?;
                }
                4 => {
                    network.add_transport(TRANSPORT_CELLULAR)?;
                }
                _ => {} // Original @IntDef is not a runtime rejection; unknown types use ANY.
            }
            Some(network.build())
        };
        Ok(())
    }
    pub fn set_expedited(&mut self, value: bool) {
        if value {
            self.fields.flags |= 16;
            if self.fields.priority == 300 {
                self.fields.priority = 500;
            }
        } else {
            if self.fields.priority == 500 && self.fields.flags & 16 != 0 {
                self.fields.priority = 300;
            }
            self.fields.flags &= !16;
        }
    }
    pub fn build(
        &self,
        disallow_prefetch_deadlines: bool,
        reject_negative: bool,
    ) -> Result<super::JobInfo> {
        if self.backoff_set && self.fields.constraints & 4 != 0 {
            return Err(Error::argument("An idle mode job will not respect any back-off policy, so calling setBackoffCriteria with setRequiresDeviceIdle is an error."));
        }
        // Original constructor evaluates deepCopy before enforceValidity. A null extras reference
        // fails here, after the builder's backoff/idle check, without changing the builder.
        let extras = if self.default_empty_extras {
            // The builder never exposes its default EMPTY reference. Its deepCopy creates
            // exactly this new mutable empty value; do not allocate a mutable stand-in at
            // Builder construction or expose it as the original immutable EMPTY.
            PersistableBundle::new()
        } else {
            self.extras
                .as_ref()
                .ok_or_else(|| Error::null("JobInfo extras.deepCopy"))?
                .deep_copy().map_err(Error::original)?
        };
        let transient = self
            .transient_extras
            .as_ref()
            .ok_or_else(|| Error::null("JobInfo transientExtras.deepCopy"))?;
        // This admitted builder only accepts the original empty transient bundle. Received
        // nonempty Bundle values retain their lazy payload in the Parcelable read path.
        if !transient.is_empty() {
            return Err(Error::missing(
                "Bundle.deepCopy for nonempty JobInfo transientExtras",
            ));
        }
        let job = JobInfo {
            fields: self.fields,
            service: self.service.clone(),
            extras,
            transient_extras: Some(transient.clone()),
            network: self.network.clone(),
        };
        job.validate(disallow_prefetch_deadlines, reject_negative)?;
        Ok(super::JobInfo(std::sync::Arc::new(job)))
    }
}

impl JobInfo {
    pub(super) fn validate(&self, disallow_prefetch_deadlines: bool, reject_negative: bool) -> Result<()> {
        let f = &self.fields;
        let invalid = |message: &str| Err(Error::argument(message));
        if (f.download_bytes > 0 || f.upload_bytes > 0 || f.minimum_chunk_bytes > 0)
            && self.network.is_none()
        {
            return invalid("Can't provide estimated network usage without requiring a network");
        }
        if self.network.is_some() && reject_negative {
            if f.upload_bytes != -1 && f.upload_bytes < 0 {
                return Err(Error::argument(format!(
                    "Invalid network upload bytes: {}",
                    f.upload_bytes
                )));
            }
            if f.download_bytes != -1 && f.download_bytes < 0 {
                return Err(Error::argument(format!(
                    "Invalid network download bytes: {}",
                    f.download_bytes
                )));
            }
        }
        let transfer = if f.upload_bytes == -1 {
            f.download_bytes
        } else {
            f.upload_bytes.wrapping_add(if f.download_bytes == -1 {
                0
            } else {
                f.download_bytes
            })
        };
        if f.minimum_chunk_bytes != -1 && transfer != -1 && f.minimum_chunk_bytes > transfer {
            return invalid("Minimum chunk size can't be greater than estimated network usage");
        }
        if f.minimum_chunk_bytes != -1 && f.minimum_chunk_bytes <= 0 {
            return invalid("Minimum chunk size must be positive");
        }
        if f.periodic {
            if f.max_delay != 0 {
                return invalid("Can't call setOverrideDeadline() on a periodic job.");
            }
            if f.min_latency != 0 {
                return invalid("Can't call setMinimumLatency() on a periodic job");
            }
        }
        if disallow_prefetch_deadlines && f.max_delay != 0 && f.flags & 4 != 0 {
            return invalid("Can't call setOverrideDeadline() on a prefetch job.");
        }
        if f.persisted {
            let transient = self
                .transient_extras
                .as_ref()
                .ok_or_else(|| Error::null("JobInfo transientExtras.isEmpty"))?;
            if !transient.is_empty() {
                return invalid("Can't call setTransientExtras() on a persisted job");
            }
        }
        if f.flags & 2 != 0 {
            if f.early_constraint {
                return invalid("An important while foreground job cannot have a time delay");
            }
            if f.priority != 400 && f.priority != 300 {
                return invalid("An important while foreground job must be high or default priority. Don't mark unimportant tasks as important while foreground.");
            }
        }
        let expedited = f.flags & 16 != 0;
        let user_initiated = f.flags & 32 != 0;
        match f.priority {
            500 if !expedited && !user_initiated => {
                return invalid("Only expedited or user-initiated jobs can have max priority")
            }
            400 => {
                if f.flags & 4 != 0 {
                    return invalid("Prefetch jobs cannot be high priority");
                }
                if f.periodic {
                    return invalid("Periodic jobs cannot be high priority");
                }
            }
            100 | 200 | 300 | 500 => {}
            _ => {
                return Err(Error::argument(format!(
                    "Invalid priority level provided: {}",
                    f.priority
                )))
            }
        }
        if expedited {
            if f.early_constraint {
                return invalid("An expedited job cannot have a time delay");
            }
            if f.late_constraint {
                return invalid("An expedited job cannot have a deadline");
            }
            if f.periodic {
                return invalid("An expedited job cannot be periodic");
            }
            if user_initiated {
                return invalid("An expedited job cannot be user-initiated");
            }
            if f.priority != 500 && f.priority != 400 {
                return invalid("An expedited job must be high or max priority. Don't use expedited jobs for unimportant tasks.");
            }
            if f.constraints & !8 != 0 || f.flags & !(16 | 8) != 0 {
                return invalid(
                    "An expedited job can only have network and storage-not-low constraints",
                );
            }
        }
        if f.constraints & f.preferred_constraints != 0 {
            for (flag, message) in [
                (
                    2,
                    "battery-not-low constraint cannot be both preferred and required",
                ),
                (
                    1,
                    "charging constraint cannot be both preferred and required",
                ),
                (
                    4,
                    "device idle constraint cannot be both preferred and required",
                ),
            ] {
                if f.constraints & f.preferred_constraints & flag != 0 {
                    return invalid(message);
                }
            }
            return invalid("constraints cannot be both preferred and required");
        }
        if user_initiated {
            if f.early_constraint {
                return invalid("A user-initiated job cannot have a time delay");
            }
            if f.late_constraint {
                return invalid("A user-initiated job cannot have a deadline");
            }
            if f.periodic {
                return invalid("A user-initiated job cannot be periodic");
            }
            if f.flags & 4 != 0 {
                return invalid("A user-initiated job cannot also be a prefetch job");
            }
            if f.priority != 500 {
                return invalid("A user-initiated job must be max priority.");
            }
            if (f.constraints | f.preferred_constraints) & 4 != 0 {
                return invalid("A user-initiated job cannot have a device-idle constraint");
            }
            if self.network.is_none() {
                return invalid(
                    "A user-initiated data transfer job must specify a valid network type",
                );
            }
        }
        Ok(())
    }

    pub(super) fn read(p: &BorrowedParcel<'_>) -> Result<Self> {
        let id = p.read()?;
        let extras = PersistableBundle::read_nullable(p)?.ok_or_else(|| {
            Error::missing(
                "PersistableBundle.EMPTY shared immutable value for null JobInfo extras",
            )
        })?;
        let transient_extras = Bundle::read_nullable(p)?;
        if p.read::<i32>()? != 0 {
            return Err(Error::missing("JobInfo ClipData Parcelable owner"));
        }
        let class: Option<String> = p.read()?;
        let service = match class.as_deref() {
            None => None,
            Some("android.content.ComponentName") => {
                let package: String = p.read()?;
                let name: String = p.read()?;
                Some((package, name))
            }
            Some(name) => {
                return Err(Error::missing(format!(
                    "JobInfo service Parcelable creator: {name}"
                )))
            }
        };
        let mut f = Fields::new(id);
        f.constraints = p.read()?;
        f.preferred_constraints = p.read()?;
        let trigger_count: i32 = p.read()?;
        // Sync cannot set trigger-content constraints. Do not consume them as null or silently
        // discard a valid other job encountered in a shared query/restore path.
        if trigger_count >= 0 {
            return Err(Error::missing("JobInfo TriggerContentUri array owner"));
        }
        f.trigger_update_delay = p.read()?;
        f.trigger_max_delay = p.read()?;
        let network = if p.read::<i32>()? != 0 {
            Some(NetworkRequest::read_from_parcel(p)?)
        } else {
            None
        };
        f.download_bytes = p.read()?;
        f.upload_bytes = p.read()?;
        f.minimum_chunk_bytes = p.read()?;
        f.min_latency = p.read()?;
        f.max_delay = p.read()?;
        f.periodic = p.read::<i32>()? == 1;
        f.persisted = p.read::<i32>()? == 1;
        f.interval = p.read()?;
        f.flex = p.read()?;
        f.initial_backoff = p.read()?;
        f.backoff_policy = p.read()?;
        f.early_constraint = p.read::<i32>()? == 1;
        f.late_constraint = p.read::<i32>()? == 1;
        f.bias = p.read()?;
        f.priority = p.read()?;
        f.flags = p.read()?;
        Ok(Self {
            fields: f,
            service,
            extras,
            transient_extras,
            network,
        })
    }
    pub(super) fn write(&self, p: &mut BorrowedParcel<'_>) -> Result<()> {
        let f = &self.fields;
        p.write(&f.id)?;
        PersistableBundle::write_nullable(p, Some(&self.extras))?;
        Bundle::write_nullable(p, self.transient_extras.as_ref())?;
        p.write(&0i32)?; // clipData null
        if let Some((package, name)) = &self.service {
            p.write("android.content.ComponentName")?;
            p.write(package)?;
            p.write(name)?;
        } else {
            p.write(&Option::<String>::None)?;
        }
        p.write(&f.constraints)?;
        p.write(&f.preferred_constraints)?;
        p.write(&-1i32)?; // triggerContentUris null, distinct from an empty array
        p.write(&f.trigger_update_delay)?;
        p.write(&f.trigger_max_delay)?;
        if let Some(network) = &self.network {
            p.write(&1i32)?;
            network.write_to_parcel(p)?;
        } else {
            p.write(&0i32)?;
        }
        p.write(&f.download_bytes)?;
        p.write(&f.upload_bytes)?;
        p.write(&f.minimum_chunk_bytes)?;
        p.write(&f.min_latency)?;
        p.write(&f.max_delay)?;
        p.write(&i32::from(f.periodic))?;
        p.write(&i32::from(f.persisted))?;
        p.write(&f.interval)?;
        p.write(&f.flex)?;
        p.write(&f.initial_backoff)?;
        p.write(&f.backoff_policy)?;
        p.write(&i32::from(f.early_constraint))?;
        p.write(&i32::from(f.late_constraint))?;
        p.write(&f.bias)?;
        p.write(&f.priority)?;
        p.write(&f.flags)?;
        Ok(())
    }
}
