// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed values shared by the two ends of D03's owner-specific application-thread Binder.

#[cfg(not(native_framework_libcore))]
extern crate self as native_application_thread_client;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_options;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle_object;
#[cfg(not(native_framework_libcore))]
extern crate native_configuration;
#[cfg(not(native_framework_libcore))]
extern crate native_default_compatibility_info_client;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;
#[cfg(not(native_framework_libcore))]
extern crate native_package_manager_internal_client;
#[cfg(not(native_framework_libcore))]
extern crate native_window_configuration;

use binder::SpIBinder;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeApplicationClassInfo::NativeApplicationClassInfo;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeComponentName::NativeComponentName;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeBindApplicationData::NativeBindApplicationData;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeContentProviderBindBatch::NativeContentProviderBindBatch;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeDataAuthority::NativeDataAuthority;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeDataPattern::NativeDataPattern;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntentFilter::NativeIntentFilter;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativePermissionControllerBinders::NativePermissionControllerBinders;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentProviderInfo::NativeContentProviderInfo;
use crate::native_intent::{
    ComponentName, DataAuthority, DataPattern, Intent, IntentData, IntentFilter, OrderedStringSet,
    PatternKind,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

/// Complete original Configuration values on this owner-specific Binder boundary.
pub mod configuration_transport;
/// Original launch fields and allocating-owner Parcelable readers.
pub mod launch_activity_transport;
/// Original retained Parcel bodies, including Binder and descriptor leases.
pub mod launch_bundle_transport;

/// Original network-policy notification on the same retained IApplicationThread Binder.
pub fn set_network_block_sequence(thread: &SpIBinder, sequence: i64) -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::
        INativeApplicationThread::INativeApplicationThread;
    let endpoint: binder::Strong<dyn INativeApplicationThread> = thread.clone()
        .into_interface().map_err(binder::Status::from)?;
    endpoint.setNetworkBlockSeq(sequence)
}

/// Original remote ConfigurationChangeItem transaction. The local system
/// ApplicationThread keeps its typed preExecute/H path and never uses this codec.
pub fn schedule_configuration_change(thread: &SpIBinder,
    configuration: &crate::native_configuration::Configuration, device_id: i32)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    let wire = configuration_transport::configuration_to_aidl(configuration)
        .map_err(|error| native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, error)))?;
    schedule_configuration_change_wire(thread,&wire,device_id)
}

/// Sends the already-serialized original ConfigurationChangeItem payload.
/// Same-platform Frame callers retain their actual fields until this Binder call returns.
pub fn schedule_configuration_change_wire(thread:&SpIBinder,
    wire:&native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeConfigurationData::NativeConfigurationData,
    device_id:i32)->Result<(),native_handler_runtime::CallbackFailure>{
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeApplicationThread::INativeApplicationThread;
    let endpoint: binder::Strong<dyn INativeApplicationThread> = thread.clone()
        .into_interface().map_err(binder::Status::from)
        .map_err(native_binder_death::failure::status_to_callback_failure)?;
    endpoint.scheduleConfigurationChange(wire, device_id)
        .map_err(|status| {
            // The generated Rust proxy returns a raw transport status when the
            // process dies. BinderProxy created a checked DeadObjectException
            // here, which WindowProcessController catches while updating displays.
            let status = if status.local_exception().is_none()
                && status.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED
                && status.raw_transaction_error() == binder::StatusCode::DEAD_OBJECT as i32
            {
                // DEAD_OBJECT does not depend on the request parcel size.
                native_binder_death::proxy::transaction_failure(status.raw_transaction_error(), 0)
            } else {
                status
            };
            native_binder_death::failure::status_to_callback_failure(status)
        })
}

/// Sends the original ActivityConfigurationChangeItem or MoveToDisplayItem to this Activity.
pub fn schedule_activity_configuration(thread: &SpIBinder, token: &SpIBinder,
    override_config: &crate::native_configuration::Configuration, display_id: Option<i32>)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::
        INativeApplicationThread::INativeApplicationThread;
    let wire = configuration_transport::configuration_to_aidl(override_config)
        .map_err(|error| native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, error)))?;
    let failure = native_binder_death::failure::status_to_callback_failure;
    let endpoint: binder::Strong<dyn INativeApplicationThread> = thread.clone()
        .into_interface().map_err(binder::Status::from).map_err(failure)?;
    match display_id {
        Some(display) => endpoint.scheduleActivityMovedToDisplay(token, display, &wire),
        None => endpoint.scheduleActivityConfigurationChange(token, &wire),
    }.map_err(failure)
}

/// Original remote ClientLifecycleManager send of LaunchActivityItem and its final state.
/// Local typed scheduling must not run this Parcel codec or replace the same Info/config.
pub fn schedule_launch_activity(thread: &SpIBinder, token: Option<&SpIBinder>,
    launch: &launch_activity_transport::LaunchActivityData, and_resume: bool,
    should_send_compat_fake_focus: bool,
    write_application: launch_activity_transport::ApplicationInfoWriter) -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
        NativeActivityClientTransaction::NativeActivityClientTransaction,
        NativeActivityCallbackItem::NativeActivityCallbackItem,
    };
    if !thread.is_remote() {
        return Err(native_binder_death::failure::callback_failure_to_status(
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "same-process typed Launch transaction is not paired; do not force a Parcel copy"))));
    }
    let item = launch_activity_transport::launch_to_aidl(launch,write_application)
        .map_err(launch_activity_transport::LaunchTransportError::into_status)?;
    let lifecycle = launch_lifecycle_request(and_resume, launch.is_forward, should_send_compat_fake_focus);
    let transaction = NativeActivityClientTransaction {
        activityToken: token.cloned(),
        callbacks: Some(vec![Some(NativeActivityCallbackItem::Launch(item))]),
        lifecycleRequest: Some(lifecycle),
    };
    // Keep the complete request rooted until schedule succeeds or throws. Rust Drop after
    // a failure releases only this local value; it does not execute a compensating recycle
    // or alter Record lists/options already committed by the original producer.
    send_lifecycle_transaction(thread, transaction)
}

fn launch_lifecycle_request(and_resume: bool, is_forward: bool, should_send_compat_fake_focus: bool)
    -> native_application_thread_aidl::aidl::android::app::nativeactivitythread::
        NativeActivityLifecycleItem::NativeActivityLifecycleItem {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
        NativeActivityLifecycleItem::NativeActivityLifecycleItem,
        NativeResumeActivityItem::NativeResumeActivityItem,
        NativePauseActivityItem::NativePauseActivityItem,
    };
    if and_resume {
        NativeActivityLifecycleItem::Resume(NativeResumeActivityItem {
            processState: -1, updateProcessState: false, isForward: is_forward,
            shouldSendCompatFakeFocus: should_send_compat_fake_focus,
        })
    } else {
        NativeActivityLifecycleItem::Pause(NativePauseActivityItem {
            finished: false, userLeaving: false, configChanges: 0, dontReport: true,
            autoEnteringPip: false,
        })
    }
}

/// Sends ActivityRelaunchItem and the original final Resume or Pause on the same APP Binder.
pub fn schedule_relaunch_activity(thread: &SpIBinder, token: &SpIBinder,
    data: &launch_activity_transport::ActivityRelaunchData, and_resume: bool,
    is_forward: bool, should_send_compat_fake_focus: bool) -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
        NativeActivityClientTransaction::NativeActivityClientTransaction,
        NativeActivityCallbackItem::NativeActivityCallbackItem,
    };
    let item = launch_activity_transport::relaunch_to_aidl(data)
        .map_err(launch_activity_transport::LaunchTransportError::into_status)?;
    send_lifecycle_transaction(thread, NativeActivityClientTransaction {
        activityToken: Some(token.clone()),
        callbacks: Some(vec![Some(NativeActivityCallbackItem::Relaunch(item))]),
        lifecycleRequest: Some(launch_lifecycle_request(and_resume, is_forward, should_send_compat_fake_focus)),
    })
}

/// Original TopResumedActivityChangeItem callback on the same IApplicationThread transaction.
/// The final lifecycle request is null; the receiving executor runs execute then postExecute.
pub fn schedule_top_resumed_activity_changed(thread: &SpIBinder, token: Option<&SpIBinder>,
    on_top: bool) -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
        NativeActivityClientTransaction::NativeActivityClientTransaction,
        NativeActivityCallbackItem::NativeActivityCallbackItem,
    };
    send_lifecycle_transaction(thread, NativeActivityClientTransaction {
        activityToken: token.cloned(),
        callbacks: Some(vec![Some(NativeActivityCallbackItem::TopResumed(on_top))]),
        lifecycleRequest: None,
    })
}

/// Sends the original NewIntentItem through the same IApplicationThread transaction.
pub fn schedule_new_intents(thread: &SpIBinder, token: &SpIBinder,
    intents: &launch_activity_transport::PendingNewIntents, resume: bool) -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
        NativeActivityClientTransaction::NativeActivityClientTransaction,
    };
    send_lifecycle_transaction(thread, NativeActivityClientTransaction {
        activityToken: Some(token.clone()),
        callbacks: Some(vec![Some(new_intent_callback(intents, resume)?)]),
        lifecycleRequest: None,
    })
}

