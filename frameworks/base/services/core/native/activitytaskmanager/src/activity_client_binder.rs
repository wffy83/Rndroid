// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The constructor-created ACC's original Binder identity and reached idle/display/TaskDescription receivers.
//! It has no separate service registration, state owner, Handler or token registry.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::activity_client_controller::ActivityClientController;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode,
    FIRST_CALL_TRANSACTION};
use binder::{Interface, Parcelable, SpIBinder, Status, StatusCode};
use native_framework::native_activity_task_manager_framework::activity_client as client;
use native_framework::native_binder_death::failure as failure_sdk;
use native_framework::native_activity_manager_task_values::TaskDescription;
use native_framework::native_framework_binder_dispatch_owner::{self as dispatch_owner, OriginalSyncReply};
use native_framework::native_configuration::Configuration;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::ParcelledIntent;
use std::{ffi::c_void, sync::{Arc, Once}};

struct ActivityClientControllerBinder { owner: Arc<ActivityClientController> }
extern "C" {
    // Existing Frame C query, also used by Transaction::enter; no new ABI definition.
    fn native_framework_binder_dispatch_mode(session: *const c_void) -> u8;
}
impl Interface for ActivityClientControllerBinder {}
pub(super) fn as_binder(owner: Arc<ActivityClientController>) -> SpIBinder {
    Binder::new(ActivityClientControllerBinder { owner }).as_binder()
}
pub(super) fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code.wrapping_sub(FIRST_CALL_TRANSACTION) {
        0 => ("activityIdle", "AIDL::java::IActivityClientController::activityIdle::server"),
        1 => ("activityResumed", "AIDL::java::IActivityClientController::activityResumed::server"),
        3 => ("activityTopResumedStateLost", "AIDL::java::IActivityClientController::activityTopResumedStateLost::server"),
        4 => ("activityPaused", "AIDL::java::IActivityClientController::activityPaused::server"),
        5 => ("activityStopped", "AIDL::java::IActivityClientController::activityStopped::server"),
        6 => ("activityDestroyed", "AIDL::java::IActivityClientController::activityDestroyed::server"),
        7 => ("activityLocalRelaunch", "AIDL::java::IActivityClientController::activityLocalRelaunch::server"),
        8 => ("activityRelaunched", "AIDL::java::IActivityClientController::activityRelaunched::server"),
        9 => ("reportSizeConfigurations", "AIDL::java::IActivityClientController::reportSizeConfigurations::server"),
        14 => ("finishActivity", "AIDL::java::IActivityClientController::finishActivity::server"),
        19 => ("willActivityBeVisible", "AIDL::java::IActivityClientController::willActivityBeVisible::server"),
        20 => ("getDisplayId", "AIDL::java::IActivityClientController::getDisplayId::server"),
        23 => ("getActivityTokenBelow", "AIDL::java::IActivityClientController::getActivityTokenBelow::server"),
        42 => ("setTaskDescription", "AIDL::java::IActivityClientController::setTaskDescription::server"),
        56 => ("setRecentsScreenshotEnabled", "AIDL::java::IActivityClientController::setRecentsScreenshotEnabled::server"),
        57 => ("invalidateHomeTaskSnapshot", "AIDL::java::IActivityClientController::invalidateHomeTaskSnapshot::server"),
        28 => ("setRequestedOrientation", "AIDL::java::IActivityClientController::setRequestedOrientation::server"),
        59 => ("registerRemoteAnimations", "AIDL::java::IActivityClientController::registerRemoteAnimations::server"),
        60 => ("unregisterRemoteAnimations", "AIDL::java::IActivityClientController::unregisterRemoteAnimations::server"),
        61 => ("onBackPressed", "AIDL::java::IActivityClientController::onBackPressed::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.wm.ActivityClientController",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
pub(super) fn matches_class(context: *mut c_void) -> bool {
    context == ActivityClientControllerBinder::get_class().as_raw().cast_mut()
}
impl Remotable for ActivityClientControllerBinder {
    fn get_descriptor() -> &'static str { "android.app.IActivityClientController" }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks_with_class_context(
                class, super::binder_service::before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("original ActivityClientController class initialized") }
    }
    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr])
        -> Result<(), StatusCode> {
        // ACC does not override Binder.dump. Use the same existing Native Binder
        // default as generated interfaces, rather than an ATMS service dump body.
        Interface::dump(self, file, args)
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        // The class-context NDK hook preopens this exact endpoint even for a
        // same-process Parcel call. Actual direct local APIs bypass this stub.
        let mut dispatch = Transaction::enter(entry)?;
        // This private NDK adapter is not a direct Framework method. Reject an
        // unpaired entry before decoding or running business code, so there is
        // no CallbackFailure to stringify, lose, or map into a fake Status.
        if unsafe { native_framework_binder_dispatch_mode(dispatch.platform_session()) } == 0 {
            return Err(StatusCode::INVALID_OPERATION);
        }
        let result = (|| -> Result<(), CallbackFailure> {
            // The loss ACK has no arguments; it must not read a phantom Binder token.
            let token = if code.wrapping_sub(FIRST_CALL_TRANSACTION) == 3 { None }
                else { client::read_strong_binder_value(data) };
            match code.wrapping_sub(FIRST_CALL_TRANSACTION) {
                1 => {
                    let handle_splash_screen_exit =
                        native_framework::native_binder_death::proxy::read_int(data) != 0;
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.activity_resumed(token.as_ref(), handle_splash_screen_exit)
                }
                3 => {
                    // Original generated no-argument Stub does not enforce an argument tail.
                    self.owner.activity_top_resumed_state_lost()?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)
                }
                4 => {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.activity_paused(token.as_ref())?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)
                }
                5 => {
                    let state = if native_framework::native_binder_death::proxy::read_int(data) == 0 { None }
                        else { native_framework::native_bundle_object::BundleReference::read_nullable(data)? };
                    let persistent = if native_framework::native_binder_death::proxy::read_int(data) == 0 { None }
                        else { native_framework::native_persistable_bundle::PersistableBundle::read_nullable_original(data)? };
                    let description = native_framework::native_binder_death::proxy::read_int(data);
                    if description != 0 {
                        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                            "activityStopped positive CharSequence TextUtils CREATOR is not paired")));
                    }
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.activity_stopped(token.as_ref(), state, persistent, None)
                }
                6 => {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.activity_destroyed(token.as_ref())
                }
                7 => {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.activity_local_relaunch(token.as_ref())
                }
                8 => {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.activity_relaunched(token.as_ref())
                }
                9 => {
                    let present = native_framework::native_binder_death::proxy::read_int(data);
                    let sizes = if present == 0 { None } else {
                        Some(native_framework::native_size_configuration_buckets::SizeConfigurationBuckets::
                            read_from_parcel_original(data)?)
                    };
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.report_size_configurations(token.as_ref(), sizes)
                }
                56 => {
                    let enabled = native_framework::native_binder_death::proxy::read_int(data) != 0;
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.set_recents_screenshot_enabled(token.as_ref(), enabled)
                }
                14 => {
                    let result_code = native_framework::native_binder_death::proxy::read_int(data);
                    let present = native_framework::native_binder_death::proxy::read_int(data);
                    let intent = if present == 0 { None } else {
                        let mut intent = ParcelledIntent::default();
                        intent.read_from_parcel(data).map_err(Status::from)
                            .map_err(failure_sdk::status_to_callback_failure)?;
                        Some(intent)
                    };
                    let finish_task = native_framework::native_binder_death::proxy::read_int(data);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    let finished = self.owner.finish_activity(token.as_ref(), result_code,
                        intent.as_ref(), finish_task)?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    native_framework::native_binder_death::proxy::write_int(reply,
                        i32::from(finished)).map_err(failure_sdk::status_to_callback_failure)
                }
                0 => {
                    let present = native_framework::native_binder_death::proxy::read_int(data);
                    let configuration = if present == 0 { None } else {
                        let mut configuration = Configuration::default();
                        configuration.read_from_parcel_original(data)?;
                        Some(configuration)
                    };
                    let stop = native_framework::native_binder_death::proxy::read_int(data) != 0;
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.activity_idle(token.as_ref(), configuration.as_ref(), stop)
                }
                19 => {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    let visible = self.owner.will_activity_be_visible(token.as_ref())?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    native_framework::native_binder_death::proxy::write_int(reply, i32::from(visible))
                        .map_err(failure_sdk::status_to_callback_failure)
                }
                20 => {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    let display = self.owner.get_display_id(token.as_ref())?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    native_framework::native_binder_death::proxy::write_int(reply, display)
                        .map_err(failure_sdk::status_to_callback_failure)
                }
                23 => {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    let below = self.owner.get_activity_token_below(token.as_ref())?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    failure_sdk::write_strong_binder(reply, below.as_ref())
                }
                42 => {
                    let present = native_framework::native_binder_death::proxy::read_int(data);
                    let description = if present == 0 { None } else {
                        Some(TaskDescription::read_from_parcel(data)?)
                    };
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.set_task_description(token.as_ref(), description)?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)
                }
                28 => {
                    let orientation=native_framework::native_binder_death::proxy::read_int(data);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.set_requested_orientation(token.as_ref(),orientation)?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)
                }
                59 => {
                    let present=native_framework::native_binder_death::proxy::read_int(data);
                    let definition=if present==0{None}else{Some(
                        native_framework::RemoteAnimationDefinition::read_from_parcel(data)?)};
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.register_remote_animations(token.as_ref(),definition)?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)
                }
                60 => {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.unregister_remote_animations(token.as_ref())?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)
                }
                61 => {
                    let callback = client::read_strong_binder_value(data);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.on_back_pressed(token.as_ref(), callback.as_ref())
                }
                57 => {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.invalidate_home_task_snapshot(token.as_ref())?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)
                }
                _ => unreachable!("endpoint selected one of the original paired methods"),
            }
        })();
        if let Err(failure) = result {
            let failure = log_and_rethrow_runtime(failure);
            // This is a real LocalException lease, not a Status::ok carrier. A
            // rejected mode does not report, finish or become an OK result.
            let original = failure_sdk::callback_failure_local_exception(failure.clone());
            match dispatch.report_original_oneway_exception(&original, false) {
                Some(true) => {
                    dispatch.finish(data, reply);
                    return Ok(());
                }
                Some(false) => {
                    // JavaBBinder returns false/UNKNOWN_TRANSACTION after the
                    // original outer report. NDK completion owns the finally.
                    return Err(StatusCode::UNKNOWN_TRANSACTION);
                }
                None => {}
            }
            let recovered = unsafe {
                dispatch_owner::recover_original_sync_failure(
                    dispatch.platform_session(), failure, reply)
            };
            let completion = match recovered {
                Ok(completion) => Ok(completion),
                Err(failure) => unsafe {
                    dispatch_owner::escape_original_sync_failure(
                        dispatch.platform_session(), failure)
                },
            };
            match completion {
                Ok(OriginalSyncReply::Written) => {
                    dispatch.finish(data, reply);
                    return Ok(());
                }
                Ok(OriginalSyncReply::Escaped(status)) => return Err(status),
                Err(_failure) => {
                    // Unreachable for this unfinished ingress: ONEWAY has already
                    // selected Some; every remaining actual mode is SYNC and the
                    // escape owner adopts every failure. Do not create a success,
                    // fake exception class or new fatal for a broken pairing.
                    return Err(StatusCode::INVALID_OPERATION);
                }
            }
        }
        dispatch.finish(data, reply);
        Ok(())
    }
}

fn log_and_rethrow_runtime(failure: CallbackFailure) -> CallbackFailure {
    let Some(readout) = native_throwable_sdk::borrowed_readout(&failure) else { return failure; };
    if !readout.operations.runtime_exception || readout.operations.java_error { return failure; }
    match native_throwable_sdk::catch_membership(&failure) {
        Some(native_throwable_sdk::CatchMembership::Security) | None => return failure,
        Some(_) => {}
    }
    let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
    let text: Vec<u16> = format!("ActivityClientController onTransact aborts UID:{} PID:{}",
        caller.calling_uid(), caller.calling_pid()).to_utf16_vec();
    let tag: Vec<u16> = "ActivityTaskManager".to_utf16_vec();
    // Slog.w is SYSTEM/WARN, not the SDK's fixed MAIN/ERROR entry. The same failure holds
    // this borrowed readout through printing. A real print failure wins, as in the original.
    match unsafe { native_framework::native_log_output::write_exception_utf16(3, 5,
        &tag, &text, readout) } {
        Ok(_) => failure,
        Err(error) => native_framework::native_log_output::LogPrintFailure::into_callback_failure(error),
    }
}
