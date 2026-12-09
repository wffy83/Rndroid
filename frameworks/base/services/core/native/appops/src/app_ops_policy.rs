// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/policy/AppOpsPolicy.java
// Copyright (C) 2021 The Android Open Source Project

//! API-34 `AppOpsPolicy` behavior, with every non-AppOps fact left at its source owner.
//!
//! `AppOpsPolicy` is installed after ActivityManager's `systemReady` callback, not while
//! AppOps itself is constructed. Location and activity-recognizer tags are the original
//! listener-maintained AppOpsPolicy state; Package, Role and Location remain the authorities
//! that produce each update. AppOps dispatch reads one previously published tag value, not a
//! new cross-owner query.

use super::{
    AidlResult, AppOpsCheckOpsDelegate, AppOpsCheckOpsDelegateNext,
    AppOpsDelegateAudioCheckRequest, AppOpsDelegateCheckRequest, AppOpsDelegateFinishRequest,
    AppOpsDelegateNoteRequest, AppOpsDelegateProxyFinishRequest, AppOpsDelegateProxyNoteRequest,
    AppOpsDelegateProxyStartRequest, AppOpsDelegateStartRequest,
};
use binder::binder_impl::Binder as RawBinder;
use binder::{ExceptionCode, Interface, SpIBinder, Status};
use once_cell::sync::OnceCell;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

const OP_COARSE_LOCATION: i32 = 0;
const OP_FINE_LOCATION: i32 = 1;
const OP_CAMERA: i32 = 26;
const OP_RECORD_AUDIO: i32 = 27;
const OP_ACTIVITY_RECOGNITION: i32 = 79;
const OP_PHONE_CALL_MICROPHONE: u32 = 100;
const OP_PHONE_CALL_CAMERA: u32 = 101;
const OP_RECORD_AUDIO_HOTWORD: i32 = 102;
const OP_FINE_LOCATION_SOURCE: i32 = 108;
const OP_COARSE_LOCATION_SOURCE: i32 = 109;
const OP_ACTIVITY_RECOGNITION_SOURCE: i32 = 113;
const OP_CAMERA_SANDBOXED: i32 = 134;
const OP_RECORD_AUDIO_SANDBOXED: i32 = 135;

const PER_USER_RANGE: i32 = 100_000;
const FIRST_ISOLATED_APP_ID: i32 = 90_000;
const LAST_ISOLATED_APP_ID: i32 = 99_999;
const ROLE_SYSTEM_ACTIVITY_RECOGNIZER: &str = "android.app.role.SYSTEM_ACTIVITY_RECOGNIZER";

// Java initializes this static field when AppOpsPolicy is first initialized, before any
// instance fields or constructor queries. It is not reread for a second construction attempt.
static HOTWORD_DETECTION_SERVICE_REQUIRED: OnceCell<Result<bool, String>> = OnceCell::new();

fn hotword_detection_service_required() -> Result<bool, AppOpsPolicyConstructionError> {
    HOTWORD_DETECTION_SERVICE_REQUIRED.get_or_init(||
        native_framework::native_system_properties::get_boolean("ro.hotword.detection_service_required", false)
            .map_err(|error| error.to_string())
    ).clone().map_err(|error| format!(
        "AppOpsPolicy read of ro.hotword.detection_service_required failed: {error}"
    ).into())
}

/// Preserves the constructor's missing-LocalService null dereference separately from
/// failures returned by real Package, Role, Location, Context, or AppOps owners.
#[derive(Debug)]
pub enum AppOpsPolicyConstructionError {
    /// `LocationManagerInternal` was null at its first method invocation.
    NullLocationManager,
    /// A real owner operation failed while constructing or registering the policy.
    Owner(String),
}

impl From<String> for AppOpsPolicyConstructionError {
    fn from(error: String) -> Self { Self::Owner(error) }
}

impl fmt::Display for AppOpsPolicyConstructionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NullLocationManager =>
                f.write_str("NullPointerException: LocationManagerInternal is null"),
            Self::Owner(error) => f.write_str(error),
        }
    }
}

impl std::error::Error for AppOpsPolicyConstructionError {}

