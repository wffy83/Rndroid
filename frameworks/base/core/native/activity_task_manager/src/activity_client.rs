// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityClient's original known/lazy controller and reached oneway activityIdle proxy.
//! The local projection retains the same ATMS constructor object; it is not a new authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::unstable_api::AsNative;
use binder::{Parcelable, SpIBinder, Status};
use native_binder_failure_sdk::{self as failure_sdk, BinderTransactionFailure};
use crate::native_configuration::Configuration;
use native_handler_runtime::CallbackFailure;
use crate::native_activity_manager_task_values::TaskDescription;
use crate::native_intent::ParcelledIntent;
use crate::native_remote_animation::RemoteAnimationDefinition;
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

/// StopInfo's original RuntimeException and the actual RemoteException producer
/// retained ONLY when rethrowFromSystemServer wrapped this SAME TTLE as cause.
/// This synchronous Rust result carries lifetime/provenance, not Android state.
pub struct ActivityStoppedFailure {
    /// Original rethrow result; no class/message reconstruction.
    pub failure: CallbackFailure,
    /// The actual same cause retained at its producer, never an unsafe downcast.
    pub same_transaction_too_large_cause: Option<CallbackFailure>,
}
impl From<CallbackFailure> for ActivityStoppedFailure {
    fn from(failure: CallbackFailure) -> Self {
        Self { failure, same_transaction_too_large_cause: None }
    }
}
fn stop_rethrow(failure: CallbackFailure, checked_remote: bool) -> ActivityStoppedFailure {
    if !checked_remote { return failure.into(); }
    let same_cause = native_throwable_sdk::borrowed_readout(&failure)
        .and_then(|readout| unsafe { readout.root() })
        .and_then(|view| unsafe { view.description.as_ref() })
        .and_then(|description| description.resolved_class_name())
        .filter(|class| *class == "android.os.TransactionTooLargeException")
        .map(|_| failure.clone());
    ActivityStoppedFailure {
        failure: rethrow_local_remote(failure), same_transaction_too_large_cause: same_cause,
    }
}

const DESCRIPTOR: [u16; 37] = [
    97,110,100,114,111,105,100,46,97,112,112,46,73,65,99,116,105,118,105,116,121,67,108,
    105,101,110,116,67,111,110,116,114,111,108,108,101,114,
];
const TASK_DESCRIPTOR: [u16; 32] = [
    97,110,100,114,111,105,100,46,97,112,112,46,73,65,99,116,105,118,105,116,121,84,97,
    115,107,77,97,110,97,103,101,114,
];

