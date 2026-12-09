// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityInfo's original launch Parcel projection on the stateless ApplicationThread client.
//! The Package Computer remains the field producer. No lookup, validation, resource opening or
//! Native image selection occurs in this codec; a Parcel read creates one WindowLayout object.
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
    NativeLaunchActivityInfo::NativeLaunchActivityInfo as WireActivityInfo,
    NativeActivityWindowLayout::NativeActivityWindowLayout as WireWindowLayout,
};

/// Same Framework ApplicationInfo Parcelable creator; supplied by the actual Frame receiver.
pub type ApplicationInfoReader=fn(&WireActivityInfo)->Arc<dyn std::any::Any+Send+Sync>;
/// Same Framework class reader; no state or owner implementation resides in this codec.
pub type ApplicationInfoWriter=fn(&Arc<dyn std::any::Any+Send+Sync>,&mut WireActivityInfo)
    ->Result<(),native_handler_runtime::CallbackFailure>;

use crate::native_package_manager_internal_client::{ResolvedActivity, ActivityWindowLayout,
    ActivityWindowLayoutReference};
use binder::{SpIBinder, StatusCode};
use crate::native_configuration::ConfigurationReference;
use crate::native_bundle_object::BundleReference;
#[cfg(native_framework_libcore)]
use crate::native_persistable_bundle::PersistableBundle;
#[cfg(not(native_framework_libcore))]
use native_persistable_bundle_client::PersistableBundle;
use crate::native_intent::ParcelledIntent;
use std::sync::{Arc, Mutex};
use super::{configuration_transport, launch_bundle_transport as bodies};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
    NativeLaunchActivityItem::NativeLaunchActivityItem as WireLaunch,
    NativeLaunchIntent::NativeLaunchIntent as WireIntent,
    NativeLaunchBundle::NativeLaunchBundle as WireBundle,
    NativeResultInfo::NativeResultInfo as WireResult,
    NativeReferrerIntent::NativeReferrerIntent as WireReferrer,
    NativeLaunchProfilerInfo::NativeLaunchProfilerInfo as WireProfiler,
    NativeActivityRelaunchItem::NativeActivityRelaunchItem as WireRelaunch,
};
// The original ProfilerInfo value belongs to Framework. Server state and the H
// both retain this same received value; the wire owns any descriptor it contains.
pub use native_application_thread_aidl::aidl::android::app::nativeactivitythread::
    NativeProfilerInfo::NativeProfilerInfo;

/// Original ResultInfo; the optional Intent retains its complete original Parcel body.
#[derive(Clone)]
pub struct ActivityResultInfo {
    /// Nullable original result target string, including empty and isolated UTF16 units.
    pub result_who: Option<Vec<u16>>,
    /// Original request code.
    pub request_code: i32,
    /// Original result code.
    pub result_code: i32,
    /// Nullable result data; not a matching-only Intent projection.
    pub data: Option<Arc<Mutex<ParcelledIntent>>>,
}
/// Original ReferrerIntent value at the launch callback boundary.
#[derive(Clone)]
pub struct ReferrerIntent {
    /// Same original Intent value after its Parcel creation.
    pub intent: Arc<Mutex<ParcelledIntent>>,
    /// Nullable original referrer string.
    pub referrer: Option<Vec<u16>>,
}

/// ResultInfo list retained by the original launch or relaunch item.
pub type PendingResults = Vec<Option<Arc<ActivityResultInfo>>>;
/// ReferrerIntent list retained by the original launch or relaunch item.
pub type PendingNewIntents = Vec<Option<Arc<ReferrerIntent>>>;