/// Immutable platform feature queried by the API-34 `AppOpsPolicy` constructor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppOpsPolicySystemFeature {
    /// `PackageManager.FEATURE_AUTOMOTIVE`.
    Automotive,
    /// `PackageManager.FEATURE_LEANBACK`.
    Leanback,
    /// `PackageManager.FEATURE_TELEPHONY`.
    Telephony,
    /// `PackageManager.FEATURE_MICROPHONE`.
    Microphone,
    /// `PackageManager.FEATURE_TELECOM`.
    Telecom,
}

/// Immutable product configuration used while creating the API-34 policy.
///
/// This source is consulted once during late attachment, matching `AppOpsPolicy` construction.
/// It must read the actual PackageManager/SystemProperties configuration; these values are not
/// mutable AppOps policy state.
pub trait AppOpsPolicyProductConfigurationSource: Send + Sync {
    /// Whether the current product exposes one framework feature.
    fn has_system_feature(&self, feature: AppOpsPolicySystemFeature) -> Result<bool, String>;
}

/// Current VoiceInteraction hotword service identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsHotwordDetectionServiceIdentity {
    /// The isolated UID used by the active hotword detection service.
    pub isolated_uid: i32,
    /// The non-isolated owner UID reported by VoiceInteraction.
    pub owner_uid: i32,
}

/// Narrow live VoiceInteraction fact used by hotword and sandboxed audio/camera translations.
pub trait AppOpsPolicyVoiceSource: Send + Sync {
    /// Returns the active hotword detection service identity, if there is one now.
    fn hotword_detection_service_identity(
        &self,
    ) -> Result<Option<AppOpsHotwordDetectionServiceIdentity>, String>;
}

/// `PackageTagsList` values delivered by LocationManagerInternal's callback.
/// An empty tag vector denotes that package's wildcard set, as in AOSP.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppOpsPolicyPackageTags {
    packages: Vec<(String, Vec<String>)>,
}

impl AppOpsPolicyPackageTags {
    /// Retains the Location owner-supplied package/tag pairs, including wildcard empty sets.
    pub fn new(packages: Vec<(String, Vec<String>)>) -> Self {
        Self { packages }
    }

    /// Whether this callback removes the UID from AppOpsPolicy's location tag table.
    pub fn is_empty(&self) -> bool { self.packages.is_empty() }

    fn contains(&self, package_name: &str, tag: &str) -> bool {
        self.packages.iter().any(|(package, tags)| {
            package == package_name && (tags.is_empty() || tags.iter().any(|value| value == tag))
        })
    }

    fn add_all(&mut self, other: &Self) {
        for (package, new_tags) in &other.packages {
            match self.packages.iter_mut().find(|(name, _)| name == package) {
                Some((_, tags)) if new_tags.is_empty() => tags.clear(),
                Some((_, tags)) if tags.is_empty() => {},
                Some((_, tags)) => {
                    for tag in new_tags {
                        if !tags.contains(tag) { tags.push(tag.clone()); }
                    }
                }
                None => self.packages.push((package.clone(), new_tags.clone())),
            }
        }
    }
}

/// LocationManagerInternal's original listener registration, including its initial FgThread
/// deliveries. The callback owns the AppOpsPolicy update and remains registered for process life.
pub trait AppOpsPolicyLocationSource: Send + Sync {
    /// Registers the original LocationManagerInternal listener and queues its initial events.
    fn set_location_package_tags_listener(
        &self,
        listener: Arc<dyn Fn(i32, AppOpsPolicyPackageTags) -> Result<(), String> + Send + Sync>,
    ) -> Result<(), String>;
}

/// System-user RoleManager facts and its main-executor change registration.
pub trait AppOpsPolicyRoleSource: Send + Sync {
    /// Returns RoleManager's current system-user activity-recognizer holder list in owner order.
    fn system_activity_recognizer_holders(&self) -> Result<Vec<String>, String>;
    /// Registers the original system-user holder-change listener on Context's main executor.
    fn add_system_role_holders_changed_listener(
        &self,
        listener: Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>,
    ) -> Result<(), String>;
}

/// One PackageManager `resolveServiceAsUser` result, before AppOpsPolicy parses metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsPolicyActivityRecognizerService {
    /// AppId of the resolved service's ApplicationInfo UID.
    pub app_id: i32,
    /// Package name of the resolved ServiceInfo.
    pub package_name: String,
    /// String metadata value, or null/non-string as None, before Java split semantics.
    pub allow_listed_tags_metadata: Option<String>,
}