/// The original local AIDL interface, called directly with the same nullable arguments.
pub trait LocalActivityClientController: Send + Sync {
    /// Same attached ActivityRecord's original recents screenshot capture flag.
    fn set_recents_screenshot_enabled(&self, token: Option<&SpIBinder>, enabled: bool)
        -> Result<(), CallbackFailure>;
    /// Original same-Record orientation request, under ACC's identity/monitor contract.
    fn set_requested_orientation(&self,token:Option<&SpIBinder>,orientation:i32)->Result<(),CallbackFailure>;
    /// Original permission/identity and same ActivityRecord definition registration.
    fn register_remote_animations(&self,token:Option<&SpIBinder>,definition:Option<Arc<RemoteAnimationDefinition>>)
        ->Result<(),CallbackFailure>;
    /// Original explicit unregister on that same Record; Drop is not unregister.
    fn unregister_remote_animations(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>;
    /// Original nullable Home token, permission, same global lock and cache owner.
    fn invalidate_home_task_snapshot(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>;
    /// Original same-controller visibility query on the actual Task.
    fn will_activity_be_visible(&self, token: Option<&SpIBinder>) -> Result<bool, CallbackFailure>;
    /// Original resumed notification, retaining the exact nullable Binder argument.
    fn activity_resumed(&self, token: Option<&SpIBinder>, splash_exit: bool) -> Result<(), CallbackFailure>;
    /// Original synchronous top-state loss ACK; there is no Activity token argument.
    fn activity_top_resumed_state_lost(&self) -> Result<(), CallbackFailure>;
    /// Original nullable resource buckets on the same ActivityRecord.
    fn report_size_configurations(&self, token: Option<&SpIBinder>,
        sizes: Option<crate::native_size_configuration_buckets::SizeConfigurationBuckets>) -> Result<(), CallbackFailure>;
    /// Original synchronous pause ACK on the same constructor-created controller.
    fn activity_paused(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure>;
    /// Original oneway stop ACK; same mutable state objects stay with their original owners.
    fn activity_stopped(&self, token: Option<&SpIBinder>,
        state: Option<crate::native_bundle_object::BundleReference>,
        persistent: Option<crate::native_persistable_bundle::PersistableBundle>,
        description: Option<native_application_abi::Reference>) -> Result<(), CallbackFailure>;
    /// Original oneway destroy ACK; token lookup and lifecycle stay with the ACC owner.
    fn activity_destroyed(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure>;
    /// Starts the original locally requested relaunch on the same ActivityRecord.
    fn activity_local_relaunch(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure>;
    /// Original oneway acknowledgement that the same Activity finished client recreation.
    fn activity_relaunched(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure>;
    /// Original synchronous finish request. The controller owns token lookup and lifecycle.
    fn finish_activity(&self, token: Option<&SpIBinder>, result_code: i32,
        data: Option<&ParcelledIntent>, finish_task: i32) -> Result<bool, CallbackFailure>;
    /// Identity/monitor/trace and the actual idle state belong to the ACC owner.
    fn activity_idle(&self, token: Option<&SpIBinder>, configuration: Option<&Configuration>,
        stop_profiling: bool) -> Result<(), CallbackFailure>;
    /// Original synchronous local method; retains the same TaskDescription allocation.
    fn set_task_description(&self, token: Option<&SpIBinder>,
        description: Option<Arc<TaskDescription>>) -> Result<(), CallbackFailure>;
    /// Original synchronous query uses the actual root Task display and Android fallback.
    fn get_display_id(&self, token: Option<&SpIBinder>) -> Result<i32, CallbackFailure>;
    /// Original same-Task first nonfinishing Activity below, only when its uid is equal.
    fn get_activity_token_below(&self, token: Option<&SpIBinder>)
        -> Result<Option<SpIBinder>, CallbackFailure>;
    /// Original oneway onBackPressed with the Activity's own RequestFinishCallback Binder.
    fn on_back_pressed(&self, token: Option<&SpIBinder>, callback: Option<&SpIBinder>)
        -> Result<(), CallbackFailure>;
}

/// Stub.asInterface's two original branches, both retaining the same strong Binder.
#[derive(Clone)]
pub enum ActivityClientControllerReference {
    /// A true local projection of the constructor-created ACC, never a serialized proxy.
    Local {
        /// The strong Binder identity belonging to this local controller.
        binder: SpIBinder,
        /// The same constructor-created controller, retained for direct dispatch.
        owner: Arc<dyn LocalActivityClientController>,
    },
    /// The exact remote Binder supplied by launch or the ATMS getter.
    Remote(RemoteActivityClientController),
}
impl ActivityClientControllerReference {
    fn set_recents_screenshot_enabled(&self, token: Option<&SpIBinder>, enabled: bool)
        -> Result<(), CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.set_recents_screenshot_enabled(token, enabled).map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.set_recents_screenshot_enabled(token, enabled).map_err(rethrow_checked_remote),
        }
    }
    fn set_requested_orientation(&self,token:Option<&SpIBinder>,orientation:i32)->Result<(),CallbackFailure>{
        match self{
            Self::Local{owner,..}=>owner.set_requested_orientation(token,orientation).map_err(rethrow_local_remote),
            Self::Remote(remote)=>remote.set_requested_orientation(token,orientation).map_err(rethrow_checked_remote),
        }
    }
    fn register_remote_animations(&self,token:Option<&SpIBinder>,definition:Option<Arc<RemoteAnimationDefinition>>)
        ->Result<(),CallbackFailure>{
        match self{
            Self::Local{owner,..}=>owner.register_remote_animations(token,definition).map_err(rethrow_local_remote),
            Self::Remote(remote)=>remote.register_remote_animations(token,definition.as_deref()).map_err(rethrow_checked_remote),
        }
    }
    fn unregister_remote_animations(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        match self{
            Self::Local{owner,..}=>owner.unregister_remote_animations(token).map_err(rethrow_local_remote),
            Self::Remote(remote)=>remote.unregister_remote_animations(token).map_err(rethrow_checked_remote),
        }
    }
    fn invalidate_home_task_snapshot(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        match self{
            Self::Local{owner,..}=>owner.invalidate_home_task_snapshot(token).map_err(rethrow_local_remote),
            Self::Remote(remote)=>remote.invalidate_home_task_snapshot(token).map_err(rethrow_checked_remote),
        }
    }
    fn will_activity_be_visible(&self, token: Option<&SpIBinder>) -> Result<bool, CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.will_activity_be_visible(token).map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.will_activity_be_visible(token).map_err(rethrow_checked_remote),
        }
    }
    fn activity_resumed(&self, token: Option<&SpIBinder>, splash_exit: bool) -> Result<(), CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.activity_resumed(token, splash_exit).map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.activity_resumed(token, splash_exit).map_err(rethrow_checked_remote),
        }
    }
    fn activity_top_resumed_state_lost(&self) -> Result<(), CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.activity_top_resumed_state_lost().map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.activity_top_resumed_state_lost().map_err(rethrow_checked_remote),
        }
    }
    fn report_size_configurations(&self, token: Option<&SpIBinder>,
        sizes: Option<crate::native_size_configuration_buckets::SizeConfigurationBuckets>) -> Result<(), CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.report_size_configurations(token, sizes).map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.report_size_configurations(token, sizes.as_ref()).map_err(rethrow_checked_remote),
        }
    }
    fn activity_paused(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.activity_paused(token).map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.activity_paused(token).map_err(rethrow_checked_remote),
        }
    }
    fn activity_destroyed(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.activity_destroyed(token).map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.activity_destroyed(token).map_err(rethrow_checked_remote),
        }
    }
    fn activity_local_relaunch(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.activity_local_relaunch(token).map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.activity_local_relaunch(token).map_err(rethrow_checked_remote),
        }
    }
    fn activity_relaunched(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.activity_relaunched(token).map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.activity_relaunched(token).map_err(rethrow_checked_remote),
        }
    }
    fn activity_stopped(&self, token: Option<&SpIBinder>,
        state: Option<crate::native_bundle_object::BundleReference>,
        persistent: Option<crate::native_persistable_bundle::PersistableBundle>,
        description: Option<native_application_abi::Reference>) -> Result<(), ActivityStoppedFailure> {
        match self {
            Self::Local { owner, .. } => owner.activity_stopped(token, state, persistent, description)
                .map_err(|failure| stop_rethrow(failure, true)),
            Self::Remote(remote) => remote.activity_stopped(token, state.as_ref(), persistent.as_ref(),
                description.as_ref()).map_err(|error| stop_rethrow(error.failure, error.remote_exception)),
        }
    }
    /// Same-product registration supplies the actual Binder and its exact local object.
    pub fn local(binder: SpIBinder, owner: Arc<dyn LocalActivityClientController>) -> Self {
        Self::Local { binder, owner }
    }
    /// Performs queryLocalInterface's original identity selection without a new registry.
    pub fn from_binder(binder: SpIBinder) -> Self {
        if !binder.is_remote() {
            let slot = super::LOCAL.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(endpoint) = slot.as_ref() {
                if endpoint.activity_controller.as_binder() == &binder {
                    return endpoint.activity_controller.clone();
                }
            }
        }
        Self::Remote(RemoteActivityClientController::from_remote_binder(binder))
    }
    /// Retains the original Binder identity when LaunchActivityItem carries the interface.
    pub fn as_binder(&self) -> &SpIBinder {
        match self { Self::Local { binder, .. } => binder, Self::Remote(remote) => &remote.binder }
    }
    fn activity_idle(&self, token: Option<&SpIBinder>, configuration: Option<&Configuration>,
        stop_profiling: bool) -> Result<(), CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.activity_idle(token, configuration, stop_profiling)
                .map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.activity_idle(token, configuration, stop_profiling)
                .map_err(rethrow_checked_remote),
        }
    }
    fn set_task_description(&self, token: Option<&SpIBinder>,
        description: &Arc<TaskDescription>) -> Result<(), CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.set_task_description(token, Some(Arc::clone(description)))
                .map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.set_task_description(token, description)
                .map_err(rethrow_checked_remote),
        }
    }
    fn get_display_id(&self, token: Option<&SpIBinder>) -> Result<i32, CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.get_display_id(token).map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.get_display_id(token).map_err(rethrow_checked_remote),
        }
    }
    fn get_activity_token_below(&self, token: Option<&SpIBinder>)
        -> Result<Option<SpIBinder>, CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.get_activity_token_below(token).map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.get_activity_token_below(token).map_err(rethrow_checked_remote),
        }
    }
    fn on_back_pressed(&self, token: Option<&SpIBinder>, callback: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.on_back_pressed(token, callback).map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.on_back_pressed(token, callback).map_err(rethrow_checked_remote),
        }
    }
    fn finish_activity(&self, token: Option<&SpIBinder>, result_code: i32,
        data: Option<&ParcelledIntent>, finish_task: i32) -> Result<bool, CallbackFailure> {
        match self {
            Self::Local { owner, .. } => owner.finish_activity(token, result_code, data, finish_task)
                .map_err(rethrow_local_remote),
            Self::Remote(remote) => remote.finish_activity(token, result_code, data, finish_task)
                .map_err(rethrow_checked_remote),
        }
    }
}

