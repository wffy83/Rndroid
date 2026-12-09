// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The one AMS LocalService startProcess consumer reached from ATMS.mH for an ActivityRecord.
//!
//! Package still owns the selected component and complete launch facts; ProcessList still owns
//! canonical ProcessRecord, WPC, procStart and attach. This thin boundary owns no process table.

use native_framework::native_activity_manager_internal_client::ActivityProcessStart;
use crate::native_activity_manager_runtime::process::{
    HostingRecord, HostingType, ProcessListAuthority, ProcessStartError,
};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::ComponentName;
use crate::native_package_service::activity_manager_consumer::ActivityManagerPackageConsumer;
use std::io;
use std::sync::Arc;

pub(crate) struct ActivityManagerActivityLaunch {
    processes: ProcessListAuthority,
    package: Arc<ActivityManagerPackageConsumer>,
}

impl ActivityManagerActivityLaunch {
    pub(crate) fn new(processes: ProcessListAuthority,
        package: Arc<ActivityManagerPackageConsumer>) -> Self {
        Self { processes, package }
    }

    /// ActivityManagerService.LocalService.startProcess enters the original AMS monitor before
    /// startProcessLocked. The selected ActivityInfo's component/process/UID/generation are
    /// revalidated by Package before ProcessList creates or reuses its canonical record.
    pub(crate) fn start(&self, request: &ActivityProcessStart)
        -> Result<(), CallbackFailure> {
        if request.process_name.is_empty() || request.package_name.is_empty()
            || request.component_class.is_empty() || request.package_generation == 0
            || request.uid < 0 || request.component_package != request.package_name {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::InvalidInput,
                "ATMS selected ActivityInfo/process identity is incomplete")));
        }
        self.processes.with_activity_manager_monitor(|| {
            let (spec, generation) = self.package.activity_process_start_spec(
                &request.package_name, &request.component_class, &request.process_name,
                request.uid as u32, request.package_generation,
            ).map_err(|error| CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other, error)))?;
            if generation != request.package_generation
                || spec.key.process_name != request.process_name
                || spec.key.uid != request.uid as u32 {
                return Err(CallbackFailure::new(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Package activity ProcessStartSpec differs from selected ActivityInfo")));
            }
            let component = ComponentName::new(request.component_package.clone(),
                request.component_class.clone());
            let hosting_type = match (request.next_activity, request.is_top) {
                (false, false) => HostingType::Activity,
                (false, true) => HostingType::TopActivity,
                (true, false) => HostingType::NextActivity,
                (true, true) => HostingType::NextTopActivity,
            };
            let hosting = HostingRecord::new(hosting_type, Some(component.flatten_to_short_string()));
            self.processes.request_activity_start(spec, generation, hosting,
                request.known_to_be_dead, request.is_top)
                .map_err(process_start_failure)?;
            Ok(())
        })
    }
}

fn process_start_failure(error: ProcessStartError) -> CallbackFailure {
    match error {
        ProcessStartError::WindowProcess(failure)
        | ProcessStartError::UidPermission(failure)
        | ProcessStartError::UidProcessEffect(failure) => failure,
        other => CallbackFailure::new(other),
    }
}