fn new_intent_callback(intents: &launch_activity_transport::PendingNewIntents, resume: bool)
    -> binder::Result<native_application_thread_aidl::aidl::android::app::nativeactivitythread::
        NativeActivityCallbackItem::NativeActivityCallbackItem> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
        NativeActivityCallbackItem::NativeActivityCallbackItem,
        NativeNewIntentItem::NativeNewIntentItem,
    };
    let intents = launch_activity_transport::write_new_intents(Some(intents))
        .map_err(launch_activity_transport::LaunchTransportError::from)
        .map_err(launch_activity_transport::LaunchTransportError::into_status)?;
    Ok(NativeActivityCallbackItem::NewIntent(NativeNewIntentItem { intents, resume }))
}

const ANDROID_USER_RANGE: u32 = 100_000;

/// Original scheduleEnterAnimationComplete on the already-retained same APP Binder.
/// A null Activity token remains null; the receiving H performs the original map lookup.
pub fn schedule_enter_animation_complete(thread: &SpIBinder, token: Option<&SpIBinder>)
    -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::
        INativeApplicationThread::INativeApplicationThread;
    let endpoint: binder::Strong<dyn INativeApplicationThread> = thread.clone()
        .into_interface().map_err(binder::Status::from)?;
    endpoint.scheduleEnterAnimationComplete(token)
}

/// PauseActivityItem's actual value request. Its final ACK remains synchronous on ACC.
#[derive(Clone, Copy, Debug)]
pub struct PauseActivityRequest {
    /// Original ActivityRecord.finishing at the transaction creation point.
    pub finished: bool,
    /// TaskFragment's original leave flag, not inferred from the new Activity.
    pub user_leaving: bool,
    /// Original ActivityRecord.configChangeFlags at the send point.
    pub config_changes: i32,
    /// Original pauseImmediately/dontReport controls only the postExecute ACK.
    pub dont_report: bool,
    /// Original automatic PiP pause flag, not a default supplied by the receiver.
    pub auto_entering_pip: bool,
}

/// DestroyActivityItem's actual value request. The receiving item is allocated once.
#[derive(Clone, Copy, Debug)]
pub struct DestroyActivityRequest {
    /// Original ActivityRecord.finishing at the transaction creation point.
    pub finished: bool,
    /// Original ActivityRecord.configChangeFlags at the send point.
    pub config_changes: i32,
}

/// Original lifecycle-only scheduleTransaction on the retained IApplicationThread Binder.
pub fn schedule_pause_activity(thread: &SpIBinder, token: Option<&SpIBinder>,
    request: PauseActivityRequest) -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
        NativeActivityClientTransaction::NativeActivityClientTransaction,
        NativeActivityLifecycleItem::NativeActivityLifecycleItem,
        NativePauseActivityItem::NativePauseActivityItem,
    };
    send_lifecycle_transaction(thread, NativeActivityClientTransaction {
        activityToken: token.cloned(),
        callbacks: None,
        lifecycleRequest: Some(NativeActivityLifecycleItem::Pause(NativePauseActivityItem {
            finished: request.finished, userLeaving: request.user_leaving,
            configChanges: request.config_changes, dontReport: request.dont_report,
            autoEnteringPip: request.auto_entering_pip,
        })),
    })
}

/// Original ResumeActivityItem with a reported process state, used for a live activity.
pub fn schedule_resume_activity(thread: &SpIBinder, token: &SpIBinder, process_state: i32,
    is_forward: bool, should_send_compat_fake_focus: bool,
    intents: Option<&launch_activity_transport::PendingNewIntents>) -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
        NativeActivityClientTransaction::NativeActivityClientTransaction,
        NativeActivityLifecycleItem::NativeActivityLifecycleItem,
        NativeResumeActivityItem::NativeResumeActivityItem,
    };
    let callbacks = intents.map(|intents| new_intent_callback(intents, true)).transpose()?
        .map(|item| vec![Some(item)]);
    send_lifecycle_transaction(thread, NativeActivityClientTransaction {
        activityToken: Some(token.clone()),
        callbacks,
        lifecycleRequest: Some(NativeActivityLifecycleItem::Resume(NativeResumeActivityItem {
            processState: process_state,
            updateProcessState: true,
            isForward: is_forward,
            shouldSendCompatFakeFocus: should_send_compat_fake_focus,
        })),
    })
}

/// Original lifecycle-only scheduleTransaction; no Handler is inserted on the server.
pub fn schedule_start_activity(thread: &SpIBinder, token: &SpIBinder,
    options: Option<&crate::native_activity_options::ActivityOptionsReference>) -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
        NativeActivityClientTransaction::NativeActivityClientTransaction,
        NativeActivityLifecycleItem::NativeActivityLifecycleItem,
        NativeStartActivityItem::NativeStartActivityItem,
    };
    let activity_options = options.map(launch_activity_transport::write_options).transpose()
        .map_err(launch_activity_transport::LaunchTransportError::from)
        .map_err(launch_activity_transport::LaunchTransportError::into_status)?;
    send_lifecycle_transaction(thread, NativeActivityClientTransaction {
        activityToken: Some(token.clone()),
        callbacks: None,
        lifecycleRequest: Some(NativeActivityLifecycleItem::Start(NativeStartActivityItem {
            activityOptions: activity_options,
        })),
    })
}

/// Original lifecycle-only scheduleTransaction; no Handler is inserted on the server.
pub fn schedule_stop_activity(thread: &SpIBinder, token: Option<&SpIBinder>, config_changes: i32)
    -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
        NativeActivityClientTransaction::NativeActivityClientTransaction,
        NativeActivityLifecycleItem::NativeActivityLifecycleItem,
        NativeStopActivityItem::NativeStopActivityItem,
    };
    send_lifecycle_transaction(thread, NativeActivityClientTransaction {
        activityToken: token.cloned(), callbacks: None,
        lifecycleRequest: Some(NativeActivityLifecycleItem::Stop(NativeStopActivityItem {
            configChanges: config_changes,
        })),
    })
}

/// Original lifecycle-only scheduleTransaction; no Handler is inserted on the server.
pub fn schedule_destroy_activity(thread: &SpIBinder, token: Option<&SpIBinder>,
    request: DestroyActivityRequest) -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
        NativeActivityClientTransaction::NativeActivityClientTransaction,
        NativeActivityLifecycleItem::NativeActivityLifecycleItem,
        NativeDestroyActivityItem::NativeDestroyActivityItem,
    };
    send_lifecycle_transaction(thread, NativeActivityClientTransaction {
        activityToken: token.cloned(),
        callbacks: None,
        lifecycleRequest: Some(NativeActivityLifecycleItem::Destroy(NativeDestroyActivityItem {
            finished: request.finished, configChanges: request.config_changes,
        })),
    })
}

fn send_lifecycle_transaction(thread: &SpIBinder,
    transaction: native_application_thread_aidl::aidl::android::app::nativeactivitythread::
        NativeActivityClientTransaction::NativeActivityClientTransaction) -> binder::Result<()> {
    use native_application_thread_aidl::aidl::android::app::nativeactivitythread::
        INativeApplicationThread::INativeApplicationThread;
    let thread: binder::Strong<dyn INativeApplicationThread> = thread.clone()
        .into_interface().map_err(binder::Status::from)?;
    thread.scheduleTransaction(&transaction)
}
/// Byte length of the authoritative native application-image build identifier.
pub const NATIVE_APP_IMAGE_ID_SIZE: usize = 32;

/// API-34 `ApplicationThreadConstants` package cache invalidation commands.
pub const PACKAGE_REMOVED: i32 = 0;
/// External-storage packages became unavailable; cached package resources must be discarded.
pub const EXTERNAL_STORAGE_UNAVAILABLE: i32 = 1;
/// A package is being modified in place without killing its process, so loaded references remain.
pub const PACKAGE_REMOVED_DONT_KILL: i32 = 2;
/// A previously removed package was replaced by its newly installed version.
pub const PACKAGE_REPLACED: i32 = 3;

/// Appended `NativeBindApplicationData` discriminator for the first provider-batch schema.
pub const PROVIDER_BIND_BATCH_PRESENT_V1: i32 = 1;
/// Legacy discriminator carrying only Package's `ApplicationInfo.FLAG_SYSTEM` projection.
pub const BOUND_PACKAGE_APPLICATION_FLAGS_PRESENT_V1: i32 = 1;
/// Complete generation-bound `FLAG_SYSTEM` and `FLAG_DEBUGGABLE` projection.
pub const BOUND_PACKAGE_APPLICATION_FLAGS_PRESENT_V2: i32 = 2;
/// Complete private-Binder suffix for the exact Native PermissionController process.
pub const PERMISSION_CONTROLLER_BINDERS_PRESENT_V1: i32 = 1;
const PERMISSION_CONTROLLER_PACKAGE: &str = "com.android.permissioncontroller";
const AID_APP_START: u32 = 10_000;

/// Fixed owner-specific Binder set injected into one PermissionController bind transaction.
///
/// The producer retains authority/currentness; this type intentionally contains no registry,
/// lookup name, identity override, or Rust owner object. Identity is copied only from the already
/// validated `NativeBindApplicationData` by [`attach_permission_controller_binders_to_aidl`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionControllerBindersCarrier {
    /// Package's private PermissionController projection.
    pub package_service: SpIBinder,
    /// Permission's private PermissionController backend.
    pub permission_service: SpIBinder,
    /// The exact already-published PermissionManager authority from the same composition.
    pub permission_manager: SpIBinder,
    /// AppOps's private PermissionController projection.
    pub app_ops_service: SpIBinder,
    /// Role's per-system-server owner endpoint used by RoleController.
    pub role_service: SpIBinder,
}

