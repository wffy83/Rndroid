// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! Process-global Android 14 StrictMode VM policy.
//!
//! ART heap walking, Java class/activity instance tracking, reflective hidden-API callbacks and
//! Java finalization are deliberately not reproduced here. Native resource, URI, network,
//! direct-boot, context and Intent owners use the typed entry points below.

use super::{
    post_async_dropbox, capture_native_stack, with_thread_policy_lax,
    NativeStrictModeError, NativeStrictModePenaltySink, NativeStrictModeStackTrace,
    NativeStrictModeThreadPolicy, NativeStrictModeThreadPolicyConfiguration, DETECT_THREAD_CUSTOM,
    DETECT_THREAD_DISK_READ, DETECT_THREAD_DISK_WRITE, DETECT_THREAD_EXPLICIT_GC,
    DETECT_THREAD_NETWORK, DETECT_THREAD_RESOURCE_MISMATCH, DETECT_THREAD_UNBUFFERED_IO,
    PENALTY_ALL, PENALTY_DEATH, PENALTY_DEATH_ON_CLEARTEXT_NETWORK,
    PENALTY_DEATH_ON_FILE_URI_EXPOSURE, PENALTY_DEATH_ON_NETWORK, PENALTY_DROPBOX, PENALTY_FLASH,
    PENALTY_LOG,
};
use native_handler_runtime::Executor;
use native_handler_runtime::uptime_millis;
use std::collections::hash_map::DefaultHasher;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard};

pub const DETECT_VM_CURSOR_LEAKS: i32 = 1 << 0;
pub const DETECT_VM_CLOSABLE_LEAKS: i32 = 1 << 1;
/// Pure Java/ART activity-instance tracking; rejected by this Native owner.
pub const DETECT_VM_ACTIVITY_LEAKS: i32 = 1 << 2;
/// Pure ART heap class-instance counting; rejected by this Native owner.
pub const DETECT_VM_INSTANCE_LEAKS: i32 = 1 << 3;
pub const DETECT_VM_REGISTRATION_LEAKS: i32 = 1 << 4;
pub const DETECT_VM_FILE_URI_EXPOSURE: i32 = 1 << 5;
pub const DETECT_VM_CLEARTEXT_NETWORK: i32 = 1 << 6;
pub const DETECT_VM_CONTENT_URI_WITHOUT_PERMISSION: i32 = 1 << 7;
pub const DETECT_VM_UNTAGGED_SOCKET: i32 = 1 << 8;
/// Pure ART/reflection hidden-API callback; rejected by this Native owner.
pub const DETECT_VM_NON_SDK_API_USAGE: i32 = 1 << 9;
pub const DETECT_VM_IMPLICIT_DIRECT_BOOT: i32 = 1 << 10;
pub const DETECT_VM_CREDENTIAL_PROTECTED_WHILE_LOCKED: i32 = 1 << 11;
pub const DETECT_VM_INCORRECT_CONTEXT_USE: i32 = 1 << 12;
pub const DETECT_VM_UNSAFE_INTENT_LAUNCH: i32 = 1 << 13;
pub const DETECT_VM_ALL: i32 = 0x0000_ffff;

const PURE_JAVA_VM_DETECTIONS: i32 =
    DETECT_VM_ACTIVITY_LEAKS | DETECT_VM_INSTANCE_LEAKS | DETECT_VM_NON_SDK_API_USAGE;
const SUPPORTED_VM_DETECTIONS: i32 = DETECT_VM_CURSOR_LEAKS
    | DETECT_VM_CLOSABLE_LEAKS
    | DETECT_VM_REGISTRATION_LEAKS
    | DETECT_VM_FILE_URI_EXPOSURE
    | DETECT_VM_CLEARTEXT_NETWORK
    | DETECT_VM_CONTENT_URI_WITHOUT_PERMISSION
    | DETECT_VM_UNTAGGED_SOCKET
    | DETECT_VM_IMPLICIT_DIRECT_BOOT
    | DETECT_VM_CREDENTIAL_PROTECTED_WHILE_LOCKED
    | DETECT_VM_INCORRECT_CONTEXT_USE
    | DETECT_VM_UNSAFE_INTENT_LAUNCH;
// Query validity is distinct from support for enabling a detection. The original
// caller can read any declared bit, including activity tracking disabled by
// initVmDefaults in userdebug, without installing or invoking its VM machinery.
const KNOWN_VM_DETECTIONS: i32 = SUPPORTED_VM_DETECTIONS | PURE_JAVA_VM_DETECTIONS;
const GENERAL_VM_PENALTIES: i32 = PENALTY_LOG | PENALTY_DROPBOX | PENALTY_DEATH;
const ALLOWED_VM_PENALTIES: i32 =
    GENERAL_VM_PENALTIES | PENALTY_DEATH_ON_CLEARTEXT_NETWORK | PENALTY_DEATH_ON_FILE_URI_EXPOSURE;
const MIN_VM_INTERVAL_MS: u64 = 1_000;

const API_HONEYCOMB: i32 = 11;
const API_JELLY_BEAN: i32 = 16;
const API_JELLY_BEAN_MR2: i32 = 18;
const API_M: i32 = 23;
const API_N: i32 = 24;
const API_O: i32 = 26;
const API_Q: i32 = 29;
const API_R: i32 = 30;
const API_S: i32 = 31;

static VM_STATE: Mutex<VmState> = Mutex::new(VmState::new());
static VM_POLICY_INSTALL: once_cell::sync::Lazy<native_monitor_client::Monitor> =
    once_cell::sync::Lazy::new(native_monitor_client::Monitor::new);

unsafe extern "C" fn vm_implicit_direct_boot_enabled() -> bool {
    super::NativeStrictMode::vm_implicit_direct_boot_enabled()
}

unsafe extern "C" fn on_implicit_direct_boot() -> *mut std::ffi::c_void {
    match super::NativeStrictMode::note_implicit_direct_boot() {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => native_handler_runtime::CallbackFailure::new(error).into_owned_handle(),
    }
}

unsafe extern "C" fn vm_cleartext_network_enabled() -> bool {
    lock_vm_state().snapshot.policy.mask & DETECT_VM_CLEARTEXT_NETWORK != 0
}