/// ActivityRelaunchItem values, which stay attached to the same Activity token.
#[derive(Clone)]
pub struct ActivityRelaunchData {
    /// Nullable original pending results passed when the Activity will resume.
    pub pending_results: Option<PendingResults>,
    /// Nullable original new intents passed when the Activity will resume.
    pub pending_new_intents: Option<PendingNewIntents>,
    /// Changes attributed to this Activity instance.
    pub config_changes: i32,
    /// Original process-global configuration selected by ActivityRecord.
    pub global_configuration: ConfigurationReference,
    /// Original Activity override configuration.
    pub override_configuration: ConfigurationReference,
    /// Whether to keep the existing decor through local recreation.
    pub preserve_window: bool,
}
/// Actual LaunchActivityItem values retained until the original H executes this same item.
#[derive(Clone)]
pub struct LaunchActivityData {
    /// Original Intent, including recursive selectors, content user hint and lazy extras.
    pub intent: Arc<Mutex<ParcelledIntent>>,
    /// Original ActivityRecord identity projection supplied by the server.
    pub ident: i32,
    /// Same selected ActivityInfo, including nullable WindowLayout and ApplicationInfo fields.
    pub info: Arc<ResolvedActivity>,
    /// Original current Configuration object, mutated by preExecute before pending publication.
    pub current_configuration: ConfigurationReference,
    /// Original override object; the created client record retains this same object.
    pub override_configuration: ConfigurationReference,
    /// Actual device ID selected for this Activity display.
    pub device_id: i32,
    /// Nullable filtered original launch referrer.
    pub referrer: Option<Vec<u16>>,
    /// Nullable original voice interactor endpoint.
    pub voice_interactor: Option<SpIBinder>,
    /// Actual process state used by preExecute, not a default foreground assumption.
    pub process_state: i32,
    /// Nullable original saved Bundle, independent from an empty Bundle.
    pub state: Option<BundleReference>,
    /// Nullable original persistent saved state.
    pub persistent_state: Option<PersistableBundle>,
    /// Original list nullability and nullable typed-list elements are both retained.
    pub pending_results: Option<Vec<Option<Arc<ActivityResultInfo>>>>,
    /// Original pending ReferrerIntents, not fabricated empty callback queues.
    pub pending_new_intents: Option<Vec<Option<Arc<ReferrerIntent>>>>,
    /// Same original options object, constructed from the actual received Bundle.
    pub activity_options: Option<crate::native_activity_options::ActivityOptionsReference>,
    /// Actual transition direction.
    pub is_forward: bool,
    /// The creator's owned descriptor remains in this same Arc; H does not duplicate its FD.
    pub profiler_info: Option<Arc<NativeProfilerInfo>>,
    /// Nullable original assist token.
    pub assist_token: Option<SpIBinder>,
    /// Original first-launch controller cache hint, independent of all other tokens.
    pub activity_client_controller: Option<SpIBinder>,
    /// Nullable original shareable Activity token.
    pub shareable_activity_token: Option<SpIBinder>,
    /// Actual launched-from-bubble field.
    pub launched_from_bubble: bool,
    /// Nullable actual TaskFragment token.
    pub task_fragment_token: Option<SpIBinder>,
}

/// Full owned writer failure or a native transport/configuration diagnostic, not a new class.
#[derive(Debug)]
pub enum LaunchTransportError {
    /// Original Bundle/Parcelable writer failure retains the same Throwable and readout.
    Body(bodies::BundleTransportError),
    /// Existing Configuration locale-tag projection diagnostic.
    Configuration(String),
}
impl From<bodies::BundleTransportError> for LaunchTransportError {
    fn from(error: bodies::BundleTransportError) -> Self { Self::Body(error) }
}
impl LaunchTransportError {
    /// Preserve original writer failures before the IPC; diagnostics remain unclassified.
    pub fn into_status(self) -> binder::Status {
        match self {
            Self::Body(bodies::BundleTransportError::Original(failure)) =>
                native_binder_death::failure::callback_failure_to_status(failure),
            Self::Body(bodies::BundleTransportError::Parcel(error)) => error.into(),
            Self::Configuration(detail) => native_binder_death::failure::callback_failure_to_status(
                native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, detail))),
        }
    }
}

fn units_to_wire(value: Option<&[u16]>) -> Option<Vec<i32>> {
    value.map(|value| value.iter().map(|unit| i32::from(*unit)).collect())
}
fn units_from_wire(value: Option<&[i32]>) -> Result<Option<Vec<u16>>, StatusCode> {
    value.map(|value| value.iter().map(|unit|
        u16::try_from(*unit).map_err(|_| StatusCode::BAD_VALUE)).collect()).transpose()
}
fn intent_to_wire(value: &Arc<Mutex<ParcelledIntent>>)
    -> Result<WireIntent, bodies::BundleTransportError> {
    // Capture the original value, then release its field guard before the Parcel writer.
    let value = value.lock().unwrap_or_else(|error| error.into_inner()).clone();
    Ok(WireIntent { payload: bodies::intent_to_holder(&value)? })
}
fn intent_from_wire(value: &WireIntent) -> Result<Arc<Mutex<ParcelledIntent>>, StatusCode> {
    Ok(Arc::new(Mutex::new(bodies::intent_from_holder(&value.payload)?)))
}