/// Appends the complete v1 PermissionController Binder carrier after AMS currentness validation.
///
/// This function rejects overwrite, stale/invalid generations and every non-canonical process
/// shape before changing the wire object. Descriptor and remote/death validation are deliberately
/// repeated by ActivityThread in the receiving app process.
pub fn attach_permission_controller_binders_to_aidl(
    data: &mut NativeBindApplicationData,
    expected_process_generation: u64,
    binders: &PermissionControllerBindersCarrier,
) -> Result<(), String> {
    let existing = &data.permissionControllerBinders;
    if existing.version != 0
        || existing.processGeneration != 0
        || existing.packageGeneration != 0
        || !existing.packageName.is_empty()
        || existing.uid != 0
        || existing.userId != 0
        || existing.packageService.is_some()
        || existing.permissionService.is_some()
        || existing.permissionManager.is_some()
        || existing.appOpsService.is_some()
        || existing.roleService.is_some()
    {
        return Err("PermissionController Binder carrier was already populated".to_owned());
    }
    let uid = wire_uid(data.uid, "process")?;
    let user_id = wire_user_id(data.userId, "process")?;
    let package_uid = wire_uid(data.boundPackageUid, "Package")?;
    let package_generation = u64::try_from(data.boundPackageGeneration)
        .ok()
        .filter(|generation| *generation != 0)
        .ok_or_else(|| "invalid PermissionController Package generation".to_owned())?;
    let storage_generation = u64::try_from(data.storageData.packageGeneration)
        .ok()
        .filter(|generation| *generation != 0)
        .ok_or_else(|| "invalid PermissionController Storage/Package generation".to_owned())?;
    if expected_process_generation == 0
        || data.packageName != PERMISSION_CONTROLLER_PACKAGE
        || data.processName != PERMISSION_CONTROLLER_PACKAGE
        || data.storageData.packageName != data.packageName
        || data.storageData.uid != data.uid
        || data.storageData.userId != data.userId
        || package_uid != uid
        || uid / ANDROID_USER_RANGE != user_id
        || uid % ANDROID_USER_RANGE < AID_APP_START
        || package_generation != storage_generation
        || data.boundPackageApplicationFlagsPresenceVersion
            != BOUND_PACKAGE_APPLICATION_FLAGS_PRESENT_V2
        || !data.boundPackageIsSystemApp
        || data.persistent
        || data.isolated
        || data.sdkSandbox
        || data.restrictedBackupMode
    {
        return Err(
            "PermissionController Binders do not match a current ordinary app bind".to_owned(),
        );
    }
    let process_generation = i64::try_from(expected_process_generation)
        .map_err(|_| "PermissionController process generation exceeds AIDL long".to_owned())?;
    let package_generation = i64::try_from(package_generation)
        .map_err(|_| "PermissionController Package generation exceeds AIDL long".to_owned())?;
    data.permissionControllerBinders = NativePermissionControllerBinders {
        version: PERMISSION_CONTROLLER_BINDERS_PRESENT_V1,
        processGeneration: process_generation,
        packageGeneration: package_generation,
        packageName: data.packageName.clone(),
        uid: data.uid,
        userId: data.userId,
        packageService: Some(binders.package_service.clone()),
        permissionService: Some(binders.permission_service.clone()),
        permissionManager: Some(binders.permission_manager.clone()),
        appOpsService: Some(binders.app_ops_service.clone()),
        roleService: Some(binders.role_service.clone()),
    };
    Ok(())
}

/// The constructor-name subset of ApplicationInfo, without class loaders or VM reflection.
/// This carries no authority or mutable process state; Package remains the source of all names.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ApplicationClassInfo {
    /// Expanded application-level android:name, or null for the framework base Application.
    pub class_name: Option<String>,
    /// Expanded, non-null per-process overrides for this package.
    pub by_process: BTreeMap<String, String>,
    /// Independent appComponentFactory declaration; forcing the base Application does not clear it.
    pub component_factory: Option<String>,
}

impl ApplicationClassInfo {
    /// Decode only Package's declarations; do not select using a Binder caller or package name.
    pub fn from_aidl(data: &NativeApplicationClassInfo) -> Result<Self, String> {
        if data.processNames.len() != data.processClassNames.len() {
            return Err("ApplicationInfo process/class arrays differ in length".to_owned());
        }
        let mut by_process = BTreeMap::new();
        for (process, class) in data.processNames.iter().zip(&data.processClassNames) {
            if by_process.insert(process.clone(), class.clone()).is_some() {
                return Err("ApplicationInfo repeats a process class declaration".to_owned());
            }
        }
        Ok(Self { class_name: data.className.clone(), by_process,
            component_factory: data.componentFactory.clone() })
    }

    /// Original ApplicationInfo.getCustomApplicationClassNameForProcess + LoadedApk's
    /// forceDefaultAppClass. Factory choice is deliberately not part of this operation.
    pub fn application_class_for_process(&self, process: &str, force_default: bool) -> &str {
        if force_default { return "android.app.Application"; }
        self.by_process.get(process).or(self.class_name.as_ref())
            .map_or("android.app.Application", String::as_str)
    }

    /// Encode the same declarations for the existing application-thread transport.
    pub fn to_aidl(&self) -> NativeApplicationClassInfo {
        NativeApplicationClassInfo { className: self.class_name.clone(),
            processNames: self.by_process.keys().cloned().collect(),
            processClassNames: self.by_process.values().cloned().collect(),
            componentFactory: self.component_factory.clone() }
    }
}

/// Immutable Package/Storage facts appended to one `bindApplication` transaction.
///
/// The carrier is deliberately process-local.  Its decoder validates the complete AIDL tuple
/// before ActivityThread builds its one `LoadedPackage` registry entry; it never re-queries or
/// derives Package facts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoundPackageBindCarrier {
    /// Same-snapshot original native library inputs, not loader policy.
    pub native_libraries: native_library_paths::NativeLibraryNamespaceInfo,
    /// Original ApplicationInfo declarations; selection uses the receiving process name.
    pub application_classes: ApplicationClassInfo,
    /// Non-zero Package snapshot generation, equal to `storageData.packageGeneration`.
    pub package_generation: u64,
    /// Package-owned `ApplicationInfo.FLAG_SYSTEM` fact for `package_generation`.
    pub is_system_app: bool,
    /// Package-owned `ApplicationInfo.FLAG_DEBUGGABLE` fact for `package_generation`.
    pub is_debuggable: bool,
    /// Package-owned shared-UID membership fact for the bound package.
    pub shared_uid: bool,
    /// Canonical absolute base-code path supplied by Package.
    pub base_code_path: String,
    /// Exact unique split-name to canonical-code-path mapping supplied by Package.
    pub split_code_paths: BTreeMap<String, String>,
    /// Canonical absolute Native runtime path supplied by Package/ProcessList.
    pub native_runtime_path: String,
    /// Exact Package/ProcessRecord-selected ISA; ActivityThread does not derive it from the path.
    pub selected_isa: String,
    /// Canonical loadable-image path, distinct from the launcher executable.
    pub native_image_path: String,
    /// Build-produced identity of the exact loadable image.
    pub native_image_id: [u8; NATIVE_APP_IMAGE_ID_SIZE],
}