unsafe extern "C" fn on_cleartext_network_detected(
    packet: *const u8, length: usize,
) -> *mut std::ffi::c_void {
    let packet = if length == 0 { Vec::new() } else {
        std::slice::from_raw_parts(packet, length).to_vec()
    };
    match super::NativeStrictMode::note_cleartext_network(Some(packet)) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => {
            // Keep original Binder-produced exception operations when available. Other
            // pre-existing StrictMode diagnostic failures stay explicit, not successful calls.
            let status = match &error {
                NativeStrictModeVmError::ActivityManagerRegistration(status)
                | NativeStrictModeVmError::StorageQuery(status)
                | NativeStrictModeVmError::NetworkPolicy(status) => Some(status.as_ref()),
                _ => None,
            };
            let original = status.and_then(native_binder_death::proxy::uncaught_exception);
            match original {
                Some(original) => native_handler_runtime::CallbackFailure::from_uncaught(original),
                None => native_handler_runtime::CallbackFailure::new(error),
            }.into_owned_handle()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeStrictModeBuildVariant {
    User,
    Userdebug,
    Eng,
    /// AOSP `Build.TYPE` value other than its three recognized production values.
    Other,
}

impl NativeStrictModeBuildVariant {
    pub const fn is_debuggable(self) -> bool {
        matches!(self, Self::Userdebug | Self::Eng)
    }
}

/// Immutable facts projected once from `ApplicationInfo`, Build and StrictMode properties at
/// `bindApplication`. `application_debuggable` is retained as an observable bind fact; API-34's
/// StrictMode defaults do not use it as a gate.
pub struct NativeStrictModeAppBindFacts {
    package_name: String,
    target_sdk_version: i32,
    is_system_app: bool,
    application_debuggable: bool,
    build_variant: NativeStrictModeBuildVariant,
    disable_property: bool,
    visual_property: bool,
    cleartext_property: bool,
    explicit_gc_change_enabled: bool,
}

impl NativeStrictModeAppBindFacts {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        package_name: String,
        uid: u32,
        user_id: u32,
        target_sdk_version: i32,
        is_system_app: bool,
        application_debuggable: bool,
        build_variant: NativeStrictModeBuildVariant,
        disable_property: bool,
        visual_property: bool,
        cleartext_property: bool,
        explicit_gc_change_enabled: bool,
    ) -> Result<Self, NativeStrictModeVmError> {
        validate_process_facts(&package_name, uid, user_id, target_sdk_version)?;
        Ok(Self {
            package_name,
            target_sdk_version,
            is_system_app,
            application_debuggable,
            build_variant,
            disable_property,
            visual_property,
            cleartext_property,
            explicit_gc_change_enabled,
        })
    }
}

/// System-server facts for API-34's late `StrictMode.initVmDefaults(null)` call.
pub struct NativeStrictModeSystemServerFacts {
    current_development_target_sdk: i32,
    build_variant: NativeStrictModeBuildVariant,
    disable_property: bool,
    cleartext_property: bool,
}

impl NativeStrictModeSystemServerFacts {
    pub fn new(
        uid: u32,
        user_id: u32,
        current_development_target_sdk: i32,
        build_variant: NativeStrictModeBuildVariant,
        disable_property: bool,
        cleartext_property: bool,
    ) -> Result<Self, NativeStrictModeVmError> {
        validate_process_facts("android", uid, user_id, current_development_target_sdk)?;
        Ok(Self {
            current_development_target_sdk,
            build_variant,
            disable_property,
            cleartext_property,
        })
    }
}

fn validate_process_facts(
    package_name: &str,
    uid: u32,
    user_id: u32,
    target_sdk_version: i32,
) -> Result<(), NativeStrictModeVmError> {
    if package_name.is_empty() {
        return Err(NativeStrictModeVmError::InvalidBindFacts(
            "StrictMode package name must not be empty".to_owned(),
        ));
    }
    if target_sdk_version < 0 {
        return Err(NativeStrictModeVmError::InvalidBindFacts(format!(
            "StrictMode target SDK must not be negative: {target_sdk_version}"
        )));
    }
    if uid / 100_000 != user_id {
        return Err(NativeStrictModeVmError::InvalidBindFacts(format!(
            "StrictMode UID {uid} does not belong to user {user_id}"
        )));
    }
    Ok(())
}

fn is_bundled_system_app(package_name: Option<&str>, is_system_app: bool) -> bool {
    let Some(package_name) = package_name else {
        return true;
    };
    if !is_system_app
        || matches!(
            package_name,
            "com.android.vending" | "com.android.chrome" | "com.android.phone"
        )
    {
        return false;
    }
    package_name == "android"
        || package_name.starts_with("android.")
        || package_name.starts_with("com.android.")
}

#[derive(Clone)]
pub struct NativeStrictModeAppDefaultPolicies {
    thread_policy: NativeStrictModeThreadPolicy,
    vm_policy: NativeStrictModeVmPolicy,
    application_debuggable: bool,
}

impl NativeStrictModeAppDefaultPolicies {
    pub fn thread_policy(&self) -> NativeStrictModeThreadPolicy {
        self.thread_policy
    }

    pub fn vm_policy(&self) -> NativeStrictModeVmPolicy {
        self.vm_policy.clone()
    }

    pub const fn application_debuggable(&self) -> bool {
        self.application_debuggable
    }

}

pub struct NativeStrictModeSystemServerVmDefault {
    vm_policy: NativeStrictModeVmPolicy,
}

impl NativeStrictModeSystemServerVmDefault {
    pub fn vm_policy(&self) -> NativeStrictModeVmPolicy {
        self.vm_policy.clone()
    }

}

pub(super) fn default_thread_mask(
    target_sdk: i32,
    bundled: bool,
    build_variant: NativeStrictModeBuildVariant,
    disabled: bool,
    visual: bool,
    explicit_gc_change_enabled: bool,
) -> i32 {
    let mut mask = 0;
    if target_sdk >= API_HONEYCOMB {
        mask |= DETECT_THREAD_NETWORK | PENALTY_DEATH_ON_NETWORK;
    }
    if disabled
        || !matches!(
            build_variant,
            NativeStrictModeBuildVariant::Userdebug | NativeStrictModeBuildVariant::Eng
        )
        || !bundled
    {
        return with_implicit_default_log(mask);
    }
    mask |= DETECT_THREAD_DISK_READ | DETECT_THREAD_DISK_WRITE | DETECT_THREAD_NETWORK;
    if target_sdk >= API_HONEYCOMB {
        mask |= DETECT_THREAD_CUSTOM;
    }
    if target_sdk >= API_M {
        mask |= DETECT_THREAD_RESOURCE_MISMATCH;
    }
    if target_sdk >= API_O {
        mask |= DETECT_THREAD_UNBUFFERED_IO;
    }
    if explicit_gc_change_enabled {
        mask |= DETECT_THREAD_EXPLICIT_GC;
    }
    mask |= PENALTY_DROPBOX;
    match build_variant {
        NativeStrictModeBuildVariant::User => {}
        NativeStrictModeBuildVariant::Userdebug => {
            if visual {
                mask |= PENALTY_FLASH;
            }
        }
        NativeStrictModeBuildVariant::Eng => mask |= PENALTY_LOG | PENALTY_FLASH,
        NativeStrictModeBuildVariant::Other => {}
    }
    with_implicit_default_log(mask)
}

fn default_vm_mask(
    target_sdk: i32,
    bundled: bool,
    build_variant: NativeStrictModeBuildVariant,
    disabled: bool,
    cleartext_property: bool,
) -> i32 {
    let mut mask = 0;
    if target_sdk >= API_N {
        mask |= DETECT_VM_FILE_URI_EXPOSURE | PENALTY_DEATH_ON_FILE_URI_EXPOSURE;
    }
    if disabled
        || !matches!(
            build_variant,
            NativeStrictModeBuildVariant::Userdebug | NativeStrictModeBuildVariant::Eng
        )
        || !bundled
    {
        return with_implicit_default_log(mask);
    }
    mask |= DETECT_VM_CURSOR_LEAKS;
    if target_sdk >= API_HONEYCOMB {
        mask |= DETECT_VM_CLOSABLE_LEAKS;
    }
    if target_sdk >= API_JELLY_BEAN {
        mask |= DETECT_VM_REGISTRATION_LEAKS;
    }
    if target_sdk >= API_JELLY_BEAN_MR2 {
        mask |= DETECT_VM_FILE_URI_EXPOSURE;
    }
    if target_sdk >= API_M && cleartext_property {
        mask |= DETECT_VM_CLEARTEXT_NETWORK;
    }
    if target_sdk >= API_O {
        mask |= DETECT_VM_CONTENT_URI_WITHOUT_PERMISSION | DETECT_VM_UNTAGGED_SOCKET;
    }
    if target_sdk >= API_Q {
        mask |= DETECT_VM_CREDENTIAL_PROTECTED_WHILE_LOCKED;
    }
    if target_sdk >= API_R {
        mask |= DETECT_VM_INCORRECT_CONTEXT_USE;
    }
    if target_sdk >= API_S {
        mask |= DETECT_VM_UNSAFE_INTENT_LAUNCH;
    }
    mask |= PENALTY_DROPBOX;
    if matches!(build_variant, NativeStrictModeBuildVariant::Eng) {
        mask |= PENALTY_LOG;
    }
    with_implicit_default_log(mask)
}

fn with_implicit_default_log(mut mask: i32) -> i32 {
    // Both API-34 builders add logging when detections exist but the only configured penalty is a
    // specialized death bit (death-on-network, death-on-cleartext, or death-on-file-URI).
    if mask != 0 && mask & (PENALTY_DEATH | PENALTY_LOG | PENALTY_DROPBOX) == 0 {
        mask |= PENALTY_LOG;
    }
    mask
}

#[derive(Clone)]
pub struct NativeStrictModeVmPolicy {
    mask: i32,
    listener: Option<Arc<dyn NativeStrictModeVmViolationListener>>,
    listener_executor: Option<Arc<dyn Executor>>,
}

impl NativeStrictModeVmPolicy {
    pub const fn lax() -> Self {
        Self {
            mask: 0,
            listener: None,
            listener_executor: None,
        }
    }

    pub fn from_mask(mask: i32) -> Result<Self, NativeStrictModeVmError> {
        let policy = Self {
            mask,
            listener: None,
            listener_executor: None,
        };
        validate_vm_policy(&policy)?;
        Ok(policy)
    }

    pub const fn mask(&self) -> i32 {
        self.mask
    }
}

pub struct NativeStrictModeVmPolicyBuilder {
    mask: i32,
    listener: Option<Arc<dyn NativeStrictModeVmViolationListener>>,
    listener_executor: Option<Arc<dyn Executor>>,
}

impl NativeStrictModeVmPolicyBuilder {
    pub const fn new() -> Self {
        Self {
            mask: 0,
            listener: None,
            listener_executor: None,
        }
    }

    pub fn from_policy(policy: &NativeStrictModeVmPolicy) -> Self {
        Self {
            mask: policy.mask,
            listener: policy.listener.clone(),
            listener_executor: policy.listener_executor.clone(),
        }
    }

    pub fn enable(mut self, bits: i32) -> Self {
        self.mask |= bits;
        self
    }

    pub fn disable(mut self, bits: i32) -> Self {
        self.mask &= !bits;
        self
    }

    pub fn penalty_listener(
        mut self,
        executor: Arc<dyn Executor>,
        listener: Arc<dyn NativeStrictModeVmViolationListener>,
    ) -> Self {
        self.listener = Some(listener);
        self.listener_executor = Some(executor);
        self
    }

    pub fn build(mut self) -> Result<NativeStrictModeVmPolicy, NativeStrictModeVmError> {
        if self.listener.is_none()
            && self.mask != 0
            && self.mask & (PENALTY_DEATH | PENALTY_LOG | PENALTY_DROPBOX) == 0
        {
            self.mask |= PENALTY_LOG;
        }
        let policy = NativeStrictModeVmPolicy {
            mask: self.mask,
            listener: self.listener,
            listener_executor: self.listener_executor,
        };
        validate_vm_policy(&policy)?;
        Ok(policy)
    }
}

impl Default for NativeStrictModeVmPolicyBuilder {
    fn default() -> Self {
        Self::new()
    }
}

fn validate_vm_policy(policy: &NativeStrictModeVmPolicy) -> Result<(), NativeStrictModeVmError> {
    if policy.mask & PURE_JAVA_VM_DETECTIONS != 0 {
        return Err(NativeStrictModeVmError::UnsupportedPureVmDetection(
            policy.mask & PURE_JAVA_VM_DETECTIONS,
        ));
    }
    let unknown_detection = policy.mask & DETECT_VM_ALL & !SUPPORTED_VM_DETECTIONS;
    if unknown_detection != 0 {
        return Err(NativeStrictModeVmError::InvalidPolicy(format!(
            "unsupported StrictMode VM detection bits {unknown_detection:#x}"
        )));
    }
    let unknown_bits = policy.mask & !(DETECT_VM_ALL | ALLOWED_VM_PENALTIES);
    if unknown_bits != 0 {
        return Err(NativeStrictModeVmError::InvalidPolicy(format!(
            "unsupported StrictMode VM penalty bits {unknown_bits:#x}"
        )));
    }
    if policy.mask & SUPPORTED_VM_DETECTIONS != 0
        && policy.mask
            & (GENERAL_VM_PENALTIES
                | PENALTY_DEATH_ON_CLEARTEXT_NETWORK
                | PENALTY_DEATH_ON_FILE_URI_EXPOSURE)
            == 0
        && policy.listener.is_none()
    {
        return Err(NativeStrictModeVmError::InvalidPolicy(
            "StrictMode VM detection has no enforced penalty".to_owned(),
        ));
    }
    if policy.listener.is_some() != policy.listener_executor.is_some() {
        return Err(NativeStrictModeVmError::InvalidPolicy(
            "StrictMode VM listener and executor must be installed together".to_owned(),
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum NativeStrictModeCleartextNetworkPolicy {
    Accept = 0,
    Log = 1,
    Reject = 2,
}

pub trait NativeStrictModeVmPenaltySink: Send + Sync + 'static {
    /// Synchronous AMS/DropBox delivery. StrictMode selects whether this call itself is placed on
    /// the supplied existing executor.
    fn report_dropbox(
        &self,
        report: NativeStrictModeVmPenaltyReport,
    ) -> Result<(), NativeStrictModeVmError>;
}

pub trait NativeStrictModeVmViolationListener: Send + Sync + 'static {
    fn on_vm_violation(&self, violation: NativeStrictModeVmViolation);
}

#[derive(Clone)]
pub struct NativeStrictModeVmPolicyConfiguration {
    policy: NativeStrictModeVmPolicy,
    penalty_sink: Option<Arc<dyn NativeStrictModeVmPenaltySink>>,
}

impl NativeStrictModeVmPolicyConfiguration {
    pub fn new(policy: NativeStrictModeVmPolicy) -> Self {
        Self {
            policy,
            penalty_sink: None,
        }
    }

    pub fn with_dropbox_route(
        policy: NativeStrictModeVmPolicy,
        penalty_sink: Arc<dyn NativeStrictModeVmPenaltySink>,
    ) -> Self {
        Self {
            policy,
            penalty_sink: Some(penalty_sink),
        }
    }

}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum NativeStrictModeRegistrationKind {
    IntentReceiver,
    ServiceConnection,
}

/// Exact CloseGuard diagnostic text. Holding table: units / member / original arbitrary
/// UTF-16 message / violation or report retirement. Other violation representations are unchanged.
#[derive(Clone, Eq, PartialEq)]
pub struct CloseGuardText(Vec<u16>);
impl std::fmt::Debug for CloseGuardText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match String::from_utf16(&self.0) {
            Ok(text) => std::fmt::Debug::fmt(&text, f),
            Err(_) => f.debug_tuple("UTF16").field(&self.0).finish(),
        }
    }
}
impl CloseGuardText {
    pub fn as_utf16(&self) -> &[u16] { &self.0 }
}
impl From<Vec<u16>> for CloseGuardText { fn from(text: Vec<u16>) -> Self { Self(text) } }
impl From<String> for CloseGuardText { fn from(text: String) -> Self { Self(text.encode_utf16().collect()) } }
impl std::hash::Hash for CloseGuardText {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        // Preserve the existing String fingerprint for every formerly representable value.
        // Invalid UTF-16 is new to this Native edge and keeps all of its original code units.
        match String::from_utf16(&self.0) {
            Ok(text) => text.hash(state),
            Err(_) => self.0.hash(state),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum NativeStrictModeVmViolationKind {
    SqliteObjectLeaked {
        detail: String,
    },
    ClosableObjectLeaked {
        detail: CloseGuardText,
        /// Message of the original allocation-site Throwable, separate from violation detail.
        allocation_message: Option<CloseGuardText>,
    },
    RegistrationLeaked {
        kind: NativeStrictModeRegistrationKind,
    },
    FileUriExposed {
        uri: String,
        location: String,
    },
    CleartextNetwork {
        uid: u32,
        destination_address: Option<Vec<u8>>,
        first_packet: Option<Vec<u8>>,
    },
    ContentUriWithoutPermission {
        uri: String,
        location: String,
    },
    UntaggedSocket,
    ImplicitDirectBoot,
    CredentialProtectedWhileLocked {
        path: String,
        user_id: i32,
    },
    IncorrectContextUse {
        detail: String,
        /// Actual original cause, retained for listener/report lifetime; legacy stack-only
        /// callers cannot manufacture its unavailable class/message metadata.
        cause: Option<super::OriginalThrowable>,
    },
    UnsafeIntentLaunch {
        detail: String,
    },
}

impl NativeStrictModeVmViolationKind {
    fn detection_bit(&self) -> i32 {
        match self {
            Self::SqliteObjectLeaked { .. } => DETECT_VM_CURSOR_LEAKS,
            Self::ClosableObjectLeaked { .. } => DETECT_VM_CLOSABLE_LEAKS,
            Self::RegistrationLeaked { .. } => DETECT_VM_REGISTRATION_LEAKS,
            Self::FileUriExposed { .. } => DETECT_VM_FILE_URI_EXPOSURE,
            Self::CleartextNetwork { .. } => DETECT_VM_CLEARTEXT_NETWORK,
            Self::ContentUriWithoutPermission { .. } => DETECT_VM_CONTENT_URI_WITHOUT_PERMISSION,
            Self::UntaggedSocket => DETECT_VM_UNTAGGED_SOCKET,
            Self::ImplicitDirectBoot => DETECT_VM_IMPLICIT_DIRECT_BOOT,
            Self::CredentialProtectedWhileLocked { .. } => {
                DETECT_VM_CREDENTIAL_PROTECTED_WHILE_LOCKED
            }
            Self::IncorrectContextUse { .. } => DETECT_VM_INCORRECT_CONTEXT_USE,
            Self::UnsafeIntentLaunch { .. } => DETECT_VM_UNSAFE_INTENT_LAUNCH,
        }
    }
}

/// Original UnsafeIntentLaunchViolation's transient mIntent reference. This reference is
/// available to local listeners but is not part of ViolationInfo's fingerprint or wire data.
#[derive(Clone)]
pub struct NativeStrictModeUnsafeIntent(pub Arc<crate::native_intent::Intent>);
impl std::fmt::Debug for NativeStrictModeUnsafeIntent {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The existing secure Android display omits raw extra fields and protects URI spelling.
        // Never allow an enclosing diagnostic's derived Debug to expand the transient payload.
        std::fmt::Display::fmt(&*self.0, formatter)
    }
}
impl PartialEq for NativeStrictModeUnsafeIntent {
    fn eq(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}
impl Eq for NativeStrictModeUnsafeIntent {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeStrictModeVmViolation {
    pub kind: NativeStrictModeVmViolationKind,
    pub unsafe_intent: Option<NativeStrictModeUnsafeIntent>,
    pub stack: NativeStrictModeStackTrace,
    pub origin_stack: Option<NativeStrictModeStackTrace>,
    pub penalty_mask: i32,
    pub violation_uptime_millis: u64,
    /// VM violations are never Looper-timed in API-34.
    pub duration_millis: i32,
    /// VM violations are not numbered inside a Looper batch.
    pub violation_num_this_loop: u32,
    /// API-34 explicitly erases ambient thread diagnostics for process-wide violations.
    pub num_animations_running: u32,
    pub broadcast_intent_action: Option<String>,
    pub tags: Option<Vec<String>>,
    /// ART class-instance violations are excluded, so this is always absent.
    pub num_instances: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeStrictModeVmPenaltyReport {
    pub violation: NativeStrictModeVmViolation,
    pub penalties: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NativeStrictModeVmError {
    InvalidBindFacts(String),
    InvalidPolicy(String),
    UnsupportedPureVmDetection(i32),
    Diagnostic(NativeStrictModeError),
    PenaltyDelivery(String),
    ActivityManagerRegistration(Arc<binder::Status>),
    StorageQuery(Arc<binder::Status>),
    NetworkPolicy(Arc<binder::Status>),
    FileUriExposureDeath(Box<NativeStrictModeVmViolation>),
    DeathOutput(Arc<super::VmDeathOutputError>),
}

impl fmt::Display for NativeStrictModeVmError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBindFacts(message)
            | Self::InvalidPolicy(message)
            | Self::PenaltyDelivery(message) => formatter.write_str(message),
            Self::UnsupportedPureVmDetection(bits) => write!(
                formatter,
                "StrictMode VM bits {bits:#x} require excluded Java/ART class, heap or reflection machinery"
            ),
            Self::Diagnostic(error) => write!(formatter, "StrictMode VM diagnostic failed: {error}"),
            Self::FileUriExposureDeath(violation) => write!(
                formatter,
                "StrictMode requires synchronous file-URI exposure failure for {:?}",
                violation.kind
            ),
            Self::DeathOutput(error) => write!(formatter, "StrictMode System.err failed: {error}"),
            Self::ActivityManagerRegistration(error) => write!(formatter, "StrictMode callback registration failed: {error}"),
            Self::StorageQuery(error) => write!(formatter, "StrictMode user key query failed: {error}"),
            Self::NetworkPolicy(error) => write!(formatter, "StrictMode network policy failed: {error}"),
        }
    }
}

impl std::error::Error for NativeStrictModeVmError {}

impl NativeStrictModeVmError {
    /// Original Framework callers retain this actual VM-policy delivery failure.
    /// This uses the same owner conversion as Context and CloseGuard, not diagnostic text.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        self.into_context_callback_failure()
    }
    /// Original typed delivery errors keep their existing Throwable/Status root;
    /// Native policy/capture invariants remain Native errors, never guessed classes.
    pub(super) fn into_context_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Diagnostic(error) => error.into_callback_failure(),
            original @ (Self::ActivityManagerRegistration(_) | Self::StorageQuery(_)
                | Self::NetworkPolicy(_)) => {
                let status = match &original {
                    Self::ActivityManagerRegistration(status) | Self::StorageQuery(status)
                        | Self::NetworkPolicy(status) => status.as_ref(),
                    _ => unreachable!("original Status variants matched above"),
                };
                // The Arc-held Status is not copied/reconstructed. The existing
                // borrowed adapter retains its SAME LocalException root; absent
                // producer readout keeps this owned Native failure opaque.
                match native_binder_death::failure::uncaught_exception(status) {
                    Some(uncaught) => unsafe {
                        native_handler_runtime::CallbackFailure::from_uncaught(uncaught)
                    },
                    None => native_handler_runtime::CallbackFailure::new(original),
                }
            },
            other => native_handler_runtime::CallbackFailure::new(other),
        }
    }
}