fn write_results(values: Option<&PendingResults>)
    -> Result<Option<Vec<Option<WireResult>>>, bodies::BundleTransportError> {
    values.map(|values| values.iter().map(|value| value.as_ref().map(|value| Ok(WireResult {
        resultWho: units_to_wire(value.result_who.as_deref()),
        requestCode: value.request_code, resultCode: value.result_code,
        data: value.data.as_ref().map(intent_to_wire).transpose()?,
    })).transpose()).collect()).transpose()
}

pub(in crate::native_application_thread_client) fn write_new_intents(values: Option<&PendingNewIntents>)
    -> Result<Option<Vec<Option<WireReferrer>>>, bodies::BundleTransportError> {
    values.map(|values| values.iter().map(|value| value.as_ref().map(|value| Ok(WireReferrer {
        intent: intent_to_wire(&value.intent)?,
        referrer: units_to_wire(value.referrer.as_deref()),
    })).transpose()).collect()).transpose()
}

fn read_results(values: Option<&[Option<WireResult>]>) -> Result<Option<PendingResults>, StatusCode> {
    values.map(|values| values.iter().map(|value| value.as_ref().map(|value| Ok(Arc::new(ActivityResultInfo {
        result_who: units_from_wire(value.resultWho.as_deref())?,
        request_code: value.requestCode, result_code: value.resultCode,
        data: value.data.as_ref().map(intent_from_wire).transpose()?,
    }))).transpose()).collect()).transpose()
}

/// Reads the same ReferrerIntent list used by LaunchActivityItem and NewIntentItem.
pub fn read_new_intents(values: Option<&[Option<WireReferrer>]>) -> Result<Option<PendingNewIntents>, StatusCode> {
    values.map(|values| values.iter().map(|value| value.as_ref().map(|value| Ok(Arc::new(ReferrerIntent {
        intent: intent_from_wire(&value.intent)?,
        referrer: units_from_wire(value.referrer.as_deref())?,
    }))).transpose()).collect()).transpose()
}

/// Writes the existing configuration and optional ResultInfo/ReferrerIntent lists for relaunch.
pub fn relaunch_to_aidl(value: &ActivityRelaunchData) -> Result<WireRelaunch, LaunchTransportError> {
    Ok(WireRelaunch {
        pendingResults: write_results(value.pending_results.as_ref())?,
        pendingNewIntents: write_new_intents(value.pending_new_intents.as_ref())?,
        configChanges: value.config_changes,
        globalConfiguration: configuration_transport::configuration_to_aidl(
            &value.global_configuration.snapshot()).map_err(LaunchTransportError::Configuration)?,
        overrideConfiguration: configuration_transport::configuration_to_aidl(
            &value.override_configuration.snapshot()).map_err(LaunchTransportError::Configuration)?,
        preserveWindow: value.preserve_window,
    })
}

/// Decodes the server's original ActivityRelaunchItem before preExecute publishes it.
pub fn relaunch_from_aidl(value: &WireRelaunch) -> binder::Result<ActivityRelaunchData> {
    Ok(ActivityRelaunchData {
        pending_results: read_results(value.pendingResults.as_deref())?,
        pending_new_intents: read_new_intents(value.pendingNewIntents.as_deref())?,
        config_changes: value.configChanges,
        global_configuration: ConfigurationReference::from_value(configuration_transport::configuration_from_aidl(
            &value.globalConfiguration).map_err(native_binder_failure_sdk::callback_failure_to_status)?),
        override_configuration: ConfigurationReference::from_value(configuration_transport::configuration_from_aidl(
            &value.overrideConfiguration).map_err(native_binder_failure_sdk::callback_failure_to_status)?),
        preserve_window: value.preserveWindow,
    })
}

pub(super) fn write_options(value: &crate::native_activity_options::ActivityOptionsReference)
    -> Result<WireBundle, bodies::BundleTransportError> {
    let bundle = crate::native_activity_options::to_launch_bundle(value)
        .map_err(bodies::BundleTransportError::Original)?;
    bodies::core_bundle_to_holder(&bundle).map(|payload| WireBundle { payload })
}