/// Context PackageManager's original system-user service resolution.
pub trait AppOpsPolicyPackageSource: Send + Sync {
    /// Resolves one ACTION_ACTIVITY_RECOGNIZER service for USER_SYSTEM with AOSP flags.
    fn resolve_activity_recognizer_service(
        &self,
        package_name: &str,
    ) -> Result<Option<AppOpsPolicyActivityRecognizerService>, String>;
}

/// The System Context's package-added/changed registered receiver, USER_SYSTEM and package
/// scheme, retaining the original Context/ReceiverDispatcher rather than Package-local hooks.
pub trait AppOpsPolicyBroadcastSource: Send + Sync {
    /// Registers ACTION_PACKAGE_ADDED/CHANGED with package scheme on USER_SYSTEM.
    fn register_package_change_receiver(
        &self,
        receiver: Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>,
    ) -> Result<(), String>;
}

/// Exact external facts required to create the production `AppOpsPolicy`.
///
/// Each endpoint is a real owner authority. AppOps registers the three source callbacks during
/// construction, in source order; only Voice is queried synchronously on an AppOps call.
pub struct NativeAppOpsPolicyDependencies {
    /// Actual immutable PackageManager/SystemProperties product configuration.
    pub product_configuration: Arc<dyn AppOpsPolicyProductConfigurationSource>,
    /// Current VoiceInteraction hotword service identity.
    pub voice: Option<Arc<dyn AppOpsPolicyVoiceSource>>,
    /// LocationManagerInternal's tag-change listener registration.
    pub location: Option<Arc<dyn AppOpsPolicyLocationSource>>,
    /// System-user RoleManager holder query and change registration.
    pub role: Arc<dyn AppOpsPolicyRoleSource>,
    /// System Context's PackageManager resolution at the original callback boundaries.
    pub package: Arc<dyn AppOpsPolicyPackageSource>,
    /// System Context's package-added/changed receiver registration.
    pub broadcasts: Arc<dyn AppOpsPolicyBroadcastSource>,
}

#[derive(Default)]
struct PolicyTags {
    // SparseArray iteration in API 34 is ascending by full UID, not callback insertion order.
    per_uid_location: BTreeMap<i32, AppOpsPolicyPackageTags>,
    location_by_app_id: BTreeMap<i32, AppOpsPolicyPackageTags>,
    activity_recognition_by_app_id: BTreeMap<i32, AppOpsPolicyPackageTags>,
}

/// Concrete API-34 policy installed in the AppOps delegate chain after `systemReady`.
pub struct NativeAppOpsPolicy {
    restriction_token: SpIBinder,
    voice: Option<Arc<dyn AppOpsPolicyVoiceSource>>,
    role: Arc<dyn AppOpsPolicyRoleSource>,
    package: Arc<dyn AppOpsPolicyPackageSource>,
    tags: Mutex<PolicyTags>,
    hotword_detection_service_required: bool,
    restrict_phone_call_sensors: Mutex<Option<bool>>,
}

impl NativeAppOpsPolicy {
    pub(crate) fn initialize_class() -> Result<(), AppOpsPolicyConstructionError> {
        hotword_detection_service_required().map(|_| ())
    }