#[derive(Clone)]
struct VmPolicySnapshot {
    policy: NativeStrictModeVmPolicy,
    penalty_sink: Option<Arc<dyn NativeStrictModeVmPenaltySink>>,
}

impl VmPolicySnapshot {
    // Original StrictMode.sVmPolicy is VmPolicy.LAX before any explicit setVmPolicy.
    // This initial process state does not install CloseGuard, network or Binder callbacks.
    const fn initial_lax() -> Self {
        Self {
            policy: NativeStrictModeVmPolicy::lax(),
            penalty_sink: None,
        }
    }
}

struct VmState {
    snapshot: VmPolicySnapshot,
    current_user_key_unlocked: bool,
    last_violation_time: Vec<(u64, u64)>,
}

impl VmState {
    const fn new() -> Self {
        Self {
            snapshot: VmPolicySnapshot::initial_lax(),
            current_user_key_unlocked: false,
            last_violation_time: Vec::new(),
        }
    }
}

fn lock_vm_state() -> MutexGuard<'static, VmState> {
    VM_STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn cleartext_policy(mask: i32) -> NativeStrictModeCleartextNetworkPolicy {
    if mask & DETECT_VM_CLEARTEXT_NETWORK == 0 {
        NativeStrictModeCleartextNetworkPolicy::Accept
    } else if mask & (PENALTY_DEATH | PENALTY_DEATH_ON_CLEARTEXT_NETWORK) != 0 {
        NativeStrictModeCleartextNetworkPolicy::Reject
    } else {
        NativeStrictModeCleartextNetworkPolicy::Log
    }
}