/// Decodes the nullable ActivityOptions body shared by LaunchActivityItem and StartActivityItem.
pub fn read_options(value: &WireBundle) -> binder::Result<crate::native_activity_options::ActivityOptionsReference> {
    let bundle = bodies::core_bundle_from_holder(&value.payload)?;
    crate::native_activity_options::from_launch_bundle(&bundle)
        .map_err(native_binder_death::failure::callback_failure_to_status)
}

/// Serialize in LaunchActivityItem.writeToParcel's field evaluation order. Bundle failures
/// are returned owned before sending; their class/cause is not squeezed into StatusCode.
pub fn launch_to_aidl(value: &LaunchActivityData, write_application: ApplicationInfoWriter) -> Result<WireLaunch, LaunchTransportError> {
    Ok(WireLaunch {
        intent: intent_to_wire(&value.intent)?,
        ident: value.ident,
        info: activity_info_to_aidl(&value.info,write_application)?,
        currentConfiguration: configuration_transport::configuration_to_aidl(
            &value.current_configuration.snapshot()).map_err(LaunchTransportError::Configuration)?,
        overrideConfiguration: configuration_transport::configuration_to_aidl(
            &value.override_configuration.snapshot()).map_err(LaunchTransportError::Configuration)?,
        deviceId: value.device_id,
        referrer: units_to_wire(value.referrer.as_deref()),
        voiceInteractor: value.voice_interactor.clone(),
        processState: value.process_state,
        state: value.state.as_ref().map(|value| bodies::resident_bundle_to_holder(value)
            .map(|payload| WireBundle { payload })).transpose()?,
        persistentState: value.persistent_state.as_ref().map(|value|
            bodies::persistable_to_holder(Some(value)).map(|payload| WireBundle { payload }))
            .transpose()?,
        pendingResults: write_results(value.pending_results.as_ref())?,
        pendingNewIntents: write_new_intents(value.pending_new_intents.as_ref())?,
        activityOptions: value.activity_options.as_ref().map(write_options).transpose()?,
        isForward: value.is_forward,
        profilerInfo: value.profiler_info.as_ref().map(|value|
            bodies::profiler_to_holder(value).map(|payload| WireProfiler { payload })).transpose()?,
        assistToken: value.assist_token.clone(),
        activityClientController: value.activity_client_controller.clone(),
        shareableActivityToken: value.shareable_activity_token.clone(),
        launchedFromBubble: value.launched_from_bubble,
        taskFragmentToken: value.task_fragment_token.clone(),
    })
}

/// Read the same actual item values on the Binder caller, before original preExecute/H.
/// Holders are consumed here; no non-Send Parcel is placed into the H request.
pub fn launch_from_aidl(value: &WireLaunch, read_application: ApplicationInfoReader) -> binder::Result<LaunchActivityData> {
    Ok(LaunchActivityData {
        intent: intent_from_wire(&value.intent)?,
        ident: value.ident,
        info: Arc::new(activity_info_from_aidl(&value.info,read_application)),
        current_configuration: ConfigurationReference::from_value(
            configuration_transport::configuration_from_aidl(&value.currentConfiguration)
                .map_err(native_binder_failure_sdk::callback_failure_to_status)?),
        override_configuration: ConfigurationReference::from_value(
            configuration_transport::configuration_from_aidl(&value.overrideConfiguration)
                .map_err(native_binder_failure_sdk::callback_failure_to_status)?),
        device_id: value.deviceId,
        referrer: units_from_wire(value.referrer.as_deref())?,
        voice_interactor: value.voiceInteractor.clone(),
        process_state: value.processState,
        state: value.state.as_ref().map(|value|
            bodies::bundle_from_holder(&value.payload)?.ok_or(StatusCode::BAD_VALUE)).transpose()?,
        persistent_state: value.persistentState.as_ref().map(|value|
            bodies::persistable_from_holder(&value.payload)?.ok_or(StatusCode::BAD_VALUE)).transpose()?,
        pending_results: read_results(value.pendingResults.as_deref())?,
        pending_new_intents: read_new_intents(value.pendingNewIntents.as_deref())?,
        activity_options: value.activityOptions.as_ref().map(read_options).transpose()?,
        is_forward: value.isForward,
        profiler_info: value.profilerInfo.as_ref().map(|value|
            bodies::profiler_from_holder(&value.payload)).transpose()?,
        assist_token: value.assistToken.clone(),
        activity_client_controller: value.activityClientController.clone(),
        shareable_activity_token: value.shareableActivityToken.clone(),
        launched_from_bubble: value.launchedFromBubble,
        task_fragment_token: value.taskFragmentToken.clone(),
    })
}