/// ActivityClient itself has no extra business state. These are its two original interface
/// fields, distinct from ActivityTaskManager.getService's existing Singleton.
pub struct ActivityClient;
static CLIENT: ActivityClient = ActivityClient;
static KNOWN: Mutex<Option<ActivityClientControllerReference>> = Mutex::new(None);
static LAZY: Mutex<Option<ActivityClientControllerReference>> = Mutex::new(None);
// Singleton#get uses a reentrant object monitor across create, not the Rust
// field mutex. Binder reentry must never encounter a field lock held by itself.
static LAZY_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
impl ActivityClient {
    /// Original setRequestedOrientation through the same known/lazy controller.
    pub fn set_requested_orientation(&self,token:Option<&SpIBinder>,orientation:i32)->Result<(),CallbackFailure>{
        self.controller()?.ok_or_else(||null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.setRequestedOrientation(android.os.IBinder, int)' on a null object reference"))?
            .set_requested_orientation(token,orientation)
    }
    /// Original nullable typed argument, checked RemoteException rethrow and same controller.
    pub fn register_remote_animations(&self,token:Option<&SpIBinder>,definition:Option<Arc<RemoteAnimationDefinition>>)
        ->Result<(),CallbackFailure>{
        self.controller()?.ok_or_else(||null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.registerRemoteAnimations(android.os.IBinder, android.view.RemoteAnimationDefinition)' on a null object reference"))?
            .register_remote_animations(token,definition)
    }
    /// Original symmetric explicit unregister through the same known/lazy controller.
    pub fn unregister_remote_animations(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        self.controller()?.ok_or_else(||null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.unregisterRemoteAnimations(android.os.IBinder)' on a null object reference"))?
            .unregister_remote_animations(token)
    }
    /// Original getActivityClientController, RemoteException rethrow and void result.
    pub fn invalidate_home_task_snapshot(&self,token:Option<&SpIBinder>)->Result<(),CallbackFailure>{
        self.controller()?.ok_or_else(||null_receiver("Attempt to invoke interface method 'void android.app.IActivityClientController.invalidateHomeTaskSnapshot(android.os.IBinder)' on a null object reference"))?
            .invalidate_home_task_snapshot(token)
    }
    /// Original handleResume query through this same known/lazy controller.
    pub fn will_activity_be_visible(&self, token: Option<&SpIBinder>) -> Result<bool, CallbackFailure> {
        self.controller()?.ok_or_else(|| null_receiver("Attempt to invoke interface method 'boolean android.app.IActivityClientController.willActivityBeVisible(android.os.IBinder)' on a null object reference"))?
            .will_activity_be_visible(token)
    }
    /// Original ActivityClient.setRecentsScreenshotEnabled on the same cached ACC.
    pub fn set_recents_screenshot_enabled(&self, token: Option<&SpIBinder>, enabled: bool)
        -> Result<(), CallbackFailure> {
        self.controller()?.ok_or_else(|| null_receiver("Attempt to invoke interface method 'void android.app.IActivityClientController.setRecentsScreenshotEnabled(android.os.IBinder, boolean)' on a null object reference"))?
            .set_recents_screenshot_enabled(token, enabled)
    }
    /// Original ResumeActivityItem postExecute through the same controller.
    pub fn activity_resumed(&self, token: Option<&SpIBinder>, splash_exit: bool) -> Result<(), CallbackFailure> {
        self.controller()?.ok_or_else(|| null_receiver("Attempt to invoke interface method 'void android.app.IActivityClientController.activityResumed(android.os.IBinder, boolean)' on a null object reference"))?
            .activity_resumed(token, splash_exit)
    }
    /// Original TopResumedActivityChangeItem loss ACK, with checked-Remote-only rethrow.
    pub fn activity_top_resumed_state_lost(&self) -> Result<(), CallbackFailure> {
        let controller = self.controller()?.ok_or_else(|| null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.activityTopResumedStateLost()' on a null object reference"))?;
        controller.activity_top_resumed_state_lost()
    }
    /// Original qualifier report, preserving the nullable DTO rather than inventing an empty one.
    pub fn report_size_configurations(&self, token: Option<&SpIBinder>,
        sizes: Option<crate::native_size_configuration_buckets::SizeConfigurationBuckets>) -> Result<(), CallbackFailure> {
        self.controller()?.ok_or_else(|| null_receiver("Attempt to invoke interface method 'void android.app.IActivityClientController.reportSizeConfigurations(android.os.IBinder, android.window.SizeConfigurationBuckets)' on a null object reference"))?
            .report_size_configurations(token, sizes)
    }
    /// Same known/lazy ACC, with only the original checked RemoteException rethrow.
    pub fn activity_paused(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let controller = self.controller()?.ok_or_else(|| null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.activityPaused(android.os.IBinder)' on a null object reference"))?;
        controller.activity_paused(token)
    }
    /// Original ActivityClient reports the stopped state using the known/lazy SAME ACC.
    pub fn activity_stopped(&self, token: Option<&SpIBinder>,
        state: Option<crate::native_bundle_object::BundleReference>,
        persistent: Option<crate::native_persistable_bundle::PersistableBundle>,
        description: Option<native_application_abi::Reference>) -> Result<(), ActivityStoppedFailure> {
        let controller = self.controller()?.ok_or_else(|| null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.activityStopped(android.os.IBinder, android.os.Bundle, android.os.PersistableBundle, java.lang.CharSequence)' on a null object reference"))?;
        controller.activity_stopped(token, state, persistent, description)
    }
    /// Original oneway destroy ACK after ActivityThread's actual finishing destroy body.
    pub fn activity_destroyed(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let controller = self.controller()?.ok_or_else(|| null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.activityDestroyed(android.os.IBinder)' on a null object reference"))?;
        controller.activity_destroyed(token)
    }
    /// Reports the beginning of a local recreation to the same ActivityClientController.
    pub fn activity_local_relaunch(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let controller = self.controller()?.ok_or_else(|| null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.activityLocalRelaunch(android.os.IBinder)' on a null object reference"))?;
        controller.activity_local_relaunch(token)
    }

    /// Reports ActivityRelaunchItem completion to the same ActivityClientController.
    pub fn activity_relaunched(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let controller = self.controller()?.ok_or_else(|| null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.activityRelaunched(android.os.IBinder)' on a null object reference"))?;
        controller.activity_relaunched(token)
    }
    /// Original marker Singleton; no controller resolution or readiness is implied.
    pub fn get_instance() -> &'static Self { &CLIENT }
    /// LaunchActivityItem calls this only when its actual controller argument is non-null.
    /// The setter's return value is the assigned value, not the previous value.
    pub fn set_activity_client_controller(value: Option<ActivityClientControllerReference>)
        -> Option<ActivityClientControllerReference> {
        let previous = std::mem::replace(&mut *KNOWN.lock()
            .unwrap_or_else(|error| error.into_inner()), value.clone());
        drop(previous);
        value
    }
    fn controller(&self) -> Result<Option<ActivityClientControllerReference>, CallbackFailure> {
        if let Some(known) = KNOWN.lock().unwrap_or_else(|error| error.into_inner()).clone() {
            return Ok(Some(known));
        }
        // Singleton.get holds its own monitor across create. Null results are not cached.
        let _monitor = LAZY_MONITOR.enter();
        let cached = LAZY.lock().unwrap_or_else(|error| error.into_inner()).clone();
        if let Some(controller) = cached { return Ok(Some(controller)); }
        let service = super::ActivityTaskManager::get_service().map_err(CallbackFailure::new)?;
        let service = service.ok_or_else(|| null_receiver(
            "Attempt to invoke interface method 'android.app.IActivityClientController android.app.IActivityTaskManager.getActivityClientController()' on a null object reference"))?;
        let controller = service.get_activity_client_controller()?;
        if let Some(controller) = controller.as_ref() {
            let previous = LAZY.lock().unwrap_or_else(|error| error.into_inner())
                .replace(controller.clone());
            drop(previous);
        }
        Ok(controller)
    }
    /// Original checked-Remote-only catch. Local failures keep the same original object.
    pub fn activity_idle(&self, token: Option<&SpIBinder>, configuration: Option<&Configuration>,
        stop_profiling: bool) -> Result<(), CallbackFailure> {
        let controller = self.controller()?.ok_or_else(|| null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.activityIdle(android.os.IBinder, android.content.res.Configuration, boolean)' on a null object reference"))?;
        controller.activity_idle(token, configuration, stop_profiling)
    }
    /// ActivityClient.setTaskDescription's checked-Remote-only catch and same controller.
    pub fn set_task_description(&self, token: Option<&SpIBinder>,
        description: &Arc<TaskDescription>) -> Result<(), CallbackFailure> {
        let controller = self.controller()?.ok_or_else(|| null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.setTaskDescription(android.os.IBinder, android.app.ActivityManager$TaskDescription)' on a null object reference"))?;
        controller.set_task_description(token, description)
    }
    /// Original ActivityClient.getDisplayId uses the same known/lazy controller.
    pub fn get_display_id(&self, token: Option<&SpIBinder>) -> Result<i32, CallbackFailure> {
        let controller = self.controller()?.ok_or_else(|| null_receiver(
            "ActivityClientController is null at getDisplayId"))?;
        controller.get_display_id(token)
    }
    /// Original ActivityClient getter with the same known/lazy controller and Remote-only catch.
    pub fn get_activity_token_below(&self, token: Option<&SpIBinder>)
        -> Result<Option<SpIBinder>, CallbackFailure> {
        self.controller()?.ok_or_else(|| null_receiver("ActivityClientController is null at getActivityTokenBelow"))?
            .get_activity_token_below(token)
    }
    /// Original ActivityClient.onBackPressed: same known/lazy controller, RemoteException rethrow.
    pub fn on_back_pressed(&self, token: Option<&SpIBinder>, callback: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        self.controller()?.ok_or_else(|| null_receiver(
            "Attempt to invoke interface method 'void android.app.IActivityClientController.onBackPressed(android.os.IBinder, android.app.IRequestFinishCallback)' on a null object reference"))?
            .on_back_pressed(token, callback)
    }
    /// ActivityClient.finishActivity preserves the known/lazy instance and checked-Remote catch.
    pub fn finish_activity(&self, token: Option<&SpIBinder>, result_code: i32,
        data: Option<&ParcelledIntent>, finish_task: i32) -> Result<bool, CallbackFailure> {
        let controller = self.controller()?.ok_or_else(|| null_receiver(
            "ActivityClientController is null at finishActivity"))?;
        controller.finish_activity(token, result_code, data, finish_task)
    }
}
fn null_receiver(message: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&message.to_utf16_vec()))
}

/// The original remote interface. It owns no Home choice, controller cache or idle callback.
#[derive(Clone)]
pub struct RemoteActivityClientController { binder: SpIBinder }
impl RemoteActivityClientController {
    /// Original AIDL tx29: nullable token, Java int, synchronous exception header.
    pub fn set_requested_orientation(&self,token:Option<&SpIBinder>,orientation:i32)->Result<(),BinderTransactionFailure>{
        let reply=failure_sdk::transact_with_descriptor(&self.binder,&DESCRIPTOR,FIRST_CALL_TRANSACTION+28,0,true,|mut data|{
            failure_sdk::write_strong_binder(&mut data,token)?;
            native_binder_death::proxy::write_int(&mut data,orientation).map_err(failure_sdk::status_to_callback_failure)
        })?;
        let parcel=reply.parcel.as_ref().ok_or_else(missing_reply)?;
        read_framework_exception(parcel.borrowed_ref())
    }
    /// Original AIDL tx60 with its nullable typed definition and original Parcel body.
    pub fn register_remote_animations(&self,token:Option<&SpIBinder>,definition:Option<&RemoteAnimationDefinition>)
        ->Result<(),BinderTransactionFailure>{
        let reply=failure_sdk::transact_with_descriptor(&self.binder,&DESCRIPTOR,FIRST_CALL_TRANSACTION+59,0,true,|mut data|{
            failure_sdk::write_strong_binder(&mut data,token)?;
            native_binder_death::proxy::write_int(&mut data,i32::from(definition.is_some()))
                .map_err(failure_sdk::status_to_callback_failure)?;
            if let Some(definition)=definition{definition.write_to_parcel(&mut data)?;}
            Ok(())
        })?;
        let parcel=reply.parcel.as_ref().ok_or_else(missing_reply)?;
        read_framework_exception(parcel.borrowed_ref())
    }
    /// Original AIDL tx61: same nullable token and synchronous readException.
    pub fn unregister_remote_animations(&self,token:Option<&SpIBinder>)->Result<(),BinderTransactionFailure>{
        let reply=failure_sdk::transact_with_descriptor(&self.binder,&DESCRIPTOR,FIRST_CALL_TRANSACTION+60,0,true,|mut data|
            failure_sdk::write_strong_binder(&mut data,token))?;
        let parcel=reply.parcel.as_ref().ok_or_else(missing_reply)?;
        read_framework_exception(parcel.borrowed_ref())
    }
    /// IActivityClientController tx58, same nullable Binder and exception header.
    pub fn invalidate_home_task_snapshot(&self,token:Option<&SpIBinder>)->Result<(),BinderTransactionFailure>{
        let reply=failure_sdk::transact_with_descriptor(&self.binder,&DESCRIPTOR,
            FIRST_CALL_TRANSACTION+57,0,true,|mut data|failure_sdk::write_strong_binder(&mut data,token))?;
        let parcel=reply.parcel.as_ref().ok_or_else(missing_reply)?;
        read_framework_exception(parcel.borrowed_ref())
    }
    /// Original AIDL tx24: nullable token, readException, nullable same-uid Activity token.
    pub fn get_activity_token_below(&self, token: Option<&SpIBinder>)
        -> Result<Option<SpIBinder>, BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 23, 0, true, |mut data|
                failure_sdk::write_strong_binder(&mut data, token))?;
        let parcel = reply.parcel.as_ref().ok_or_else(missing_reply)?;
        read_framework_exception(parcel.borrowed_ref())?;
        Ok(read_strong_binder_value(parcel.borrowed_ref()))
    }
    /// Original tx20: nullable Binder, synchronous exception header and boolean result.
    pub fn will_activity_be_visible(&self, token: Option<&SpIBinder>) -> Result<bool, BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 19, 0, true, |mut data|
                failure_sdk::write_strong_binder(&mut data, token))?;
        let parcel = reply.parcel.as_ref().ok_or_else(missing_reply)?;
        read_framework_exception(parcel.borrowed_ref())?;
        Ok(native_binder_death::proxy::read_int(parcel.borrowed_ref()) != 0)
    }
    /// Original tx2: nullable Binder then boolean, generated oneway without reply.
    pub fn activity_resumed(&self, token: Option<&SpIBinder>, splash_exit: bool) -> Result<(), BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 1, FLAG_ONEWAY, false, |mut data| {
                failure_sdk::write_strong_binder(&mut data, token)?;
                native_binder_death::proxy::write_int(&mut data, i32::from(splash_exit))
                    .map_err(failure_sdk::status_to_callback_failure)
            })?;
        drop(reply);
        Ok(())
    }
    /// Original tx4: no arguments, synchronous reply and original readException.
    pub fn activity_top_resumed_state_lost(&self) -> Result<(), BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 3, 0, true, |_| Ok(()))?;
        let parcel = reply.parcel.as_ref().ok_or_else(missing_reply)?;
        read_framework_exception(parcel.borrowed_ref())?;
        Ok(())
    }
    /// Original tx57, one-way as declared by IActivityClientController.
    pub fn set_recents_screenshot_enabled(&self, token: Option<&SpIBinder>, enabled: bool)
        -> Result<(), BinderTransactionFailure> {
        failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR, FIRST_CALL_TRANSACTION + 56,
            FLAG_ONEWAY, false, |mut parcel| {
                failure_sdk::write_strong_binder(&mut parcel, token)?;
                failure_sdk::write_int(&mut parcel, i32::from(enabled))
            })?;
        Ok(())
    }
    /// Original tx10: nullable Binder then typed nullable buckets, oneway without reply.
    pub fn report_size_configurations(&self, token: Option<&SpIBinder>,
        sizes: Option<&crate::native_size_configuration_buckets::SizeConfigurationBuckets>) -> Result<(), BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 9, FLAG_ONEWAY, false, |mut data| {
                failure_sdk::write_strong_binder(&mut data, token)?;
                native_binder_death::proxy::write_int(&mut data, i32::from(sizes.is_some()))
                    .map_err(failure_sdk::status_to_callback_failure)?;
                if let Some(sizes) = sizes { sizes.write_to_parcel_original(&mut data)?; }
                Ok(())
            })?;
        drop(reply);
        Ok(())
    }
    /// Original tx5: nullable token, synchronous readException, no return value.
    pub fn activity_paused(&self, token: Option<&SpIBinder>) -> Result<(), BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 4, 0, true, |mut data|
                failure_sdk::write_strong_binder(&mut data, token))?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            failure: CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Binder SDK returned no original synchronous reply")), remote_exception: false,
        })?;
        read_framework_exception(parcel.borrowed_ref())?;
        Ok(())
    }
    /// Original tx6: nullable token and ONEWAY, without a synchronous reply/readException.
    pub fn activity_stopped(&self, token: Option<&SpIBinder>,
        state: Option<&crate::native_bundle_object::BundleReference>,
        persistent: Option<&crate::native_persistable_bundle::PersistableBundle>,
        description: Option<&native_application_abi::Reference>) -> Result<(), BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 5, FLAG_ONEWAY, false, |mut data| {
                failure_sdk::write_strong_binder(&mut data, token)?;
                native_binder_death::proxy::write_int(&mut data, i32::from(state.is_some()))
                    .map_err(failure_sdk::status_to_callback_failure)?;
                if let Some(state) = state { state.write_to_parcel(&mut data, 0)?; }
                native_binder_death::proxy::write_int(&mut data, i32::from(persistent.is_some()))
                    .map_err(failure_sdk::status_to_callback_failure)?;
                if let Some(persistent) = persistent {
                    crate::native_persistable_bundle::PersistableBundle::write_nullable(&mut data, Some(persistent))
                        .map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)?;
                }
                native_binder_death::proxy::write_int(&mut data, i32::from(description.is_some()))
                    .map_err(failure_sdk::status_to_callback_failure)?;
                if description.is_some() {
                    return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "ActivityStopped nonnull CharSequence TextUtils original writer")));
                }
                Ok(())
            })?;
        drop(reply);
        Ok(())
    }
    /// Original tx7: nullable token and ONEWAY, without a synchronous reply/readException.
    pub fn activity_destroyed(&self, token: Option<&SpIBinder>) -> Result<(), BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 6, FLAG_ONEWAY, false, |mut data|
                failure_sdk::write_strong_binder(&mut data, token))?;
        drop(reply);
        Ok(())
    }
    /// Original tx62: nullable token then the nullable callback interface Binder, ONEWAY.
    pub fn on_back_pressed(&self, token: Option<&SpIBinder>, callback: Option<&SpIBinder>)
        -> Result<(), BinderTransactionFailure> {
        failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 61, FLAG_ONEWAY, false, |mut data| {
                failure_sdk::write_strong_binder(&mut data, token)?;
                failure_sdk::write_strong_binder(&mut data, callback)
            }).map(|_| ())
    }
    /// Original transaction 8, oneway with the same Activity token.
    pub fn activity_local_relaunch(&self, token: Option<&SpIBinder>) -> Result<(), BinderTransactionFailure> {
        failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 7, FLAG_ONEWAY, false, |mut data|
                failure_sdk::write_strong_binder(&mut data, token)).map(|_| ())
    }
    /// Original transaction 9, oneway with the same Activity token.
    pub fn activity_relaunched(&self, token: Option<&SpIBinder>) -> Result<(), BinderTransactionFailure> {
        failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 8, FLAG_ONEWAY, false, |mut data|
                failure_sdk::write_strong_binder(&mut data, token)).map(|_| ())
    }
    /// Retains the same remote Binder, without descriptor IPC or a new class association.
    pub fn from_remote_binder(binder: SpIBinder) -> Self { Self { binder } }
    /// Original tx15: nullable token, result code, typed nullable Intent, finishTask; SYNC bool.
    pub fn finish_activity(&self, token: Option<&SpIBinder>, result_code: i32,
        intent: Option<&ParcelledIntent>, finish_task: i32)
        -> Result<bool, BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 14, 0, true, |mut data| {
                failure_sdk::write_strong_binder(&mut data, token)?;
                native_binder_death::proxy::write_int(&mut data, result_code)
                    .map_err(failure_sdk::status_to_callback_failure)?;
                native_binder_death::proxy::write_int(&mut data, i32::from(intent.is_some()))
                    .map_err(failure_sdk::status_to_callback_failure)?;
                if let Some(intent) = intent {
                    intent.write_to_parcel(&mut data).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                }
                native_binder_death::proxy::write_int(&mut data, finish_task)
                    .map_err(failure_sdk::status_to_callback_failure)
            })?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            failure: CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Binder SDK returned no original synchronous reply")), remote_exception: false,
        })?;
        read_framework_exception(parcel.borrowed_ref())?;
        Ok(native_binder_death::proxy::read_int(parcel.borrowed_ref()) != 0)
    }
    /// Original tx21: nullable strong token, synchronous no-argument suffix and int reply.
    pub fn get_display_id(&self, token: Option<&SpIBinder>)
        -> Result<i32, BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 20, 0, true, |mut data|
                failure_sdk::write_strong_binder(&mut data, token))?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            failure: CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Binder SDK returned no original synchronous reply")), remote_exception: false,
        })?;
        read_framework_exception(parcel.borrowed_ref())?;
        Ok(native_binder_death::proxy::read_int(parcel.borrowed_ref()))
    }
    /// tx1: nullable token, nullable typed Configuration, boolean; ONEWAY and no reply.
    pub fn activity_idle(&self, token: Option<&SpIBinder>, configuration: Option<&Configuration>,
        stop_profiling: bool) -> Result<(), BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION, FLAG_ONEWAY, false, |mut data| {
                failure_sdk::write_strong_binder(&mut data, token)?;
                native_binder_death::proxy::write_int(&mut data, i32::from(configuration.is_some()))
                    .map_err(failure_sdk::status_to_callback_failure)?;
                if let Some(configuration) = configuration {
                    configuration.write_to_parcel_original(&mut data, 0)?;
                }
                native_binder_death::proxy::write_int(&mut data, i32::from(stop_profiling))
                    .map_err(failure_sdk::status_to_callback_failure)
            })?;
        // Unversioned generated Java ignores transact(false). The original reply owner drops.
        drop(reply);
        Ok(())
    }
    /// Original synchronous tx43: token then typed TaskDescription, followed by readException.
    pub fn set_task_description(&self, token: Option<&SpIBinder>,
        description: &TaskDescription) -> Result<(), BinderTransactionFailure> {
        let reply = failure_sdk::transact_with_descriptor(&self.binder, &DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 42, 0, true, |mut data| {
                failure_sdk::write_strong_binder(&mut data, token)?;
                native_binder_death::proxy::write_int(&mut data, 1)
                    .map_err(failure_sdk::status_to_callback_failure)?;
                description.write_to_parcel(&mut data)
            })?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            failure: CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Binder SDK returned no original synchronous reply")), remote_exception: false,
        })?;
        read_framework_exception(parcel.borrowed_ref())?;
        Ok(())
    }
}
fn missing_reply() -> BinderTransactionFailure {
    BinderTransactionFailure { failure: CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData, "Binder SDK returned no original synchronous reply")),
        remote_exception: false }
}
fn read_framework_exception(parcel: &BorrowedParcel<'_>) -> Result<(), BinderTransactionFailure> {
    // This ACC Stub uses recover_original_sync_failure, not C++ AIDL Status::writeToParcel.
    // Reuse its paired Framework decoder, retaining nullable UTF16 and remote-stack cause.
    crate::native_parcel_owner::read_original_sync_exception(parcel).map_err(|status| {
        let remote_exception = native_binder_death::is_remote_aidl_exception_status(&status);
        BinderTransactionFailure { failure: failure_sdk::status_to_callback_failure(status),
            remote_exception }
    })
}
fn rethrow_local_remote(failure: CallbackFailure) -> CallbackFailure {
    // The mature RemoteException owner reads the original local CF readout itself.
    // It returns this exact CF for non-Remote/unknown facts, and the original rethrow
    // failure otherwise; no diagnostic Status/text is manufactured for classification.
    failure_sdk::rethrow_callback_failure_from_system_server(failure)
}
fn rethrow_checked_remote(error: BinderTransactionFailure) -> CallbackFailure {
    if error.remote_exception {
        failure_sdk::rethrow_callback_failure_from_system_server(error.failure)
    } else { error.failure }
}