fn validate_vm_configuration(
    configuration: &NativeStrictModeVmPolicyConfiguration,
) -> Result<(), NativeStrictModeVmError> {
    validate_vm_policy(&configuration.policy)?;
    if configuration.policy.mask & PENALTY_DROPBOX != 0 && configuration.penalty_sink.is_none() {
        return Err(NativeStrictModeVmError::InvalidPolicy(
            "StrictMode VM DropBox penalty requires a live AMS/DropBox sink".to_owned(),
        ));
    }
    Ok(())
}

fn install_vm_configuration(
    configuration: NativeStrictModeVmPolicyConfiguration,
) -> Result<(), NativeStrictModeVmError> {
    validate_vm_configuration(&configuration)?;
    // Original StrictMode.class monitor is recursive; reporter ownership callbacks may reenter.
    let install_guard = VM_POLICY_INSTALL.enter();
    let new_snapshot = VmPolicySnapshot {
        policy: configuration.policy,
        penalty_sink: configuration.penalty_sink,
    };
    let displaced_snapshot = {
        let mut state = lock_vm_state();
        std::mem::replace(&mut state.snapshot, new_snapshot.clone())
    };

    // Original setVmPolicy publishes the policy before directly installing CloseGuard's
    // Android reporter and enabled state. This is not a host-injected runtime capability.
    super::close_guard::set_enabled(new_snapshot.policy.mask & DETECT_VM_CLOSABLE_LEAKS != 0);

    if let Err(error) = apply_runtime_policy(new_snapshot.policy.mask) {
        // AOSP has no transactional rollback of sVmPolicy or CloseGuard. Non-caught
        // failures after publication leave those earlier effects in place.
        drop(install_guard);
        drop(displaced_snapshot);
        return Err(error);
    }
    super::block_guard::sync_vm(new_snapshot.policy.mask);
    drop(install_guard);
    drop(displaced_snapshot);
    Ok(())
}