/// Copy the exact already-selected fields at the original launch serialization point.
pub fn activity_info_to_aidl(value: &ResolvedActivity, write_application: ApplicationInfoWriter) -> Result<WireActivityInfo, bodies::BundleTransportError> {
    let mut application=WireActivityInfo::default();
    write_application(&value.application_info,&mut application).map_err(bodies::BundleTransportError::Original)?;
    Ok(WireActivityInfo {
        packageName: value.package_name.clone(),
        className: value.class_name.clone(),
        activitySplitName: value.activity_split_name.clone(),
        activityAttributionTags: value.activity_attribution_tags.clone(),
        processName: value.process_name.clone(),
        uid: application.uid,
        flags: value.flags as i32,
        applicationInfoCreateTimestamp: application.applicationInfoCreateTimestamp,
        applicationPackageName: application.applicationPackageName,
        applicationName: application.applicationName,
        applicationEnabled: application.applicationEnabled,
        applicationFlags: application.applicationFlags,
        applicationPrivateFlags: application.applicationPrivateFlags,
        applicationLongVersionCode: value.application_long_version_code,
        applicationCompileSdkVersion: value.application_compile_sdk_version,
        applicationCompileSdkCodename: value.application_compile_sdk_codename.clone(),
        applicationRequiresSmallestWidthDp: value.application_requires_smallest_width_dp,
        applicationPrimaryCpuAbi: value.application_primary_cpu_abi.clone(),
        applicationSecondaryCpuAbi: value.application_secondary_cpu_abi.clone(),
        applicationCpuAbiOverride: value.application_cpu_abi_override,
        applicationCodePath: value.application_code_path.clone(),
        activityLaunchToken: value.activity_launch_token.clone(),
        activityLabelResourceId: value.activity_label_resource_id as i32,
        activityNonLocalizedLabel: value.activity_non_localized_label.clone(),
        applicationLabelResourceId: application.applicationLabelResourceId,
        applicationNonLocalizedLabel: value.application_non_localized_label.clone(),
        applicationIconResourceId: application.applicationIconResourceId,
        activityThemeResourceId: value.activity_theme_resource_id as i32,
        applicationThemeResourceId: value.application_theme_resource_id as i32,
        targetSdkVersion: application.targetSdkVersion,
        activityLaunchMode: value.activity_launch_mode,
        activitySoftInputMode: value.activity_soft_input_mode,
        activityConfigChanges: value.activity_config_changes,
        activityColorMode: value.activity_color_mode,
        activityUiOptions: value.activity_ui_options,
        activityRequiredDisplayCategory: value.activity_required_display_category.clone(),
        activityDocumentLaunchMode: value.activity_document_launch_mode,
        activityMaxRecents: value.activity_max_recents,
        activityPersistableMode: value.activity_persistable_mode,
        activityScreenOrientation: value.activity_screen_orientation,
        activityResizeMode: value.activity_resize_mode,
        activityLockTaskLaunchMode: value.activity_lock_task_launch_mode,
        activityRequestedVrComponent: value.activity_requested_vr_component.clone(),
        activityTaskAffinity: value.activity_task_affinity.clone(),
        activityTargetActivity: value.activity_target_activity.clone(),
        activityRotationAnimation: value.activity_rotation_animation,
        activityPrivateFlags: value.activity_private_flags as i32,
        activityIconResourceId: value.activity_icon_resource_id as i32,
        activityWindowLayout: value.activity_window_layout.as_ref().map(|layout| {
            let value = layout.snapshot();
            WireWindowLayout {
                width: value.width,
                widthFraction: value.width_fraction,
                height: value.height,
                heightFraction: value.height_fraction,
                gravity: value.gravity,
                minWidth: value.min_width,
                minHeight: value.min_height,
                windowLayoutAffinity: value.window_layout_affinity,
            }
        }),
        activityMaxAspectRatio: value.activity_max_aspect_ratio,
        activityMinAspectRatio: value.activity_min_aspect_ratio,
        activitySupportsSizeChanges: value.activity_supports_size_changes,
        activityParentActivityName: value.activity_parent_activity_name.clone(),
        permission: value.permission.clone(),
        exported: value.exported,
        directBootAware: value.direct_boot_aware,
        packageGeneration: value.package_generation as i64,
        applicationResources: application.applicationResources,
    })
}