/// Original IActivityTaskManager tx18. Its result is a nullable strong interface.
pub(super) fn get_remote_activity_client_controller(binder: &SpIBinder)
    -> Result<Option<ActivityClientControllerReference>, CallbackFailure> {
    let reply = failure_sdk::transact_with_descriptor(binder, &TASK_DESCRIPTOR,
        FIRST_CALL_TRANSACTION + 17, 0, true, |_| Ok(())).map_err(rethrow_checked_remote)?;
    let parcel = reply.parcel.as_ref().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData, "Binder SDK returned no original synchronous reply")))?;
    read_framework_exception(parcel.borrowed_ref()).map_err(rethrow_checked_remote)?;
    Ok(read_strong_binder_value(parcel.borrowed_ref())
        .map(ActivityClientControllerReference::from_binder))
}

/// Framework Parcel.readStrongBinder's value-returning contract, including a failed unflatten.
/// Parcel.cpp calls readNullableStrongBinder and ignores status; AParcel delegates that same
/// read, leaves this null-initialized output untouched on failure and transfers it on success.
pub fn read_strong_binder_value(parcel: &BorrowedParcel<'_>) -> Option<SpIBinder> {
    extern "C" { fn AParcel_readStrongBinder(parcel: *const std::ffi::c_void,
        binder: *mut *mut binder::unstable_api::AIBinder) -> i32; }
    let mut value = std::ptr::null_mut();
    unsafe {
        let _ = AParcel_readStrongBinder(parcel.as_native().cast(), &mut value);
        binder::unstable_api::new_spibinder(value)
    }
}