fn apply_runtime_policy(
    mask: i32,
) -> Result<(), NativeStrictModeVmError> {
    super::network_policy::apply(cleartext_policy(mask))?;
    if mask & DETECT_VM_UNSAFE_INTENT_LAUNCH != 0 {
        super::unsafe_intent_registration::register_unsafe_intent_callback()
            .map_err(|error| NativeStrictModeVmError::ActivityManagerRegistration(Arc::new(error)))?;
    }
    Ok(())
}

fn vm_snapshot() -> VmPolicySnapshot {
    lock_vm_state().snapshot.clone()
}

fn note_vm_violation(
    kind: NativeStrictModeVmViolationKind,
    origin_stack: Option<NativeStrictModeStackTrace>,
    force_death: bool,
) -> Result<(), NativeStrictModeVmError> {
    let snapshot = vm_snapshot();
    if snapshot.policy.mask & kind.detection_bit() == 0 {
        return Ok(());
    }
    report_vm_violation(snapshot, kind, origin_stack, force_death, None)
}

pub(super) fn report_incorrect_context_use(detail: String, origin: NativeStrictModeStackTrace,
    cause: super::OriginalThrowable) -> Result<(), NativeStrictModeVmError> {
    // onIncorrectContextUsed does not recheck detection after assertUiContext checked it.
    // Read current penalties, including the original initial LAX state, then release the lock.
    let snapshot = lock_vm_state().snapshot.clone();
    report_vm_violation(snapshot, NativeStrictModeVmViolationKind::IncorrectContextUse {
        detail, cause: Some(cause),
    }, Some(origin), false, None)
}