    pub(crate) fn new_production(
        dependencies: NativeAppOpsPolicyDependencies,
    ) -> Result<Arc<Self>, AppOpsPolicyConstructionError> {
        let hotword_property = hotword_detection_service_required()?;
        let restriction_token = RawBinder::new(()).as_binder();
        let automotive = product_feature(
            dependencies.product_configuration.as_ref(),
            AppOpsPolicySystemFeature::Automotive,
        )?;
        let hotword_detection_service_required = if automotive || product_feature(
            dependencies.product_configuration.as_ref(),
            AppOpsPolicySystemFeature::Leanback,
        )? {
            false
        } else {
            hotword_property
        };
        let policy = Arc::new(Self {
            restriction_token,
            voice: dependencies.voice,
            role: dependencies.role,
            package: dependencies.package,
            tags: Mutex::new(PolicyTags::default()),
            hotword_detection_service_required,
            restrict_phone_call_sensors: Mutex::new(None),
        });

        // API 34 registers Location first, then the Context package receiver, then Role's
        // system-user listener. Location's initial FgThread deliveries can interleave with the
        // remaining constructor calls; all three callbacks retain this same policy object.
        let location_policy = Arc::clone(&policy);
        // LocalServices.getService(LocationManagerInternal.class) is nullable. The Java
        // constructor dereferences it here, after the feature/Voice lookups; absence is a
        // construction failure, not an empty location-tag source or a published policy.
        let location = dependencies.location.as_ref()
            .ok_or(AppOpsPolicyConstructionError::NullLocationManager)?;
        location.set_location_package_tags_listener(Arc::new(
            move |uid, tags| {
                location_policy.on_location_tags_changed(uid, tags);
                Ok(())
            },
        ))?;
        let broadcast_policy = Arc::clone(&policy);
        dependencies.broadcasts.register_package_change_receiver(Arc::new(
            move |package_name| broadcast_policy.on_package_changed(package_name),
        ))?;
        let role_policy = Arc::clone(&policy);
        policy.role.add_system_role_holders_changed_listener(Arc::new(
            move |role_name| role_policy.on_role_holders_changed(role_name),
        ))?;
        policy.initialize_activity_recognizer_tags()?;

        // Java's `!TELEPHONY && !MICROPHONE && !TELECOM` short-circuits in this order.
        let restrict = !product_feature(
            dependencies.product_configuration.as_ref(),
            AppOpsPolicySystemFeature::Telephony,
        )? && !product_feature(
            dependencies.product_configuration.as_ref(),
            AppOpsPolicySystemFeature::Microphone,
        )? && !product_feature(
            dependencies.product_configuration.as_ref(),
            AppOpsPolicySystemFeature::Telecom,
        )?;
        *policy.restrict_phone_call_sensors.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(restrict);
        Ok(policy)
    }

    pub(crate) fn restrict_phone_call_sensors(&self) -> bool {
        self.restrict_phone_call_sensors.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .expect("AppOpsPolicy constructor did not finish")
    }

    pub(crate) fn restriction_token(&self) -> &SpIBinder {
        &self.restriction_token
    }

    pub(crate) fn phone_call_microphone_op() -> u32 {
        OP_PHONE_CALL_MICROPHONE
    }

    pub(crate) fn phone_call_camera_op() -> u32 {
        OP_PHONE_CALL_CAMERA
    }

    fn on_location_tags_changed(&self, uid: i32, tags: AppOpsPolicyPackageTags) {
        let mut state = self.tags.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if tags.is_empty() { state.per_uid_location.remove(&uid); }
        else { state.per_uid_location.insert(uid, tags); }

        let app_id = uid % PER_USER_RANGE;
        let mut merged = AppOpsPolicyPackageTags::default();
        for (other_uid, other_tags) in &state.per_uid_location {
            if other_uid % PER_USER_RANGE == app_id { merged.add_all(other_tags); }
        }
        // API 34 calls updateAllowListedTagsForPackageLocked even when the merged builder is
        // empty. That method always puts the appId key; removing it changes dumpTags output and
        // the lifetime of this policy-owned callback snapshot.
        state.location_by_app_id.insert(app_id, merged);
    }

    fn on_package_changed(&self, package_name: &str) -> Result<(), String> {
        let holders = self.role.system_activity_recognizer_holders()?;
        if holders.iter().any(|holder| holder == package_name) {
            self.update_activity_recognizer_tags(package_name)?;
        }
        Ok(())
    }

    fn on_role_holders_changed(&self, role_name: &str) -> Result<(), String> {
        if role_name == ROLE_SYSTEM_ACTIVITY_RECOGNIZER {
            self.initialize_activity_recognizer_tags()?;
        }
        Ok(())
    }

    fn initialize_activity_recognizer_tags(&self) -> Result<(), String> {
        let holders = self.role.system_activity_recognizer_holders()?;
        if holders.is_empty() {
            self.tags.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
                .activity_recognition_by_app_id.clear();
        } else {
            // Deliberately do not clear stale entries when the new holder list is nonempty:
            // Java's initializeActivityRecognizersTags updates each holder in place.
            for holder in holders { self.update_activity_recognizer_tags(&holder)?; }
        }
        Ok(())
    }