/// Read the same values after Binder; do not query Package again or infer any defaults.
pub fn activity_info_from_aidl(value: &WireActivityInfo, read_application: ApplicationInfoReader) -> ResolvedActivity {
    let application_info=read_application(value);
    ResolvedActivity {
        application_info,
        package_name: value.packageName.clone(),
        class_name: value.className.clone(),
        activity_split_name: value.activitySplitName.clone(),
        activity_attribution_tags: value.activityAttributionTags.clone(),
        process_name: value.processName.clone(),
        uid: value.uid,
        flags: value.flags as u32,
        application_flags: value.applicationFlags as u32,
        application_private_flags: value.applicationPrivateFlags as u32,
        application_long_version_code: value.applicationLongVersionCode,
        application_compile_sdk_version: value.applicationCompileSdkVersion,
        application_compile_sdk_codename: value.applicationCompileSdkCodename.clone(),
        application_requires_smallest_width_dp: value.applicationRequiresSmallestWidthDp,
        application_primary_cpu_abi: value.applicationPrimaryCpuAbi.clone(),
        application_secondary_cpu_abi: value.applicationSecondaryCpuAbi.clone(),
        application_cpu_abi_override: value.applicationCpuAbiOverride,
        application_code_path: value.applicationCodePath.clone(),
        activity_launch_token: value.activityLaunchToken.clone(),
        activity_label_resource_id: value.activityLabelResourceId as u32,
        activity_non_localized_label: value.activityNonLocalizedLabel.clone(),
        application_label_resource_id: value.applicationLabelResourceId as u32,
        application_non_localized_label: value.applicationNonLocalizedLabel.clone(),
        application_icon_resource_id: value.applicationIconResourceId as u32,
        activity_theme_resource_id: value.activityThemeResourceId as u32,
        application_theme_resource_id: value.applicationThemeResourceId as u32,
        target_sdk_version: value.targetSdkVersion,
        activity_launch_mode: value.activityLaunchMode,
        activity_soft_input_mode: value.activitySoftInputMode,
        activity_config_changes: value.activityConfigChanges,
        activity_color_mode: value.activityColorMode,
        activity_ui_options: value.activityUiOptions,
        activity_required_display_category: value.activityRequiredDisplayCategory.clone(),
        activity_document_launch_mode: value.activityDocumentLaunchMode,
        activity_max_recents: value.activityMaxRecents,
        activity_persistable_mode: value.activityPersistableMode,
        activity_screen_orientation: value.activityScreenOrientation,
        activity_resize_mode: value.activityResizeMode,
        activity_lock_task_launch_mode: value.activityLockTaskLaunchMode,
        activity_requested_vr_component: value.activityRequestedVrComponent.clone(),
        activity_task_affinity: value.activityTaskAffinity.clone(),
        activity_target_activity: value.activityTargetActivity.clone(),
        activity_rotation_animation: value.activityRotationAnimation,
        activity_private_flags: value.activityPrivateFlags as u32,
        activity_icon_resource_id: value.activityIconResourceId as u32,
        activity_window_layout: value.activityWindowLayout.as_ref().map(|layout| {
            ActivityWindowLayoutReference::new(ActivityWindowLayout {
                width: layout.width,
                width_fraction: layout.widthFraction,
                height: layout.height,
                height_fraction: layout.heightFraction,
                gravity: layout.gravity,
                min_width: layout.minWidth,
                min_height: layout.minHeight,
                window_layout_affinity: layout.windowLayoutAffinity.clone(),
            })
        }),
        activity_max_aspect_ratio: value.activityMaxAspectRatio,
        activity_min_aspect_ratio: value.activityMinAspectRatio,
        activity_supports_size_changes: value.activitySupportsSizeChanges,
        activity_parent_activity_name: value.activityParentActivityName.clone(),
        permission: value.permission.clone(),
        exported: value.exported,
        direct_boot_aware: value.directBootAware,
        package_generation: value.packageGeneration as u64,
        application_resources: value.applicationResources.clone(),
    }
}