pub(super) fn report_close_guard(detail: Vec<u16>, allocation_message: Option<Vec<u16>>,
    origin_stack: Option<NativeStrictModeStackTrace>)
    -> Result<(), NativeStrictModeVmError> {
    // AndroidCloseGuardReporter calls onVmPolicyViolation directly. A stack captured when
    // enabled must still report after detection is disabled, using the CURRENT penalty policy.
    report_vm_violation(vm_snapshot(), NativeStrictModeVmViolationKind::ClosableObjectLeaked {
        detail: detail.into(), allocation_message: allocation_message.map(Into::into) }, origin_stack, false, None)
}

fn report_vm_violation(
    snapshot: VmPolicySnapshot,
    kind: NativeStrictModeVmViolationKind,
    mut origin_stack: Option<NativeStrictModeStackTrace>,
    force_death: bool,
    unsafe_intent: Option<NativeStrictModeUnsafeIntent>,
) -> Result<(), NativeStrictModeVmError> {
    // IntentReceiverLeakedViolation and ServiceConnectionLeakedViolation replace their own stack
    // with the registration site. Cause-based SQLite/CloseGuard/context violations retain a
    // current report stack plus the separately typed origin stack.
    let stack = if matches!(
        &kind,
        NativeStrictModeVmViolationKind::RegistrationLeaked { .. }
    ) {
        origin_stack.take().ok_or_else(|| {
            NativeStrictModeVmError::InvalidPolicy(
                "registration leak requires its authoritative registration stack".to_owned(),
            )
        })?
    } else {
        capture_native_stack().map_err(NativeStrictModeVmError::Diagnostic)?
    };
    let violation = NativeStrictModeVmViolation {
        kind,
        unsafe_intent,
        stack,
        origin_stack,
        penalty_mask: snapshot.policy.mask & PENALTY_ALL,
        violation_uptime_millis: uptime_millis(),
        duration_millis: -1,
        violation_num_this_loop: 0,
        num_animations_running: 0,
        broadcast_intent_action: None,
        tags: None,
        num_instances: None,
    };
    deliver_vm_violation(snapshot, violation, force_death)
}

pub(super) fn violation_fingerprint(violation: &NativeStrictModeVmViolation) -> Result<u64, NativeStrictModeVmError> {
    let mut hasher = DefaultHasher::new();
    violation.kind.hash(&mut hasher);
    violation.stack.hash_identity(&mut hasher).map_err(NativeStrictModeVmError::Diagnostic)?;
    violation.origin_stack.is_some().hash(&mut hasher);
    if let Some(stack) = &violation.origin_stack {
        stack.hash_identity(&mut hasher).map_err(NativeStrictModeVmError::Diagnostic)?;
    }
    Ok(hasher.finish())
}

fn should_rate_limit(violation: &NativeStrictModeVmViolation) -> Result<bool, NativeStrictModeVmError> {
    let fingerprint = violation_fingerprint(violation)?;
    let now = uptime_millis();
    let mut state = lock_vm_state();
    state
        .last_violation_time
        .retain(|(_, timestamp)| now.wrapping_sub(*timestamp) <= MIN_VM_INTERVAL_MS);
    if state.last_violation_time.iter().any(|(previous, last)| {
        *previous == fingerprint && now.wrapping_sub(*last) <= MIN_VM_INTERVAL_MS
    }) {
        Ok(true)
    } else {
        state.last_violation_time.push((fingerprint, now));
        Ok(false)
    }
}

struct VmPolicyRestoreGuard(Option<VmPolicySnapshot>);

impl Drop for VmPolicyRestoreGuard {
    fn drop(&mut self) {
        let Some(previous) = self.0.take() else {
            return;
        };
        if let Err(error) = install_vm_configuration(NativeStrictModeVmPolicyConfiguration {
            policy: previous.policy,
            penalty_sink: previous.penalty_sink,
        }) {
            super::penalty_log::error(&format!("FATAL restoring StrictMode VM policy after listener: {error}"));
            std::process::abort();
        }
    }
}

fn run_vm_listener_with_lax_policy(
    listener: Arc<dyn NativeStrictModeVmViolationListener>,
    violation: NativeStrictModeVmViolation,
) {
    let previous = vm_snapshot();
    if let Err(error) = install_vm_configuration(NativeStrictModeVmPolicyConfiguration::new(
        NativeStrictModeVmPolicy::lax(),
    )) {
        super::penalty_log::error(&format!("FATAL entering lax StrictMode VM listener policy: {error}"));
        std::process::abort();
    }
    let restore = VmPolicyRestoreGuard(Some(previous));
    listener.on_vm_violation(violation);
    drop(restore);
}

fn deliver_vm_violation(
    snapshot: VmPolicySnapshot,
    violation: NativeStrictModeVmViolation,
    force_death: bool,
) -> Result<(), NativeStrictModeVmError> {
    if should_rate_limit(&violation)? {
        return Ok(());
    }
    let penalty_death = snapshot.policy.mask & PENALTY_DEATH != 0 || force_death;
    if snapshot.policy.mask & PENALTY_LOG != 0 {
        super::penalty_log::vm_violation(&violation).map_err(NativeStrictModeVmError::Diagnostic)?;
    }
    if snapshot.policy.mask & PENALTY_DROPBOX != 0 {
        let sink = snapshot.penalty_sink.clone().ok_or_else(|| {
            NativeStrictModeVmError::PenaltyDelivery(
                "StrictMode VM DropBox route disappeared".to_owned(),
            )
        })?;
        let report = NativeStrictModeVmPenaltyReport {
            violation: violation.clone(),
            penalties: PENALTY_DROPBOX,
        };
        if penalty_death {
            with_thread_policy_lax(|| sink.report_dropbox(report))?;
        } else {
            post_async_dropbox(move || with_thread_policy_lax(|| sink.report_dropbox(report)))
                .map_err(NativeStrictModeVmError::Diagnostic)?;
        }
    }
    if penalty_death {
        // An already-started/reentrant Runtime.exit returns. AOSP continues to the listener;
        // successful Process.killProcess is terminal before Runtime.exit is reached.
        super::vm_death::penalty_death()?;
    }
    if let (Some(listener), Some(executor)) = (
        snapshot.policy.listener.clone(),
        snapshot.policy.listener_executor.clone(),
    ) {
        if let Err(error) = executor.execute(Box::new(move || {
            run_vm_listener_with_lax_policy(listener, violation);
        })) {
            super::penalty_log::error(&format!("VmPolicy penaltyCallback failed: {error}"));
        }
    }
    Ok(())
}