fn canonical_absolute_path(value: &str) -> bool {
    if value.is_empty() || value.contains('\0') {
        return false;
    }
    let mut components = Path::new(value).components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

fn read_only_system_image_path(value: &str) -> bool {
    [
        "/system",
        "/system_ext",
        "/product",
        "/vendor",
        "/odm",
        "/apex",
    ]
    .iter()
    .any(|root| {
        value
            .strip_prefix(root)
            .map_or(false, |suffix| suffix.starts_with('/') && suffix.len() > 1)
    })
}

fn wire_uid(value: i32, field: &str) -> Result<u32, String> {
    u32::try_from(value).map_err(|_| format!("bindApplication {field} UID is negative: {value}"))
}

fn wire_user_id(value: i32, field: &str) -> Result<u32, String> {
    u32::try_from(value)
        .map_err(|_| format!("bindApplication {field} user ID is negative: {value}"))
}

/// Validates and decodes the complete bound-Package suffix of `NativeBindApplicationData`.
///
/// The Package UID is used only to verify the normal versus isolated/SDK-sandbox route.  The
/// returned facts retain the process UID from `storageData`, because that is the one exact
/// `LoadedApk`/Context identity ActivityThread will bind and register.
pub fn bound_package_from_aidl(
    data: &NativeBindApplicationData,
) -> Result<BoundPackageBindCarrier, String> {
    let process_uid = wire_uid(data.uid, "process")?;
    let storage_uid = wire_uid(data.storageData.uid, "storage")?;
    if storage_uid != process_uid {
        return Err("bindApplication storage UID does not match its process UID".to_owned());
    }
    let user_id = wire_user_id(data.userId, "process")?;
    let storage_user_id = wire_user_id(data.storageData.userId, "storage")?;
    if storage_user_id != user_id {
        return Err(
            "bindApplication storage user ID does not match its process user ID".to_owned(),
        );
    }
    let package_uid = wire_uid(data.boundPackageUid, "bound Package")?;
    if process_uid / ANDROID_USER_RANGE != user_id || package_uid / ANDROID_USER_RANGE != user_id {
        return Err(
            "bindApplication process and bound Package UIDs do not belong to its user".to_owned(),
        );
    }
    if data.isolated && data.sdkSandbox {
        return Err("bindApplication cannot be both isolated and SDK sandbox".to_owned());
    }
    if data.isolated || data.sdkSandbox {
        if process_uid == package_uid {
            return Err(
                "bindApplication isolated/SDK-sandbox process reused its Package UID".to_owned(),
            );
        }
        if data.storageData.appDataAllowed {
            return Err(
                "bindApplication isolated/SDK-sandbox process supplied app-data storage".to_owned(),
            );
        }
    } else if process_uid != package_uid {
        return Err("bindApplication ordinary process UID differs from its Package UID".to_owned());
    }

    let storage_generation = u64::try_from(data.storageData.packageGeneration)
        .ok()
        .filter(|generation| *generation != 0)
        .ok_or_else(|| {
            format!(
                "bindApplication storage Package generation {} is invalid",
                data.storageData.packageGeneration
            )
        })?;
    let package_generation = u64::try_from(data.boundPackageGeneration)
        .ok()
        .filter(|generation| *generation != 0)
        .ok_or_else(|| {
            format!(
                "bindApplication bound Package generation {} is invalid",
                data.boundPackageGeneration
            )
        })?;
    if package_generation != storage_generation {
        return Err(format!(
            "bindApplication bound Package generation {package_generation} does not match storage generation {storage_generation}"
        ));
    }
    if data.boundPackageApplicationFlagsPresenceVersion
        != BOUND_PACKAGE_APPLICATION_FLAGS_PRESENT_V2
    {
        return Err(format!(
            "bindApplication bound Package ApplicationInfo flags presence/version {} is unsupported",
            data.boundPackageApplicationFlagsPresenceVersion
        ));
    }
    if !canonical_absolute_path(&data.boundPackageBaseCodePath)
        || !canonical_absolute_path(&data.boundPackageNativeRuntimePath)
    {
        return Err(
            "bindApplication bound Package code/runtime paths are not canonical absolute paths"
                .to_owned(),
        );
    }
    if data.boundPackageSelectedIsa.is_empty()
        || data.boundPackageSelectedIsa.as_bytes().contains(&0)
        || data.boundPackageSelectedIsa.contains('/')
        || !canonical_absolute_path(&data.boundPackageNativeImagePath)
        || !read_only_system_image_path(&data.boundPackageNativeImagePath)
        || data.boundPackageNativeImagePath == data.boundPackageNativeRuntimePath
    {
        return Err(
            "bindApplication Native image ISA/path facts are invalid or not independent".to_owned(),
        );
    }
    let native_image_id: [u8; NATIVE_APP_IMAGE_ID_SIZE] = data
        .boundPackageNativeImageId
        .as_slice()
        .try_into()
        .map_err(|_| {
            format!(
                "bindApplication Native image ID has {} bytes, expected {NATIVE_APP_IMAGE_ID_SIZE}",
                data.boundPackageNativeImageId.len()
            )
        })?;
    if native_image_id.iter().all(|byte| *byte == 0) {
        return Err("bindApplication Native image ID is all zero".to_owned());
    }
    if data.boundPackageSplitNames.len() != data.boundPackageSplitCodePaths.len() {
        return Err(
            "bindApplication bound Package split-name/path arrays have different lengths"
                .to_owned(),
        );
    }
    let mut code_paths = BTreeSet::new();
    code_paths.insert(data.boundPackageBaseCodePath.clone());
    let mut split_code_paths = BTreeMap::new();
    for (name, path) in data
        .boundPackageSplitNames
        .iter()
        .zip(data.boundPackageSplitCodePaths.iter())
    {
        if name.is_empty()
            || name.contains('\0')
            || !canonical_absolute_path(path)
            || !code_paths.insert(path.clone())
        {
            return Err(
                "bindApplication bound Package split names or code paths are invalid/duplicated"
                    .to_owned(),
            );
        }
        if split_code_paths
            .insert(name.clone(), path.clone())
            .is_some()
        {
            return Err("bindApplication bound Package split names are duplicated".to_owned());
        }
    }
    Ok(BoundPackageBindCarrier {
        native_libraries: native_library_paths::NativeLibraryNamespaceInfo::from_wire(&data.boundPackageNativeLibraries)?,
        application_classes: ApplicationClassInfo::from_aidl(&data.applicationClasses)?,
        package_generation,
        is_system_app: data.boundPackageIsSystemApp,
        is_debuggable: data.boundPackageIsDebuggable,
        shared_uid: data.boundPackageSharedUid,
        base_code_path: data.boundPackageBaseCodePath.clone(),
        split_code_paths,
        native_runtime_path: data.boundPackageNativeRuntimePath.clone(),
        selected_isa: data.boundPackageSelectedIsa.clone(),
        native_image_path: data.boundPackageNativeImagePath.clone(),
        native_image_id,
    })
}

/// Process-local form shared by the AMS producer and ActivityThread consumer conversion seams.
///
/// `T` remains the D05 owner model. This carrier never copies or interprets ProviderInfo fields;
/// the required codec below is the one place where the frozen D05 adapter supplies that mapping.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderBindBatchCarrier<T> {
    /// Non-zero AMS `ProcessRecord.startSeq` for the process receiving this bind transaction.
    pub process_generation: u64,
    /// Non-zero Package snapshot generation shared with the bind carrier's storage projection.
    pub package_generation: u64,
    /// Complete ProviderInfo values in AMS's stable `initOrder`; an empty snapshot stays empty.
    pub providers: Vec<T>,
}

/// D05-owned complete `ContentProviderPublicationInfo` wire conversion.
///
/// The application-thread owner deliberately does not duplicate the private D05 field mapping or
/// validation. Integration must inject the D05 adapter implementation on both encode and decode.
pub trait ContentProviderInfoWireCodec {
    /// D05's complete, generation-bound ProviderInfo owner model.
    type ProviderInfo;

    /// Encodes every ProviderInfo field into the shared D05 wire type without defaults or loss.
    ///
    /// An error rejects the whole ordered batch before the bind carrier's presence/version or
    /// batch fields are changed.
    fn encode_provider_info(
        &self,
        info: &Self::ProviderInfo,
    ) -> Result<NativeContentProviderInfo, String>;

    /// Decodes and validates every field of one D05 wire ProviderInfo into the owner model.
    ///
    /// The enclosing decoder reports the ordered array index on failure and returns no partial
    /// batch to ActivityThread.
    fn decode_provider_info(
        &self,
        wire: &NativeContentProviderInfo,
    ) -> Result<Self::ProviderInfo, String>;
}

/// Fail-closed validation or codec failure for the bindApplication provider-batch carrier.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProviderBindBatchWireError {
    /// The appended discriminator is zero, identifying a legacy wire with no provider batch.
    MissingProviderBindBatch,
    /// The appended presence/version discriminator is neither legacy zero nor supported v1.
    UnsupportedPresenceVersion(i32),
    /// The trusted process-side expected `startSeq` supplied to the conversion seam is zero.
    InvalidExpectedProcessGeneration,
    /// `storageData.packageGeneration` is negative or zero and cannot identify a Package snapshot.
    InvalidStoragePackageGeneration(i64),
    /// The wire batch process generation is negative or zero.
    InvalidProcessGeneration(i64),
    /// The wire batch Package generation is negative or zero.
    InvalidPackageGeneration(i64),
    /// The batch belongs to a different process incarnation than the bind transaction.
    ProcessGenerationMismatch {
        /// Trusted non-zero `ProcessRecord.startSeq` for this bind transaction.
        expected: u64,
        /// Non-zero process generation carried by the provider batch.
        actual: u64,
    },
    /// The batch and bind storage projection were produced from different Package snapshots.
    PackageGenerationMismatch {
        /// Non-zero Package generation carried by `storageData` in the same bind transaction.
        expected: u64,
        /// Non-zero Package generation carried by the provider batch.
        actual: u64,
    },
    /// A validated unsigned generation cannot be represented by an AIDL signed `long`.
    GenerationExceedsAidlLong {
        /// Stable name of the process or Package generation field that overflowed.
        field: &'static str,
        /// Unsigned generation which exceeded `i64::MAX`.
        generation: u64,
    },
    /// D05 rejected one complete ProviderInfo while encoding or decoding the ordered batch.
    ProviderInfo {
        /// Zero-based position in the unchanged AMS provider order.
        index: usize,
        /// D05 codec validation or conversion error; no partial batch is committed or returned.
        message: String,
    },
}

impl std::fmt::Display for ProviderBindBatchWireError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingProviderBindBatch => formatter.write_str(
                "bindApplication is missing the mandatory generation-bound provider batch",
            ),
            Self::UnsupportedPresenceVersion(version) => {
                write!(
                    formatter,
                    "unsupported provider batch presence/version {version}"
                )
            }
            Self::InvalidExpectedProcessGeneration => {
                formatter.write_str("bindApplication expected process generation is zero")
            }
            Self::InvalidStoragePackageGeneration(generation) => write!(
                formatter,
                "bindApplication storage Package generation {generation} is invalid"
            ),
            Self::InvalidProcessGeneration(generation) => {
                write!(
                    formatter,
                    "provider process generation {generation} is invalid"
                )
            }
            Self::InvalidPackageGeneration(generation) => {
                write!(
                    formatter,
                    "provider Package generation {generation} is invalid"
                )
            }
            Self::ProcessGenerationMismatch { expected, actual } => write!(
                formatter,
                "provider process generation {actual} does not match bind startSeq {expected}"
            ),
            Self::PackageGenerationMismatch { expected, actual } => write!(
                formatter,
                "provider Package generation {actual} does not match storage snapshot {expected}"
            ),
            Self::GenerationExceedsAidlLong { field, generation } => write!(
                formatter,
                "{field} generation {generation} exceeds AIDL long"
            ),
            Self::ProviderInfo { index, message } => {
                write!(
                    formatter,
                    "provider info at ordered index {index} is invalid: {message}"
                )
            }
        }
    }
}

