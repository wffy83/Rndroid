// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original goingCallback tail for the explicitly reduced core-recovery configuration.
use crate::data_loader_integration::IncrementalServiceOwner;
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_system_service::SystemServerInitTaskError;
use crate::telephony_registry_permission_policy::NativeTelephonyRegistryPermissionPolicyOwner;
use native_throwable_print_abi::Cause;
use std::sync::Arc;

pub(crate) fn core_recovery_tail(thread: &NativeSystemActivityThread,
    input: &Arc<crate::native_input_configuration::InputManagerService>,
    device_config: &native_device_config_system_server::SystemServerDeviceConfig,
    telephony: &Arc<NativeTelephonyRegistryPermissionPolicyOwner>,
    incremental: &IncrementalServiceOwner) -> Result<(), SystemServerInitTaskError> {
    // HsumBootUserInitializer.create_and_init already took the real non-HSUM branch. The
    // core diagnostic still defers these later network/UI services. The original WMS prefix
    // and this slot calls the same Input instance's original systemRunning.
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemServer",
        "CORE DIAGNOSTIC: independent Tethering, CountryDetector, NetworkTime, MediaRouter and Mms remain deferred; required NMS/CS/NPMS readiness was invoked before phase600; running original Input/TelephonyRegistry/Incident/Incremental tail; NOT normal boot");
    let input_running: Result<(), CallbackFailure> = {
        let device_config = device_config.clone();
        input.system_running(thread, Arc::new(move || device_config.get_boolean_snapshot(
            "input_native_boot", "deep_press_enabled", true).map(|snapshot| snapshot.value)
            .map_err(|error| error.to_string())))
    };
    if let Err(error) = input_running {
        report_caught_failure("Notifying InputManagerService running", Box::new(error))?;
    }
    if let Err(error) = telephony.system_running(thread) {
        report_caught_failure("Notifying TelephonyRegistry running", error)?;
    }
    let incident = (|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if let Some(service) = native_framework::native_framework_service_manager::get_service("incident")? {
            native_framework::native_incident_manager_client::system_running(&service)?;
        }
        Ok(())
    })();
    if let Err(error) = incident {
        report_caught_failure("Notifying incident daemon running", error)?;
    }
    // The AOSP JNI entry intentionally discarded the owner's bool. There is no try/catch
    // around this slot. The existing C++ IncrementalService retains its authority and work.
    incremental.on_system_ready().map_err(SystemServerInitTaskError::from)?;
    // OdsignStatsLogger reports VM/compiler artifacts, absent from the Native product.
    Ok(())
}

/// The same SystemServer.reportWtf boundary for retained boot Throwables, including displayReady.
pub(crate) fn report_caught_failure(operation: &str, error: Box<dyn std::error::Error + Send + Sync>)
    -> Result<(), SystemServerInitTaskError> {
    let failure = match error.downcast::<CallbackFailure>() {
        Ok(failure) => *failure,
        Err(error) => match error.downcast::<binder::Status>() {
            Ok(status) => match native_framework::native_binder_death::proxy::into_uncaught_exception(*status) {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(status) => CallbackFailure::new(status),
            },
            Err(error) => CallbackFailure::from_boxed(error),
        },
    };
    let Some(original) = failure.uncaught() else {
        return Err(SystemServerInitTaskError::from_callback_failure(
            format!("{operation}: original Throwable readout unavailable; reportWtf unfinished"), failure));
    };
    if original.readout.context.is_null() || original.print_stack.is_none() {
        unsafe { original.error.destroy.expect("original failure release")(original.error.payload); }
        return Err(SystemServerInitTaskError::from_callback_failure(
            format!("{operation}: original Throwable print unavailable; reportWtf unfinished"), failure));
    }
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemServer",
        "***********************************************");
    // SystemServer catches Throwable here (including Error). Log receives its actual cause;
    // print/report failure escapes this catch, retaining the independently owned payload.
    unsafe { native_framework::native_log_wtf::wtf_exception(native_framework::native_log_wtf::SYSTEM, "SystemServer",
        &format!("BOOT FAILURE {operation}"), Cause {
            context: original.error.payload, release: original.error.destroy,
            describe: original.error.describe, print_stack: original.print_stack,
            readout: original.readout,
        }) }.map(|_| ()).map_err(|error| SystemServerInitTaskError::from_callback_failure(
            error.to_string(), error.into_callback_failure()))
}