impl super::NativeStrictMode {
    pub fn compute_app_default_policies(
        facts: NativeStrictModeAppBindFacts,
    ) -> Result<NativeStrictModeAppDefaultPolicies, NativeStrictModeVmError> {
        let bundled = is_bundled_system_app(Some(&facts.package_name), facts.is_system_app);
        let disabled = facts.disable_property;
        let thread_mask = default_thread_mask(
            facts.target_sdk_version,
            bundled,
            facts.build_variant,
            disabled,
            facts.visual_property,
            facts.explicit_gc_change_enabled,
        );
        let vm_mask = default_vm_mask(
            facts.target_sdk_version,
            bundled,
            facts.build_variant,
            disabled,
            facts.cleartext_property,
        );
        Ok(NativeStrictModeAppDefaultPolicies {
            thread_policy: NativeStrictModeThreadPolicy::new(thread_mask),
            vm_policy: NativeStrictModeVmPolicy::from_mask(vm_mask)?,
            application_debuggable: facts.application_debuggable,
        })
    }

    pub fn compute_system_server_vm_default(
        facts: NativeStrictModeSystemServerFacts,
    ) -> Result<NativeStrictModeSystemServerVmDefault, NativeStrictModeVmError> {
        let vm_mask = default_vm_mask(
            facts.current_development_target_sdk,
            true,
            facts.build_variant,
            facts.disable_property,
            facts.cleartext_property,
        );
        Ok(NativeStrictModeSystemServerVmDefault {
            vm_policy: NativeStrictModeVmPolicy::from_mask(vm_mask)?,
        })
    }

    pub fn install_process_vm_policy(
        configuration: NativeStrictModeVmPolicyConfiguration,
    ) -> Result<(), NativeStrictModeVmError> {
        install_vm_configuration(configuration)
    }

    pub fn current_vm_policy() -> NativeStrictModeVmPolicy {
        vm_snapshot().policy
    }

    pub fn app_default_thread_configuration(
        defaults: &NativeStrictModeAppDefaultPolicies,
        penalty_sink: Arc<dyn NativeStrictModePenaltySink>,
    ) -> NativeStrictModeThreadPolicyConfiguration {
        NativeStrictModeThreadPolicyConfiguration::with_penalty_sink(
            defaults.thread_policy,
            penalty_sink,
        )
    }

    pub fn vm_detection_enabled(detection_bit: i32) -> Result<bool, NativeStrictModeVmError> {
        if detection_bit & KNOWN_VM_DETECTIONS == 0
            || detection_bit & !KNOWN_VM_DETECTIONS != 0
        {
            return Err(NativeStrictModeVmError::InvalidPolicy(format!(
                "invalid StrictMode VM detection query {detection_bit:#x}"
            )));
        }
        Ok(vm_snapshot().policy.mask & detection_bit != 0)
    }

    /// The original process root lends its operations, not a policy snapshot or another owner.
    pub fn implicit_direct_boot_operations() -> super::StrictModeVmOperations {
        super::StrictModeVmOperations {
            vm_implicit_direct_boot_enabled,
            on_implicit_direct_boot,
            vm_cleartext_network_enabled,
            on_cleartext_network_detected,
            assert_ui_context: super::ui_context::assert_ui_context,
        }
    }

    /// StrictMode.vmImplicitDirectBootEnabled also reads the original initial VmPolicy.LAX.
    /// Explicit policy replacement does not create an initialization prerequisite either.
    pub fn vm_implicit_direct_boot_enabled() -> bool {
        lock_vm_state().snapshot.policy.mask & DETECT_VM_IMPLICIT_DIRECT_BOOT != 0
    }

    pub fn vm_incorrect_context_use_enabled() -> bool {
        lock_vm_state().snapshot.policy.mask & DETECT_VM_INCORRECT_CONTEXT_USE != 0
    }

    /// Original vmSqliteObjectLeaksEnabled reads the live policy, including initial LAX.
    pub fn vm_sqlite_object_leaks_enabled() -> bool {
        lock_vm_state().snapshot.policy.mask & DETECT_VM_CURSOR_LEAKS != 0
    }

    pub fn note_sqlite_object_leaked(
        detail: impl Into<String>,
        allocation_stack: Option<NativeStrictModeStackTrace>,
    ) -> Result<(), NativeStrictModeVmError> {
        note_vm_violation(
            NativeStrictModeVmViolationKind::SqliteObjectLeaked {
                detail: detail.into(),
            },
            allocation_stack,
            false,
        )
    }

    pub fn note_closable_object_leaked(
        detail: impl Into<String>,
        allocation_stack: Option<NativeStrictModeStackTrace>,
    ) -> Result<(), NativeStrictModeVmError> {
        let detail: String = detail.into();
        note_vm_violation(
            NativeStrictModeVmViolationKind::ClosableObjectLeaked {
                detail: detail.into(),
                allocation_message: None,
            },
            allocation_stack,
            false,
        )
    }

    pub fn note_registration_leaked(
        kind: NativeStrictModeRegistrationKind,
        registration_stack: NativeStrictModeStackTrace,
    ) -> Result<(), NativeStrictModeVmError> {
        note_vm_violation(
            NativeStrictModeVmViolationKind::RegistrationLeaked { kind },
            Some(registration_stack),
            false,
        )
    }

    /// Reads the actual registration Throwable's existing stack for the original
    /// IntentReceiverLeakedViolation setter, not a new report-site capture.
    /// # Safety
    /// The original Throwable lease protects this readout and its shared trace
    /// for the complete synchronous projection.
    pub unsafe fn registration_stack_from_readout(original: native_throwable_print_abi::BorrowedException)
        -> Result<NativeStrictModeStackTrace, NativeStrictModeVmError> {
        let root = original.root().ok_or_else(|| NativeStrictModeVmError::InvalidPolicy(
            "registration location lacks its original Throwable readout".to_owned()))?;
        if root.stack_trace_empty { return Ok(NativeStrictModeStackTrace::from_frames(Vec::new())); }
        if root.trace.is_null() {
            return Err(NativeStrictModeVmError::InvalidPolicy(
                "registration location stack capture is unavailable".to_owned()));
        }
        super::copy_native_stack(root.trace).map_err(NativeStrictModeVmError::Diagnostic)
    }