    fn update_activity_recognizer_tags(&self, package_name: &str) -> Result<(), String> {
        let Some(service) = self.package.resolve_activity_recognizer_service(package_name)? else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "AppOpsPolicy",
                "Service recognizer doesn't handle android.intent.action.ACTIVITY_RECOGNIZER, ignoring!");
            return Ok(());
        };
        let Some(metadata) = service.allow_listed_tags_metadata.filter(|value| !value.is_empty())
        else { return Ok(()); };
        // Java String.split(";") drops every trailing empty value but retains leading and
        // intermediate empties. An all-separator string yields no Builder addition.
        let mut tags: Vec<String> = metadata.split(';').map(str::to_owned).collect();
        while tags.last().map_or(false, String::is_empty) { tags.pop(); }
        if tags.is_empty() { return Ok(()); }
        self.tags.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
            .activity_recognition_by_app_id.insert(
                service.app_id,
                AppOpsPolicyPackageTags::new(vec![(service.package_name, tags)]),
            );
        Ok(())
    }

    fn hotword_identity(&self) -> Result<Option<AppOpsHotwordDetectionServiceIdentity>, Status> {
        // LocalServices.getService may return null during AppOpsPolicy construction. Java
        // retains that null and only dereferences it on a hotword/sandboxed-service op.
        let voice = self.voice.as_ref().ok_or_else(|| Status::new_exception_str(
            ExceptionCode::NULL_POINTER,
            Some("VoiceInteractionManagerInternal is null"),
        ))?;
        fact(
            "VoiceInteraction hotword detection service identity query",
            voice.hotword_detection_service_identity(),
        )
    }

    fn resolve_uid(&self, original_code: i32, uid: i32) -> Result<i32, Status> {
        if !is_isolated_uid(uid)
            || !matches!(
                original_code,
                OP_RECORD_AUDIO | OP_RECORD_AUDIO_HOTWORD | OP_CAMERA
            )
        {
            return Ok(uid);
        }
        let Some(identity) = self.hotword_identity()? else {
            return Ok(uid);
        };
        if identity.isolated_uid == uid {
            Ok(identity.owner_uid)
        } else {
            Ok(uid)
        }
    }

    fn resolve_record_audio_op(&self, code: i32, uid: i32) -> Result<i32, Status> {
        if code != OP_RECORD_AUDIO_HOTWORD || !self.hotword_detection_service_required {
            return Ok(code);
        }
        let Some(identity) = self.hotword_identity()? else {
            return Ok(OP_RECORD_AUDIO);
        };
        if identity.isolated_uid == uid {
            Ok(OP_RECORD_AUDIO_HOTWORD)
        } else {
            Ok(OP_RECORD_AUDIO)
        }
    }

    fn resolve_sandboxed_service_op(&self, code: i32, uid: i32) -> Result<i32, Status> {
        if !is_isolated_uid(uid) || !matches!(code, OP_RECORD_AUDIO | OP_CAMERA) {
            return Ok(code);
        }
        let Some(identity) = self.hotword_identity()? else {
            return Ok(code);
        };
        if identity.isolated_uid != uid {
            return Ok(code);
        }
        Ok(match code {
            OP_RECORD_AUDIO => OP_RECORD_AUDIO_SANDBOXED,
            OP_CAMERA => OP_CAMERA_SANDBOXED,
            _ => code,
        })
    }

    fn resolve_datasource_op(
        &self,
        code: i32,
        uid: i32,
        package_name: Option<&str>,
        attribution_tag: Option<&str>,
    ) -> Result<i32, Status> {
        let code = self.resolve_record_audio_op(code, uid)?;
        let code = self.resolve_sandboxed_service_op(code, uid)?;
        let (Some(package_name), Some(attribution_tag)) = (package_name, attribution_tag) else {
            return Ok(code);
        };
        let app_id = uid % PER_USER_RANGE;
        let state = self.tags.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match code {
            OP_FINE_LOCATION | OP_COARSE_LOCATION => {
                let is_data_source = state.location_by_app_id.get(&app_id)
                    .map_or(false, |tags| tags.contains(package_name, attribution_tag));
                if !is_data_source {
                    return Ok(code);
                }
                Ok(match code {
                    OP_FINE_LOCATION => OP_FINE_LOCATION_SOURCE,
                    OP_COARSE_LOCATION => OP_COARSE_LOCATION_SOURCE,
                    _ => code,
                })
            }
            OP_ACTIVITY_RECOGNITION => {
                let is_data_source = state.activity_recognition_by_app_id.get(&app_id)
                    .map_or(false, |tags| tags.contains(package_name, attribution_tag));
                if is_data_source {
                    Ok(OP_ACTIVITY_RECOGNITION_SOURCE)
                } else {
                    Ok(code)
                }
            }
            _ => Ok(code),
        }
    }
}