impl std::error::Error for ProviderBindBatchWireError {}

fn storage_package_generation(
    data: &NativeBindApplicationData,
) -> Result<u64, ProviderBindBatchWireError> {
    let generation = data.storageData.packageGeneration;
    u64::try_from(generation)
        .ok()
        .filter(|generation| *generation != 0)
        .ok_or(ProviderBindBatchWireError::InvalidStoragePackageGeneration(
            generation,
        ))
}

fn validate_provider_bind_batch_generations(
    data: &NativeBindApplicationData,
    expected_process_generation: u64,
    process_generation: u64,
    package_generation: u64,
) -> Result<(), ProviderBindBatchWireError> {
    if expected_process_generation == 0 {
        return Err(ProviderBindBatchWireError::InvalidExpectedProcessGeneration);
    }
    if process_generation != expected_process_generation {
        return Err(ProviderBindBatchWireError::ProcessGenerationMismatch {
            expected: expected_process_generation,
            actual: process_generation,
        });
    }
    let storage_generation = storage_package_generation(data)?;
    if package_generation != storage_generation {
        return Err(ProviderBindBatchWireError::PackageGenerationMismatch {
            expected: storage_generation,
            actual: package_generation,
        });
    }
    Ok(())
}

/// Atomically appends a complete v1 provider batch to an existing bindApplication carrier.
///
/// The carrier's process generation must equal `expected_process_generation`, the trusted
/// `ProcessRecord.startSeq`; its Package generation must equal `data.storageData`'s snapshot.
/// Both generations must be non-zero and fit AIDL `long`. ProviderInfo codec conversion finishes
/// before either wire field is changed, so a failure cannot leave a presence marker paired with a
/// partial/default batch. Input order is retained and a zero-length provider vector remains an
/// explicit, present v1 batch.
pub fn attach_provider_bind_batch_to_aidl<C: ContentProviderInfoWireCodec>(
    data: &mut NativeBindApplicationData,
    expected_process_generation: u64,
    batch: &ContentProviderBindBatchCarrier<C::ProviderInfo>,
    codec: &C,
) -> Result<(), ProviderBindBatchWireError> {
    validate_provider_bind_batch_generations(
        data,
        expected_process_generation,
        batch.process_generation,
        batch.package_generation,
    )?;
    let process_generation = i64::try_from(batch.process_generation).map_err(|_| {
        ProviderBindBatchWireError::GenerationExceedsAidlLong {
            field: "provider process",
            generation: batch.process_generation,
        }
    })?;
    let package_generation = i64::try_from(batch.package_generation).map_err(|_| {
        ProviderBindBatchWireError::GenerationExceedsAidlLong {
            field: "provider package",
            generation: batch.package_generation,
        }
    })?;
    let providers = batch
        .providers
        .iter()
        .enumerate()
        .map(|(index, info)| {
            codec
                .encode_provider_info(info)
                .map_err(|message| ProviderBindBatchWireError::ProviderInfo { index, message })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let wire = NativeContentProviderBindBatch {
        processGeneration: process_generation,
        packageGeneration: package_generation,
        providers,
    };
    data.providerBatch = wire;
    data.providerBatchPresenceVersion = PROVIDER_BIND_BATCH_PRESENT_V1;
    Ok(())
}

/// Validates and decodes the mandatory v1 batch without changing provider ordering.
///
/// Presence/version zero is the exact legacy/missing error and unknown versions are rejected.
/// V1 rejects zero/negative wire generations, a process generation different from the trusted
/// bind `startSeq`, and a Package generation different from `storageData.packageGeneration`.
/// All generation checks precede codec calls; codec failure returns no partial owner batch. A
/// non-null zero-length provider array decodes successfully as an authoritative empty snapshot.
pub fn provider_bind_batch_from_aidl<C: ContentProviderInfoWireCodec>(
    data: &NativeBindApplicationData,
    expected_process_generation: u64,
    codec: &C,
) -> Result<ContentProviderBindBatchCarrier<C::ProviderInfo>, ProviderBindBatchWireError> {
    let wire = match data.providerBatchPresenceVersion {
        0 => return Err(ProviderBindBatchWireError::MissingProviderBindBatch),
        PROVIDER_BIND_BATCH_PRESENT_V1 => &data.providerBatch,
        version => {
            return Err(ProviderBindBatchWireError::UnsupportedPresenceVersion(
                version,
            ))
        }
    };
    let process_generation = u64::try_from(wire.processGeneration)
        .ok()
        .filter(|generation| *generation != 0)
        .ok_or(ProviderBindBatchWireError::InvalidProcessGeneration(
            wire.processGeneration,
        ))?;
    let package_generation = u64::try_from(wire.packageGeneration)
        .ok()
        .filter(|generation| *generation != 0)
        .ok_or(ProviderBindBatchWireError::InvalidPackageGeneration(
            wire.packageGeneration,
        ))?;
    validate_provider_bind_batch_generations(
        data,
        expected_process_generation,
        process_generation,
        package_generation,
    )?;
    let providers = wire
        .providers
        .iter()
        .enumerate()
        .map(|(index, info)| {
            codec
                .decode_provider_info(info)
                .map_err(|message| ProviderBindBatchWireError::ProviderInfo { index, message })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let batch = ContentProviderBindBatchCarrier {
        process_generation,
        package_generation,
        providers,
    };
    Ok(batch)
}

/// Converts the shared process-local Intent value into the application-thread wire payload.
pub fn intent_to_aidl(intent: &Intent) -> NativeIntent {
    NativeIntent {
        action: intent.action.clone(),
        dataUri: intent.data_uri.clone(),
        mimeType: intent.mime_type.clone(),
        identifier: intent.identifier.clone(),
        packageName: intent.package_name.clone(),
        component: intent.component.as_ref().map(component_to_aidl),
        categories: intent.categories.iter().cloned().collect(),
        flags: intent.flags as i32,
        dataScheme: intent.data.scheme.clone(),
        dataHost: intent.data.host.clone(),
        dataPort: intent.data.port.unwrap_or(-1),
        dataPath: intent.data.path.clone(),
        dataSchemeSpecificPart: intent.data.scheme_specific_part.clone(),
        hasDataUri: intent.data.has_uri || intent.data_uri.is_some(),
        hasClientLabel: intent.client_label.is_some(),
        clientLabel: intent.client_label.unwrap_or(0),
        clientIntent: intent.client_intent.clone(),
        hasAlarmCount: intent.alarm_count.is_some(),
        alarmCount: intent.alarm_count.unwrap_or(0),
        hasRebootNowait: intent.reboot_nowait.is_some(),
        rebootNowait: intent.reboot_nowait.unwrap_or(0),
        hasExtraDockState: intent.extra_dock_state.is_some(),
        extraDockState: intent.extra_dock_state.unwrap_or(0),
        hasExtraHdmiPluggedState: intent.extra_hdmi_plugged_state.is_some(),
        extraHdmiPluggedState: intent.extra_hdmi_plugged_state.unwrap_or(false),
        hasExtraSubscriptionIndex: intent.extra_subscription_index.is_some(),
        extraSubscriptionIndex: intent.extra_subscription_index.unwrap_or(0),
        hasExtraSlotIndex: intent.extra_slot_index.is_some(),
        extraSlotIndex: intent.extra_slot_index.unwrap_or(0),
        hasExtraDeviceType: intent.extra_device_type.is_some(),
        extraDeviceType: intent.extra_device_type.unwrap_or(0),
        hasExtraIsActive: intent.extra_is_active.is_some(),
        extraIsActive: intent.extra_is_active.unwrap_or(false),
        hasExtraRealtimeNs: intent.extra_realtime_ns.is_some(),
        extraRealtimeNs: intent.extra_realtime_ns.unwrap_or(0),
        hasExtraStartReason: intent.extra_start_reason.is_some(),
        extraStartReason: intent.extra_start_reason.clone(),
        hasExtraFromHomeKey: intent.extra_from_home_key.is_some(),
        extraFromHomeKey: intent.extra_from_home_key.unwrap_or(false),
        hasExtraText: intent.extra_text.is_some(),
        extraText: intent.extra_text.clone(),
        hasExtraTime: intent.extra_time.is_some(),
        extraTime: intent.extra_time.unwrap_or(0),
        hasExtraConditionId: intent.extra_condition_id.is_some(),
        extraConditionId: intent.extra_condition_id.clone(),
        extraConditionIdUriType: intent.extra_condition_id_uri_type,
        hasExtraKey: intent.extra_key.is_some(),
        extraKey: intent.extra_key.clone(),
        hasExtraPhoneState: intent.extra_phone_state.is_some(),
        extraPhoneState: intent.extra_phone_state.clone().flatten(),
        hasExtraDistractionRestrictions: intent.extra_distraction_restrictions.is_some(),
        extraDistractionRestrictions: intent.extra_distraction_restrictions.unwrap_or(0),
        hasExtraSettingName: intent.extra_setting_name.is_some(),
        extraSettingName: intent.extra_setting_name.clone().flatten(),
        hasExtraSettingNewValue: intent.extra_setting_new_value.is_some(),
        extraSettingNewValue: intent.extra_setting_new_value.clone().flatten(),
        hasExtraSettingRestoredFromSdkInt: intent.extra_setting_restored_from_sdk_int.is_some(),
        extraSettingRestoredFromSdkInt: intent.extra_setting_restored_from_sdk_int.unwrap_or(0),
        hasExtraUserId: intent.extra_user_id.is_some(),
        extraUserId: intent.extra_user_id.unwrap_or(0),
        hasExtraAutomaticZenRuleId: intent.extra_automatic_zen_rule_id.is_some(),
        extraAutomaticZenRuleId: intent.extra_automatic_zen_rule_id.clone(),
        hasExtraAutomaticZenRuleStatus: intent.extra_automatic_zen_rule_status.is_some(),
        extraAutomaticZenRuleStatus: intent.extra_automatic_zen_rule_status.unwrap_or(0),
        hasExtraInputMethodId: intent.extra_input_method_id.is_some(),
        extraInputMethodId: intent.extra_input_method_id.clone(),
        timeZone: intent.time_zone.clone(),
        hasExtraUid: intent.extra_uid.is_some(), extraUid: intent.extra_uid.unwrap_or(0),
        hasExtraUserHandle: intent.extra_user_handle.is_some(),
        extraUserHandle: intent.extra_user_handle.unwrap_or(0),
        hasExtraUser: intent.extra_user.is_some(),
        extraUserIsNull: intent.extra_user == Some(None),
        extraUserIdentifier: intent.extra_user.flatten().unwrap_or(0),
        hasExtraReplacing: intent.extra_replacing.is_some(),
        extraReplacing: intent.extra_replacing.unwrap_or(false),
        hasExtraRemovedForAllUsers: intent.extra_removed_for_all_users.is_some(),
        extraRemovedForAllUsers: intent.extra_removed_for_all_users.unwrap_or(false),
        hasExtraPackages: intent.extra_packages.is_some(),
        extraPackages: intent.extra_packages.as_ref().and_then(|array| array.as_ref()).map(|array|
            array.as_ref().clone()),
        hasExtraChangedPackageList: intent.extra_changed_package_list.is_some(),
        extraChangedPackageList: intent.extra_changed_package_list.as_ref().and_then(|array| array.as_ref()).map(|array|
            array.as_ref().clone()),
        hasExtraChangedUidList: intent.extra_changed_uid_list.is_some(),
        hasExtraChangedComponentNameList: intent.extra_changed_component_name_list.is_some(),
        extraChangedComponentNameList: intent.extra_changed_component_name_list.as_ref()
            .and_then(|array| array.as_ref()).map(|array| array.as_ref().clone()),
        hasExtraChangedComponentName: intent.extra_changed_component_name.is_some(),
        extraChangedComponentName: intent.extra_changed_component_name.clone().flatten(),
        hasExtraDontKillApp: intent.extra_dont_kill_app.is_some(),
        extraDontKillApp: intent.extra_dont_kill_app.unwrap_or(false),
        hasExtraReason: intent.extra_reason.is_some(),
        extraReason: intent.extra_reason.clone().flatten(),
        extraChangedUidList: intent.extra_changed_uid_list.as_ref().and_then(|array| array.as_ref())
            .map(|array| array.as_ref().clone()),
        hasExtraFromForegroundApp: intent.extra_from_foreground_app.is_some(),
        extraFromForegroundApp: intent.extra_from_foreground_app.unwrap_or(false),
        hasExtraAppWidgetId: intent.extra_app_widget_id.is_some(),
        extraAppWidgetId: intent.extra_app_widget_id.unwrap_or(0),
        hasExtraAppWidgetIds: intent.extra_app_widget_ids.is_some(),
        extraAppWidgetIds: intent.extra_app_widget_ids.as_ref().and_then(|value| value.as_ref())
            .map(|value| value.as_ref().clone()),
        hasExtraResourceType: intent.extra_resource_type.is_some(),
        extraResourceType: intent.extra_resource_type.unwrap_or_default(),
        hasExtraAccountName: intent.extra_account_name.is_some(),
        extraAccountName: intent.extra_account_name.clone().flatten(),
        hasExtraAccountType: intent.extra_account_type.is_some(),
        extraAccountType: intent.extra_account_type.clone().flatten(),
    }
}

/// Validates and converts an application-thread Intent payload back to the shared value.
pub fn intent_from_aidl(intent: &NativeIntent) -> Result<Intent, String> {
    let port = match intent.dataPort {
        -1 => None,
        value if value >= 0 => Some(value),
        value => return Err(format!("invalid Intent data port {value}")),
    };
    if intent.hasExtraConditionId {
        if !(0..=3).contains(&intent.extraConditionIdUriType) {
            return Err(format!("invalid condition_id Uri parcel type {}",
                intent.extraConditionIdUriType));
        }
    } else if intent.extraConditionIdUriType != 0 {
        return Err("condition_id Uri parcel type without condition_id".to_owned());
    }
    if intent.hasExtraPhoneState && intent.hasExtraHdmiPluggedState {
        return Err("Intent state extra has two value types".to_owned());
    }
    let mime_type = intent.mimeType.clone();
    Ok(Intent {
        action: intent.action.clone(),
        data_uri: intent.dataUri.clone(),
        mime_type: mime_type.clone(),
        identifier: intent.identifier.clone(),
        package_name: intent.packageName.clone(),
        component: intent.component.as_ref().map(component_from_aidl),
        categories: intent
            .categories
            .iter()
            .cloned()
            .collect::<OrderedStringSet>(),
        flags: intent.flags as u32,
        client_label: intent.hasClientLabel.then_some(intent.clientLabel),
        client_intent: intent.clientIntent.clone(),
        alarm_count: intent.hasAlarmCount.then_some(intent.alarmCount),
        reboot_nowait: intent.hasRebootNowait.then_some(intent.rebootNowait),
        extra_dock_state: intent.hasExtraDockState.then_some(intent.extraDockState),
        extra_hdmi_plugged_state: intent.hasExtraHdmiPluggedState
            .then_some(intent.extraHdmiPluggedState),
        extra_phone_state: intent.hasExtraPhoneState.then(|| intent.extraPhoneState.clone()),
        extra_distraction_restrictions: intent.hasExtraDistractionRestrictions
            .then_some(intent.extraDistractionRestrictions),
        extra_setting_name: intent.hasExtraSettingName.then(|| intent.extraSettingName.clone()),
        extra_setting_new_value: intent.hasExtraSettingNewValue
            .then(|| intent.extraSettingNewValue.clone()),
        extra_setting_restored_from_sdk_int: intent.hasExtraSettingRestoredFromSdkInt
            .then_some(intent.extraSettingRestoredFromSdkInt),
        extra_subscription_index: intent.hasExtraSubscriptionIndex
            .then_some(intent.extraSubscriptionIndex),
        extra_slot_index: intent.hasExtraSlotIndex.then_some(intent.extraSlotIndex),
        extra_device_type: intent.hasExtraDeviceType.then_some(intent.extraDeviceType),
        extra_is_active: intent.hasExtraIsActive.then_some(intent.extraIsActive),
        extra_realtime_ns: intent.hasExtraRealtimeNs.then_some(intent.extraRealtimeNs),
        extra_start_reason: if intent.hasExtraStartReason {
            Some(intent.extraStartReason.clone().ok_or("null EXTRA_START_REASON")?)
        } else {
            None
        },
        extra_text: if intent.hasExtraText {
            Some(intent.extraText.clone().ok_or("null EXTRA_TEXT String")?)
        } else {
            None
        },
        extra_time: intent.hasExtraTime.then_some(intent.extraTime),
        extra_condition_id: if intent.hasExtraConditionId {
            Some(intent.extraConditionId.clone().ok_or("null condition_id Uri")?)
        } else { None },
        extra_condition_id_uri_type: intent.extraConditionIdUriType,
        extra_key: if intent.hasExtraKey {
            Some(intent.extraKey.clone().ok_or("null SnoozeHelper key")?)
        } else { None },
        extra_user_id: intent.hasExtraUserId.then_some(intent.extraUserId),
        extra_automatic_zen_rule_id: if intent.hasExtraAutomaticZenRuleId {
            Some(intent.extraAutomaticZenRuleId.clone()
                .ok_or("null EXTRA_AUTOMATIC_ZEN_RULE_ID")?)
        } else { None },
        extra_automatic_zen_rule_status: intent.hasExtraAutomaticZenRuleStatus
            .then_some(intent.extraAutomaticZenRuleStatus),
        extra_input_method_id: if intent.hasExtraInputMethodId {
            Some(intent.extraInputMethodId.clone().ok_or("null input_method_id")?)
        } else { None },
        time_zone: intent.timeZone.clone(),
        extra_uid: intent.hasExtraUid.then_some(intent.extraUid),
        extra_user_handle: intent.hasExtraUserHandle.then_some(intent.extraUserHandle),
        extra_user: intent.hasExtraUser.then(||
            (!intent.extraUserIsNull).then_some(intent.extraUserIdentifier)),
        extra_replacing: intent.hasExtraReplacing.then_some(intent.extraReplacing),
        extra_removed_for_all_users: intent.hasExtraRemovedForAllUsers
            .then_some(intent.extraRemovedForAllUsers),
        extra_packages: intent.hasExtraPackages.then(|| intent.extraPackages.as_ref().map(|array|
            std::sync::Arc::new(array.clone()))),
        extra_changed_package_list: intent.hasExtraChangedPackageList.then(|| intent.extraChangedPackageList.as_ref().map(|array|
            std::sync::Arc::new(array.clone()))),
        extra_changed_uid_list: intent.hasExtraChangedUidList.then(|| intent.extraChangedUidList.as_ref()
            .map(|array| std::sync::Arc::new(array.clone()))),
        extra_changed_component_name_list: intent.hasExtraChangedComponentNameList.then(||
            intent.extraChangedComponentNameList.as_ref()
                .map(|array| std::sync::Arc::new(array.clone()))),
        extra_changed_component_name: intent.hasExtraChangedComponentName
            .then(|| intent.extraChangedComponentName.clone()),
        extra_dont_kill_app: intent.hasExtraDontKillApp.then_some(intent.extraDontKillApp),
        extra_reason: intent.hasExtraReason.then(|| intent.extraReason.clone()),
        extra_from_home_key: intent.hasExtraFromHomeKey.then_some(intent.extraFromHomeKey),
        extra_from_foreground_app: intent.hasExtraFromForegroundApp
            .then_some(intent.extraFromForegroundApp),
        extra_app_widget_id: intent.hasExtraAppWidgetId.then_some(intent.extraAppWidgetId),
        extra_app_widget_ids: intent.hasExtraAppWidgetIds.then(||
            intent.extraAppWidgetIds.clone().map(std::sync::Arc::new)),
        extra_resource_type: intent.hasExtraResourceType.then_some(intent.extraResourceType),
        extra_account_name: intent.hasExtraAccountName.then(|| intent.extraAccountName.clone()),
        extra_account_type: intent.hasExtraAccountType.then(|| intent.extraAccountType.clone()),
        data: IntentData {
            mime_type,
            scheme: intent.dataScheme.clone(),
            host: intent.dataHost.clone(),
            port,
            path: intent.dataPath.clone(),
            scheme_specific_part: intent.dataSchemeSpecificPart.clone(),
            has_uri: intent.hasDataUri || intent.dataUri.is_some(),
        },
    })
}

#[cfg(test)]
mod broadcast_intent_wire_tests {
    use super::*;

    #[test]
    fn automatic_zen_rule_extras_keep_status_zero_and_absence_distinct() {
        let mut intent = Intent::with_action("android.app.action.AUTOMATIC_ZEN_RULE_STATUS_CHANGED");
        intent.package_name = Some("example.owner".to_owned());
        let absent = intent_to_aidl(&intent);
        assert!(!absent.hasExtraAutomaticZenRuleId);
        assert!(!absent.hasExtraAutomaticZenRuleStatus);

        intent.extra_automatic_zen_rule_id = Some("rule-id".to_owned());
        intent.extra_automatic_zen_rule_status = Some(0);
        let wire = intent_to_aidl(&intent);
        assert!(wire.hasExtraAutomaticZenRuleId);
        assert!(wire.hasExtraAutomaticZenRuleStatus);
        let decoded = intent_from_aidl(&wire).unwrap();
        assert_eq!(decoded.extra_automatic_zen_rule_id.as_deref(), Some("rule-id"));
        assert_eq!(decoded.extra_automatic_zen_rule_status, Some(0));
        assert_eq!(decoded.package_name.as_deref(), Some("example.owner"));
    }

    #[test]
    fn dock_state_distinguishes_missing_and_explicit_undocked() {
        let missing = Intent::with_action("android.intent.action.DOCK_EVENT");
        let missing_wire = intent_to_aidl(&missing);
        assert!(!missing_wire.hasExtraDockState);
        assert_eq!(intent_from_aidl(&missing_wire).unwrap().extra_dock_state, None);

        let mut undocked = missing;
        undocked.extra_dock_state = Some(0);
        let undocked_wire = intent_to_aidl(&undocked);
        assert!(undocked_wire.hasExtraDockState);
        assert_eq!(undocked_wire.extraDockState, 0);
        assert_eq!(intent_from_aidl(&undocked_wire).unwrap().extra_dock_state, Some(0));
    }

    #[test]
    fn hdmi_state_distinguishes_absent_from_explicitly_unplugged() {
        let missing = Intent::with_action("android.intent.action.HDMI_PLUGGED");
        let missing_wire = intent_to_aidl(&missing);
        assert!(!missing_wire.hasExtraHdmiPluggedState);
        assert_eq!(intent_from_aidl(&missing_wire).unwrap().extra_hdmi_plugged_state, None);

        let mut unplugged = missing;
        unplugged.extra_hdmi_plugged_state = Some(false);
        unplugged.add_flags(crate::native_intent::FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT);
        let unplugged_wire = intent_to_aidl(&unplugged);
        assert!(unplugged_wire.hasExtraHdmiPluggedState);
        assert!(!unplugged_wire.extraHdmiPluggedState);
        let restored = intent_from_aidl(&unplugged_wire).unwrap();
        assert_eq!(restored.extra_hdmi_plugged_state, Some(false));
        assert_eq!(restored.flags & crate::native_intent::FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT,
            crate::native_intent::FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT);
    }
}

/// Converts a component identity without changing relative-class spelling.
pub fn component_to_aidl(component: &ComponentName) -> NativeComponentName {
    NativeComponentName {
        packageName: component.package_name().to_owned(),
        className: component.class_name().to_owned(),
    }
}

/// Converts the exact package/class pair supplied by Package/ActiveServices.
pub fn component_from_aidl(component: &NativeComponentName) -> ComponentName {
    ComponentName::new(component.packageName.clone(), component.className.clone())
}

/// Converts the shared API-34 IntentFilter value into its Native receiver wire payload.
pub fn intent_filter_to_aidl(filter: &IntentFilter) -> NativeIntentFilter {
    NativeIntentFilter {
        priority: filter.priority,
        actions: filter.actions.iter().cloned().collect(),
        categories: filter.categories.iter().cloned().collect(),
        mimeTypes: filter.mime_types.clone(),
        schemes: filter.schemes.clone(),
        authorities: filter
            .authorities
            .iter()
            .map(|authority| NativeDataAuthority {
                host: authority.host.clone(),
                port: authority.port.unwrap_or(-1),
            })
            .collect(),
        paths: filter.paths.iter().map(data_pattern_to_aidl).collect(),
        schemeSpecificParts: filter
            .scheme_specific_parts
            .iter()
            .map(data_pattern_to_aidl)
            .collect(),
    }
}

/// Validates a receiver IntentFilter received over the owner-specific Binder boundary.
pub fn intent_filter_from_aidl(filter: &NativeIntentFilter) -> Result<IntentFilter, String> {
    let authorities = filter
        .authorities
        .iter()
        .map(|authority| {
            let port = match authority.port {
                -1 => None,
                value if value >= 0 => Some(value),
                value => return Err(format!("invalid IntentFilter authority port {value}")),
            };
            Ok(DataAuthority {
                host: authority.host.clone(),
                port,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(IntentFilter {
        priority: filter.priority,
        actions: filter.actions.iter().cloned().collect(),
        categories: filter.categories.iter().cloned().collect(),
        mime_types: ordered_unique(&filter.mimeTypes),
        schemes: ordered_unique(&filter.schemes),
        authorities,
        paths: filter
            .paths
            .iter()
            .map(data_pattern_from_aidl)
            .collect::<Result<Vec<_>, _>>()?,
        scheme_specific_parts: filter
            .schemeSpecificParts
            .iter()
            .map(data_pattern_from_aidl)
            .collect::<Result<Vec<_>, _>>()?,
    })
}

fn data_pattern_to_aidl(pattern: &DataPattern) -> NativeDataPattern {
    NativeDataPattern {
        kind: pattern.kind as i32,
        value: pattern.value.clone(),
    }
}

fn data_pattern_from_aidl(pattern: &NativeDataPattern) -> Result<DataPattern, String> {
    let kind = match pattern.kind {
        0 => PatternKind::Literal,
        1 => PatternKind::Prefix,
        2 => PatternKind::SimpleGlob,
        3 => PatternKind::AdvancedGlob,
        4 => PatternKind::Suffix,
        value => return Err(format!("invalid PatternMatcher kind {value}")),
    };
    DataPattern::new(kind, pattern.value.clone())
}

fn ordered_unique(values: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    for value in values {
        if !result.contains(value) {
            result.push(value.clone());
        }
    }
    result
}

#[cfg(test)]
mod bound_package_bind_tests {
    use super::*;

    fn bind_data() -> NativeBindApplicationData {
        let mut data = NativeBindApplicationData::default();
        data.packageName = "org.example.unbundled".to_owned();
        data.uid = 1_001_234;
        data.userId = 10;
        data.storageData.uid = data.uid;
        data.storageData.userId = data.userId;
        data.storageData.packageGeneration = 7;
        data.storageData.appDataAllowed = true;
        data.boundPackageGeneration = 7;
        data.boundPackageUid = data.uid;
        data.boundPackageApplicationFlagsPresenceVersion =
            BOUND_PACKAGE_APPLICATION_FLAGS_PRESENT_V2;
        data.boundPackageIsSystemApp = true;
        data.boundPackageIsDebuggable = true;
        data.boundPackageBaseCodePath = "/data/app/com.example/base.apk".to_owned();
        data.boundPackageNativeLibraries=native_library_paths::NativeLibraryNamespaceInfo{
            library_search_paths:vec!["/system/lib64".into()],
            system_app:true,target_sdk:data.targetSdkVersion,..Default::default()}.to_wire();
        data.boundPackageSplitNames = vec!["feature".to_owned()];
        data.boundPackageSplitCodePaths =
            vec!["/data/app/com.example/split_feature.apk".to_owned()];
        data.boundPackageNativeRuntimePath = "/system/bin/native-app/com.example".to_owned();
        data.boundPackageSelectedIsa = "x86_64".to_owned();
        data.boundPackageNativeImagePath = "/system/lib64/native-app/com.example.so".to_owned();
        data.boundPackageNativeImageId = vec![0x5a; NATIVE_APP_IMAGE_ID_SIZE];
        data
    }

    #[test]
    fn bound_image_facts_are_preserved_without_path_derivation() {
        let carrier = bound_package_from_aidl(&bind_data()).unwrap();
        assert_eq!(carrier.selected_isa, "x86_64");
        assert_eq!(
            carrier.native_image_path,
            "/system/lib64/native-app/com.example.so"
        );
        assert_eq!(carrier.native_image_id, [0x5a; NATIVE_APP_IMAGE_ID_SIZE]);
        assert_ne!(carrier.native_image_path, carrier.native_runtime_path);
        assert!(carrier.is_system_app);
        assert!(carrier.is_debuggable);
    }

    #[test]
    fn application_flags_require_the_versioned_package_generation() {
        let mut data = bind_data();
        data.boundPackageApplicationFlagsPresenceVersion = 0;
        assert!(bound_package_from_aidl(&data)
            .unwrap_err()
            .contains("ApplicationInfo flags presence/version 0 is unsupported"));

        let mut data = bind_data();
        data.boundPackageApplicationFlagsPresenceVersion =
            BOUND_PACKAGE_APPLICATION_FLAGS_PRESENT_V1;
        assert!(bound_package_from_aidl(&data)
            .unwrap_err()
            .contains("ApplicationInfo flags presence/version 1 is unsupported"));

        let mut data = bind_data();
        data.boundPackageApplicationFlagsPresenceVersion = 9;
        assert!(bound_package_from_aidl(&data)
            .unwrap_err()
            .contains("ApplicationInfo flags presence/version 9 is unsupported"));

        let mut data = bind_data();
        data.boundPackageGeneration += 1;
        assert!(bound_package_from_aidl(&data)
            .unwrap_err()
            .contains("does not match storage generation"));
    }

    #[test]
    fn missing_or_derived_image_identity_fails_closed() {
        let mut data = bind_data();
        data.boundPackageNativeImageId.pop();
        assert!(bound_package_from_aidl(&data).is_err());

        let mut data = bind_data();
        data.boundPackageNativeImageId.fill(0);
        assert!(bound_package_from_aidl(&data).is_err());

        let mut data = bind_data();
        data.boundPackageNativeImagePath = data.boundPackageNativeRuntimePath.clone();
        assert!(bound_package_from_aidl(&data).is_err());

        let mut data = bind_data();
        data.boundPackageSelectedIsa.clear();
        assert!(bound_package_from_aidl(&data).is_err());
    }
}

#[cfg(test)]
mod provider_bind_batch_tests {
    use super::*;

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct TestProviderInfo(String);

    struct TestProviderInfoCodec;

    impl ContentProviderInfoWireCodec for TestProviderInfoCodec {
        type ProviderInfo = TestProviderInfo;

        fn encode_provider_info(
            &self,
            info: &Self::ProviderInfo,
        ) -> Result<NativeContentProviderInfo, String> {
            if info.0 == "reject" {
                return Err("codec rejected provider".to_owned());
            }
            let mut wire = NativeContentProviderInfo::default();
            wire.className = info.0.clone();
            Ok(wire)
        }

        fn decode_provider_info(
            &self,
            wire: &NativeContentProviderInfo,
        ) -> Result<Self::ProviderInfo, String> {
            if wire.className == "reject" {
                return Err("codec rejected provider".to_owned());
            }
            Ok(TestProviderInfo(wire.className.clone()))
        }
    }

    fn bind_data() -> NativeBindApplicationData {
        let mut data = NativeBindApplicationData::default();
        data.storageData.packageGeneration = 7;
        data
    }

    fn batch(providers: &[&str]) -> ContentProviderBindBatchCarrier<TestProviderInfo> {
        ContentProviderBindBatchCarrier {
            process_generation: 41,
            package_generation: 7,
            providers: providers
                .iter()
                .map(|provider| TestProviderInfo((*provider).to_owned()))
                .collect(),
        }
    }

    #[test]
    fn legacy_or_default_v1_batch_fails_closed_but_empty_batch_is_present() {
        let mut data = bind_data();
        assert_eq!(
            provider_bind_batch_from_aidl(&data, 41, &TestProviderInfoCodec),
            Err(ProviderBindBatchWireError::MissingProviderBindBatch)
        );

        data.providerBatchPresenceVersion = PROVIDER_BIND_BATCH_PRESENT_V1;
        assert_eq!(
            provider_bind_batch_from_aidl(&data, 41, &TestProviderInfoCodec),
            Err(ProviderBindBatchWireError::InvalidProcessGeneration(0))
        );

        attach_provider_bind_batch_to_aidl(&mut data, 41, &batch(&[]), &TestProviderInfoCodec)
            .unwrap();
        assert_eq!(
            data.providerBatchPresenceVersion,
            PROVIDER_BIND_BATCH_PRESENT_V1
        );
        assert!(data.providerBatch.providers.is_empty());
        assert!(
            provider_bind_batch_from_aidl(&data, 41, &TestProviderInfoCodec)
                .unwrap()
                .providers
                .is_empty()
        );
    }

    #[test]
    fn unknown_version_is_rejected_and_zero_always_means_missing() {
        let mut data = bind_data();
        data.providerBatchPresenceVersion = 9;
        assert_eq!(
            provider_bind_batch_from_aidl(&data, 41, &TestProviderInfoCodec),
            Err(ProviderBindBatchWireError::UnsupportedPresenceVersion(9))
        );

        data.providerBatchPresenceVersion = 0;
        data.providerBatch = NativeContentProviderBindBatch {
            processGeneration: 41,
            packageGeneration: 7,
            providers: Vec::new(),
        };
        assert_eq!(
            provider_bind_batch_from_aidl(&data, 41, &TestProviderInfoCodec),
            Err(ProviderBindBatchWireError::MissingProviderBindBatch)
        );
    }

    #[test]
    fn conversion_preserves_provider_order_and_is_all_or_nothing() {
        let mut data = bind_data();
        let ordered = batch(&["first", "second", "third"]);
        attach_provider_bind_batch_to_aidl(&mut data, 41, &ordered, &TestProviderInfoCodec)
            .unwrap();
        assert_eq!(
            data.providerBatch
                .providers
                .iter()
                .map(|provider| provider.className.as_str())
                .collect::<Vec<_>>(),
            vec!["first", "second", "third"]
        );
        assert_eq!(
            provider_bind_batch_from_aidl(&data, 41, &TestProviderInfoCodec).unwrap(),
            ordered
        );

        let original_process_generation = data.providerBatch.processGeneration;
        let original_package_generation = data.providerBatch.packageGeneration;
        let original_classes = data
            .providerBatch
            .providers
            .iter()
            .map(|provider| provider.className.clone())
            .collect::<Vec<_>>();
        let error = attach_provider_bind_batch_to_aidl(
            &mut data,
            41,
            &batch(&["new", "reject", "unreachable"]),
            &TestProviderInfoCodec,
        )
        .unwrap_err();
        assert_eq!(
            error,
            ProviderBindBatchWireError::ProviderInfo {
                index: 1,
                message: "codec rejected provider".to_owned(),
            }
        );
        let retained = &data.providerBatch;
        assert_eq!(retained.processGeneration, original_process_generation);
        assert_eq!(retained.packageGeneration, original_package_generation);
        assert_eq!(
            retained
                .providers
                .iter()
                .map(|provider| provider.className.clone())
                .collect::<Vec<_>>(),
            original_classes
        );
    }

    #[test]
    fn process_and_package_generations_must_match_bind_facts() {
        let mut data = bind_data();
        let mut stale = batch(&[]);
        stale.process_generation = 40;
        assert_eq!(
            attach_provider_bind_batch_to_aidl(&mut data, 41, &stale, &TestProviderInfoCodec,),
            Err(ProviderBindBatchWireError::ProcessGenerationMismatch {
                expected: 41,
                actual: 40,
            })
        );

        stale.process_generation = 41;
        stale.package_generation = 8;
        assert_eq!(
            attach_provider_bind_batch_to_aidl(&mut data, 41, &stale, &TestProviderInfoCodec,),
            Err(ProviderBindBatchWireError::PackageGenerationMismatch {
                expected: 7,
                actual: 8,
            })
        );

        data.providerBatchPresenceVersion = PROVIDER_BIND_BATCH_PRESENT_V1;
        data.providerBatch = NativeContentProviderBindBatch {
            processGeneration: 42,
            packageGeneration: 7,
            providers: Vec::new(),
        };
        assert_eq!(
            provider_bind_batch_from_aidl(&data, 41, &TestProviderInfoCodec),
            Err(ProviderBindBatchWireError::ProcessGenerationMismatch {
                expected: 41,
                actual: 42,
            })
        );
    }
}

/// Original Package-owned native-library path projection and existing-wire conversion.
#[path="client/native_library_paths.rs"]
pub mod native_library_paths;