    pub fn note_file_uri_exposed(
        uri: impl Into<String>,
        location: impl Into<String>,
    ) -> Result<(), NativeStrictModeVmError> {
        let snapshot = vm_snapshot();
        if snapshot.policy.mask & DETECT_VM_FILE_URI_EXPOSURE == 0 {
            return Ok(());
        }
        let kind = NativeStrictModeVmViolationKind::FileUriExposed {
            uri: uri.into(),
            location: location.into(),
        };
        if snapshot.policy.mask & PENALTY_DEATH_ON_FILE_URI_EXPOSURE != 0 {
            let violation = NativeStrictModeVmViolation {
                kind,
                unsafe_intent: None,
                stack: capture_native_stack().map_err(NativeStrictModeVmError::Diagnostic)?,
                origin_stack: None,
                penalty_mask: snapshot.policy.mask & PENALTY_ALL,
                violation_uptime_millis: uptime_millis(),
                duration_millis: -1,
                violation_num_this_loop: 0,
                num_animations_running: 0,
                broadcast_intent_action: None,
                tags: None,
                num_instances: None,
            };
            return Err(NativeStrictModeVmError::FileUriExposureDeath(Box::new(
                violation,
            )));
        }
        note_vm_violation(kind, None, false)
    }

    pub fn note_content_uri_without_permission(
        uri: impl Into<String>,
        location: impl Into<String>,
    ) -> Result<(), NativeStrictModeVmError> {
        note_vm_violation(
            NativeStrictModeVmViolationKind::ContentUriWithoutPermission {
                uri: uri.into(),
                location: location.into(),
            },
            None,
            false,
        )
    }

    pub fn note_cleartext_network(
        first_packet: Option<Vec<u8>>,
    ) -> Result<(), NativeStrictModeVmError> {
        let uid = unsafe { libc::getuid() };
        let destination_address = first_packet.as_ref().and_then(|packet| {
            if packet.len() >= 20 && packet[0] & 0xf0 == 0x40 {
                Some(packet[16..20].to_vec())
            } else if packet.len() >= 40 && packet[0] & 0xf0 == 0x60 {
                Some(packet[24..40].to_vec())
            } else {
                None
            }
        });
        // ApplicationThread owns the detection-bit query. The original notification does
        // not recheck it, and reads the current penalty policy without a Native init gate.
        let snapshot = lock_vm_state().snapshot.clone();
        let force_death = snapshot.policy.mask & PENALTY_DEATH_ON_CLEARTEXT_NETWORK != 0;
        report_vm_violation(
            snapshot,
            NativeStrictModeVmViolationKind::CleartextNetwork {
                uid,
                destination_address,
                first_packet,
            },
            None,
            force_death,
            None,
        )
    }

    pub fn note_untagged_socket() -> Result<(), NativeStrictModeVmError> {
        note_vm_violation(NativeStrictModeVmViolationKind::UntaggedSocket, None, false)
    }

    pub fn note_implicit_direct_boot() -> Result<(), NativeStrictModeVmError> {
        // onImplicitDirectBoot directly calls onVmPolicyViolation. A caller's earlier query
        // must not become a second detection check or a policy-initialization gate here.
        // Clone under the original owner lock, then release it before stack/penalty callbacks.
        let snapshot = lock_vm_state().snapshot.clone();
        report_vm_violation(
            snapshot,
            NativeStrictModeVmViolationKind::ImplicitDirectBoot,
            None,
            false,
            None,
        )
    }

    pub fn note_incorrect_context_use(
        detail: impl Into<String>,
        origin_stack: NativeStrictModeStackTrace,
    ) -> Result<(), NativeStrictModeVmError> {
        note_vm_violation(
            NativeStrictModeVmViolationKind::IncorrectContextUse {
                detail: detail.into(),
                cause: None,
            },
            Some(origin_stack),
            false,
        )
    }

    /// Original onIncorrectContextUsed: unconditionally reports the supplied
    /// original cause using current VM penalties. It does not recheck detection,
    /// recapture the cause, print an extra Log.e or synthesize a replacement IAE.
    pub fn on_incorrect_context_used(message: &str, cause: binder::LocalException)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let (origin, cause) = super::OriginalThrowable::from_local_cause(cause)?;
        report_incorrect_context_use(message.to_owned(), origin, cause)
            .map_err(NativeStrictModeVmError::into_context_callback_failure)
    }

    pub fn note_unsafe_intent_launch(
        intent: Arc<crate::native_intent::Intent>,
        authoritative_detail: impl Into<String>,
    ) -> Result<(), NativeStrictModeVmError> {
        // onUnsafeIntentLaunch itself is unconditional; its actual callers gate detection.
        report_vm_violation(
            vm_snapshot(),
            NativeStrictModeVmViolationKind::UnsafeIntentLaunch {
                detail: authoritative_detail.into(),
            },
            None,
            false,
            Some(NativeStrictModeUnsafeIntent(intent)),
        )
    }

    pub fn note_path_access(path: impl Into<String>) -> Result<(), NativeStrictModeVmError> {
        let path = path.into();
        if !Self::vm_detection_enabled(DETECT_VM_CREDENTIAL_PROTECTED_WHILE_LOCKED)? {
            return Ok(());
        }
        let user_id = if path.starts_with("/data/user/")
            || path.starts_with("/data/media/")
            || path.starts_with("/data/system_ce/")
            || path.starts_with("/data/misc_ce/")
            || path.starts_with("/data/vendor_ce/")
            || path.starts_with("/storage/emulated/")
        {
            let Some(second) = path[1..].find('/').map(|index| index + 1) else {
                return Ok(());
            };
            let Some(third) = path[second + 1..]
                .find('/')
                .map(|index| index + second + 1)
            else {
                return Ok(());
            };
            let Some(fourth) = path[third + 1..]
                .find('/')
                .map(|index| index + third + 1)
            else {
                return Ok(());
            };
            let Ok(user_id) = path[third + 1..fourth].parse::<i32>() else {
                return Ok(());
            };
            user_id
        } else if path.starts_with("/data/data/") {
            0
        } else {
            return Ok(());
        };
        let cached_unlocked = lock_vm_state().current_user_key_unlocked;
        let current_user = i64::from(user_id) == i64::from(unsafe { libc::getuid() } / 100_000);
        if current_user && cached_unlocked {
            return Ok(());
        }
        if super::storage_query::is_user_key_unlocked(user_id)? {
            if current_user {
                lock_vm_state().current_user_key_unlocked = true;
            }
            return Ok(());
        }
        note_vm_violation(
            NativeStrictModeVmViolationKind::CredentialProtectedWhileLocked { path, user_id },
            None,
            false,
        )
    }
}