impl AppOpsCheckOpsDelegate for NativeAppOpsPolicy {
    fn check_operation(
        &self,
        mut request: AppOpsDelegateCheckRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<i32, Status> {
        request.target.uid = self.resolve_uid(request.code, request.target.uid)?;
        next.check_operation(request)
    }

    fn check_audio_operation(
        &self,
        request: AppOpsDelegateAudioCheckRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<i32, Status> {
        // API 34 leaves `checkAudioOperation` outside AppOpsPolicy's translations.
        next.check_audio_operation(request)
    }

    fn note_operation(
        &self,
        mut request: AppOpsDelegateNoteRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<AidlResult, Status> {
        let original_code = request.code;
        request.code = self.resolve_datasource_op(
            request.code,
            request.target.uid,
            request.target.package_name.as_deref(),
            request.target.attribution_tag.as_deref(),
        )?;
        request.target.uid = self.resolve_uid(original_code, request.target.uid)?;
        next.note_operation(request)
    }

    fn note_proxy_operation(
        &self,
        mut request: AppOpsDelegateProxyNoteRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<AidlResult, Status> {
        request.code = self.resolve_datasource_op(
            request.code,
            request.attribution_source.uid,
            request.attribution_source.package_name.as_deref(),
            request.attribution_source.attribution_tag.as_deref(),
        )?;
        next.note_proxy_operation(request)
    }

    fn start_operation(
        &self,
        mut request: AppOpsDelegateStartRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<AidlResult, Status> {
        let original_code = request.code;
        request.code = self.resolve_datasource_op(
            request.code,
            request.target.uid,
            request.target.package_name.as_deref(),
            request.target.attribution_tag.as_deref(),
        )?;
        request.target.uid = self.resolve_uid(original_code, request.target.uid)?;
        next.start_operation(request)
    }

    fn start_proxy_operation(
        &self,
        mut request: AppOpsDelegateProxyStartRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<AidlResult, Status> {
        request.code = self.resolve_datasource_op(
            request.code,
            request.attribution_source.uid,
            request.attribution_source.package_name.as_deref(),
            request.attribution_source.attribution_tag.as_deref(),
        )?;
        next.start_proxy_operation(request)
    }

    fn finish_operation(
        &self,
        mut request: AppOpsDelegateFinishRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<(), Status> {
        let original_code = request.code;
        request.code = self.resolve_datasource_op(
            request.code,
            request.target.uid,
            request.target.package_name.as_deref(),
            request.target.attribution_tag.as_deref(),
        )?;
        request.target.uid = self.resolve_uid(original_code, request.target.uid)?;
        next.finish_operation(request)
    }

    fn finish_proxy_operation(
        &self,
        mut request: AppOpsDelegateProxyFinishRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<(), Status> {
        request.code = self.resolve_datasource_op(
            request.code,
            request.attribution_source.uid,
            request.attribution_source.package_name.as_deref(),
            request.attribution_source.attribution_tag.as_deref(),
        )?;
        next.finish_proxy_operation(request)
    }
}

fn product_feature(
    source: &dyn AppOpsPolicyProductConfigurationSource,
    feature: AppOpsPolicySystemFeature,
) -> Result<bool, String> {
    source
        .has_system_feature(feature)
        .map_err(|error| format!("AppOpsPolicy product feature {feature:?} query failed: {error}"))
}

fn fact<T>(name: &str, result: Result<T, String>) -> Result<T, Status> {
    result.map_err(|error| {
        Status::new_exception_str(
            ExceptionCode::ILLEGAL_STATE,
            Some(format!("AppOpsPolicy {name} failed: {error}")),
        )
    })
}

fn is_isolated_uid(uid: i32) -> bool {
    let Some(app_id) = app_id(uid) else {
        return false;
    };
    (FIRST_ISOLATED_APP_ID..=LAST_ISOLATED_APP_ID).contains(&app_id)
}

fn app_id(uid: i32) -> Option<i32> {
    (uid >= 0).then_some(uid % PER_USER_RANGE)
}
