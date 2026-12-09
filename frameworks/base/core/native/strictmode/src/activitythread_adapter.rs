// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/StrictMode.java
// Copyright (C) 2010 The Android Open Source Project

//! ActivityThread-only adapters for Native StrictMode initialization and bind-time providers.
//!
//! A launched app composes [`NativeStrictModeActivityThreadInitializer`] from real process
//! authorities and installs it in ActivityThread's existing runtime-initializer seam. Provider
//! composition uses [`NativeStrictModeContentProviderStartupPolicy`] in the existing startup seam.
//! Neither adapter retains duplicate policy, Handler, timing batch, or Binder state; those remain
//! in `libnative_strictmode_runtime`.

#![allow(missing_docs)]

use crate::native_activity_thread_runtime::{
    BindApplicationData, NativeActivityThreadRuntimeInitializer,
    NativeContentProviderStartupPolicy, NativeContentProviderStartupPolicyLease,
};
use native_compatibility_client::is_change_enabled;
use crate::native_strictmode_runtime::{
    NativeStrictMode, NativeStrictModeAppBindFacts, NativeStrictModeBuildVariant,
    NativeStrictModeDiskAccessLease, NativeStrictModePenaltySink, NativeStrictModeVmPenaltySink,
    NativeStrictModeVmPolicyConfiguration,
};
use std::sync::{Arc, Mutex, MutexGuard};

const DETECT_EXPLICIT_GC_CHANGE_ID: i64 = 3_400_644;
const BUILD_TYPE_PROPERTY: &str = "ro.build.type";
const DISABLE_PROPERTY: &str = "persist.sys.strictmode.disable";
const VISUAL_PROPERTY: &str = "persist.sys.strictmode.visual";
const CLEARTEXT_PROPERTY: &str = "persist.sys.strictmode.clear";

/// Bind-time values read from API-34 `Build` and the three StrictMode system properties.
///
/// There is intentionally no `Default`: the app-process composition must obtain these values from
/// its real Build/property owner at the same bind boundary where Java read them.
pub struct NativeStrictModeBuildProperties {
    build_variant: NativeStrictModeBuildVariant,
    disable_property: bool,
    visual_property: bool,
    cleartext_property: bool,
}

impl NativeStrictModeBuildProperties {
    pub fn new(
        build_variant: NativeStrictModeBuildVariant,
        disable_property: bool,
        visual_property: bool,
        cleartext_property: bool,
    ) -> Self {
        Self {
            build_variant,
            disable_property,
            visual_property,
            cleartext_property,
        }
    }
}

/// Live Build/SystemProperties source at API-34's two distinct initialization calls.
///
/// `Build.TYPE` is immutable in a real product, while the `persist.sys.strictmode.*` values are
/// read at each original Java call site. Keeping two methods prevents the thread-default read from
/// prematurely freezing the later VM-default property generation.
pub trait NativeStrictModeBuildPropertySource: Send + Sync + 'static {
    fn capture_for_thread_defaults(&self) -> Result<NativeStrictModeBuildProperties, String>;
    fn capture_for_vm_defaults(&self) -> Result<NativeStrictModeBuildProperties, String>;
}

/// Production projection of API-34 `Build.TYPE` and StrictMode's live system properties.
pub struct NativeStrictModeSystemBuildPropertySource;

impl NativeStrictModeSystemBuildPropertySource {
    pub const fn new() -> Self {
        Self
    }

    fn build_variant() -> Result<NativeStrictModeBuildVariant, String> {
        let build_type = rustutils::system_properties::read(BUILD_TYPE_PROPERTY)
            .map_err(|error| format!("reading {BUILD_TYPE_PROPERTY} failed: {error}"))?;
        Ok(match build_type.as_deref() {
            Some("user") => NativeStrictModeBuildVariant::User,
            Some("userdebug") => NativeStrictModeBuildVariant::Userdebug,
            Some("eng") => NativeStrictModeBuildVariant::Eng,
            // `Build.IS_USER`, `IS_USERDEBUG`, and `IS_ENG` are all false for absent or
            // unrecognized Build.TYPE; retain that exact default behavior.
            _ => NativeStrictModeBuildVariant::Other,
        })
    }

    fn read_bool(name: &str) -> Result<bool, String> {
        rustutils::system_properties::read_bool(name, false)
            .map_err(|error| format!("reading {name} failed: {error}"))
    }
}

impl Default for NativeStrictModeSystemBuildPropertySource {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeStrictModeBuildPropertySource for NativeStrictModeSystemBuildPropertySource {
    fn capture_for_thread_defaults(&self) -> Result<NativeStrictModeBuildProperties, String> {
        Ok(NativeStrictModeBuildProperties::new(
            Self::build_variant()?,
            Self::read_bool(DISABLE_PROPERTY)?,
            Self::read_bool(VISUAL_PROPERTY)?,
            false,
        ))
    }

    fn capture_for_vm_defaults(&self) -> Result<NativeStrictModeBuildProperties, String> {
        Ok(NativeStrictModeBuildProperties::new(
            Self::build_variant()?,
            Self::read_bool(DISABLE_PROPERTY)?,
            false,
            Self::read_bool(CLEARTEXT_PROPERTY)?,
        ))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct StrictModeBindIdentity {
    process_name: String,
    package_name: String,
    uid: u32,
    user_id: u32,
    target_sdk_version: i32,
    is_system_app: bool,
    is_debuggable: bool,
    disabled_compat_changes: Vec<i64>,
}

impl StrictModeBindIdentity {
    fn from_bind(data: &BindApplicationData) -> Self {
        Self {
            process_name: data.process_name.clone(),
            package_name: data.package_name.clone(),
            uid: data.uid,
            user_id: data.user_id,
            target_sdk_version: data.target_sdk_version,
            is_system_app: data.is_system_app,
            is_debuggable: data.is_debuggable,
            disabled_compat_changes: data.disabled_compat_changes.clone(),
        }
    }
}

enum ActivityThreadStrictModePhase {
    Created,
    InitializingThreadDefaults,
    ThreadDefaultsInstalled { bind: StrictModeBindIdentity },
    InitializingVmDefaults,
    Complete,
    Failed(String),
}

impl ActivityThreadStrictModePhase {
    fn name(&self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::InitializingThreadDefaults => "initializing-thread-defaults",
            Self::ThreadDefaultsInstalled { .. } => "thread-defaults-installed",
            Self::InitializingVmDefaults => "initializing-vm-defaults",
            Self::Complete => "complete",
            Self::Failed(_) => "failed",
        }
    }
}

struct ActivityThreadStrictModeState {
    phase: ActivityThreadStrictModePhase,
}

fn lock_state(
    state: &Mutex<ActivityThreadStrictModeState>,
) -> MutexGuard<'_, ActivityThreadStrictModeState> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Complete, explicitly composed StrictMode implementation of ActivityThread's runtime seam.
///
/// Construction retains only real owner routes. It does not attach a Handler, register Binder or
/// VM callbacks, install a policy, query properties, create an executor, or start a thread. A
/// launched ActivityThread invokes it in API-34 order. `systemMain` continues to pass no
/// initializer and therefore cannot accidentally use application defaults.
pub struct NativeStrictModeActivityThreadInitializer {
    build_property_source: Arc<dyn NativeStrictModeBuildPropertySource>,
    thread_penalty_sink: Arc<dyn NativeStrictModePenaltySink>,
    vm_penalty_sink: Arc<dyn NativeStrictModeVmPenaltySink>,
    state: Mutex<ActivityThreadStrictModeState>,
}

impl NativeStrictModeActivityThreadInitializer {
    pub fn new(
        build_property_source: Arc<dyn NativeStrictModeBuildPropertySource>,
        thread_penalty_sink: Arc<dyn NativeStrictModePenaltySink>,
        vm_penalty_sink: Arc<dyn NativeStrictModeVmPenaltySink>,
    ) -> Self {
        Self {
            build_property_source,
            thread_penalty_sink,
            vm_penalty_sink,
            state: Mutex::new(ActivityThreadStrictModeState {
                phase: ActivityThreadStrictModePhase::Created,
            }),
        }
    }

    fn enter_phase(
        &self,
        operation: &'static str,
        expected: fn(&ActivityThreadStrictModePhase) -> bool,
        next: ActivityThreadStrictModePhase,
    ) -> Result<(), String> {
        let mut state = lock_state(&self.state);
        if expected(&state.phase) {
            state.phase = next;
            return Ok(());
        }
        let message = match &state.phase {
            ActivityThreadStrictModePhase::Failed(previous) => {
                format!("{operation} after StrictMode initialization failed: {previous}")
            }
            phase => format!(
                "{operation} is invalid during StrictMode phase {}",
                phase.name()
            ),
        };
        state.phase = ActivityThreadStrictModePhase::Failed(message.clone());
        Err(message)
    }

    fn fail(&self, operation: &'static str, detail: impl Into<String>) -> String {
        let message = format!("{operation} failed: {}", detail.into());
        let mut state = lock_state(&self.state);
        if !matches!(state.phase, ActivityThreadStrictModePhase::Failed(_)) {
            state.phase = ActivityThreadStrictModePhase::Failed(message.clone());
        }
        message
    }

    fn complete_simple_phase(
        &self,
        operation: &'static str,
        expected: fn(&ActivityThreadStrictModePhase) -> bool,
        next: ActivityThreadStrictModePhase,
    ) -> Result<(), String> {
        let mut state = lock_state(&self.state);
        if expected(&state.phase) {
            state.phase = next;
            Ok(())
        } else {
            let message = format!(
                "{operation} completion observed StrictMode phase {}",
                state.phase.name()
            );
            state.phase = ActivityThreadStrictModePhase::Failed(message.clone());
            Err(message)
        }
    }

    fn begin_vm_defaults(&self, data: &BindApplicationData) -> Result<(), String> {
        let actual = StrictModeBindIdentity::from_bind(data);
        let mut state = lock_state(&self.state);
        let result = match &state.phase {
            ActivityThreadStrictModePhase::ThreadDefaultsInstalled { bind } if bind == &actual => {
                Ok(())
            }
            ActivityThreadStrictModePhase::ThreadDefaultsInstalled { bind, .. } => Err(format!(
                "initVmDefaults bind facts {actual:?} do not match initThreadDefaults facts {bind:?}"
            )),
            ActivityThreadStrictModePhase::Failed(previous) => Err(format!(
                "initVmDefaults after StrictMode initialization failed: {previous}"
            )),
            phase => Err(format!(
                "initVmDefaults is invalid during StrictMode phase {}",
                phase.name()
            )),
        };
        match result {
            Ok(()) => {
                state.phase = ActivityThreadStrictModePhase::InitializingVmDefaults;
                Ok(())
            }
            Err(message) => {
                state.phase = ActivityThreadStrictModePhase::Failed(message.clone());
                Err(message)
            }
        }
    }
}

impl NativeActivityThreadRuntimeInitializer for NativeStrictModeActivityThreadInitializer {
    fn init_thread_defaults(&self, data: &BindApplicationData) -> Result<(), String> {
        self.enter_phase(
            "initThreadDefaults",
            |phase| matches!(phase, ActivityThreadStrictModePhase::Created),
            ActivityThreadStrictModePhase::InitializingThreadDefaults,
        )?;
        let properties = self
            .build_property_source
            .capture_for_thread_defaults()
            .map_err(|error| self.fail("initThreadDefaults Build properties", error))?;
        // ActivityThread installed AppCompatCallbacks immediately before entering this adapter.
        // Reusing the process client preserves API-34's enabled/disabled result and one-time stats
        // report instead of locally interpreting the disabled-change vector.
        let explicit_gc_change_enabled = is_change_enabled(DETECT_EXPLICIT_GC_CHANGE_ID);
        let facts = NativeStrictModeAppBindFacts::new(
            data.package_name.clone(),
            data.uid,
            data.user_id,
            data.target_sdk_version,
            data.is_system_app,
            data.is_debuggable,
            properties.build_variant,
            properties.disable_property,
            properties.visual_property,
            properties.cleartext_property,
            explicit_gc_change_enabled,
        )
        .map_err(|error| self.fail("initThreadDefaults bind facts", error.to_string()))?;
        let defaults = NativeStrictMode::compute_app_default_policies(facts)
            .map_err(|error| self.fail("initThreadDefaults computation", error.to_string()))?;

        // Original initThreadDefaults precedes initVmDefaults. Service lookups and Process UID
        // reads remain in StrictMode, not host-injected runtime/identity registration.
        let thread_configuration = NativeStrictMode::app_default_thread_configuration(
            &defaults,
            Arc::clone(&self.thread_penalty_sink),
        );
        NativeStrictMode::install_current_thread_policy(thread_configuration).map_err(|error| {
            self.fail("initThreadDefaults policy installation", error.to_string())
        })?;

        let mut state = lock_state(&self.state);
        if !matches!(
            state.phase,
            ActivityThreadStrictModePhase::InitializingThreadDefaults
        ) {
            let message = format!(
                "initThreadDefaults completion observed StrictMode phase {}",
                state.phase.name()
            );
            state.phase = ActivityThreadStrictModePhase::Failed(message.clone());
            return Err(message);
        }
        state.phase = ActivityThreadStrictModePhase::ThreadDefaultsInstalled {
            bind: StrictModeBindIdentity::from_bind(data),
        };
        Ok(())
    }

    fn init_vm_defaults(&self, data: &BindApplicationData) -> Result<(), String> {
        self.begin_vm_defaults(data)?;
        let properties = self
            .build_property_source
            .capture_for_vm_defaults()
            .map_err(|error| self.fail("initVmDefaults Build properties", error))?;
        let facts = NativeStrictModeAppBindFacts::new(
            data.package_name.clone(),
            data.uid,
            data.user_id,
            data.target_sdk_version,
            data.is_system_app,
            data.is_debuggable,
            properties.build_variant,
            properties.disable_property,
            properties.visual_property,
            properties.cleartext_property,
            false,
        )
        .map_err(|error| self.fail("initVmDefaults bind facts", error.to_string()))?;
        let defaults = NativeStrictMode::compute_app_default_policies(facts)
            .map_err(|error| self.fail("initVmDefaults computation", error.to_string()))?;
        let vm_configuration = NativeStrictModeVmPolicyConfiguration::with_dropbox_route(
            defaults.vm_policy(),
            Arc::clone(&self.vm_penalty_sink),
        );
        NativeStrictMode::install_process_vm_policy(vm_configuration)
            .map_err(|error| self.fail("initVmDefaults policy installation", error.to_string()))?;
        self.complete_simple_phase(
            "initVmDefaults",
            |phase| matches!(phase, ActivityThreadStrictModePhase::InitializingVmDefaults),
            ActivityThreadStrictModePhase::Complete,
        )
    }
}

/// Production ActivityThread adapter for API-34's bind-time provider/application disk-I/O lease.
///
/// It holds no policy of its own. The process main thread must first install the real StrictMode
/// defaults through [`NativeStrictMode::install_current_thread_policy`].
pub struct NativeStrictModeContentProviderStartupPolicy;

impl NativeStrictModeContentProviderStartupPolicy {
    pub fn new() -> Self {
        Self
    }
}

impl Default for NativeStrictModeContentProviderStartupPolicy {
    /// Creates only the stateless adapter; it does not install a permissive thread policy.
    fn default() -> Self {
        Self::new()
    }
}

struct NativeContentProviderStartupLease {
    target_sdk_version: i32,
    disk_access: Option<NativeStrictModeDiskAccessLease>,
}

impl NativeContentProviderStartupPolicyLease for NativeContentProviderStartupLease {
    fn finish(mut self: Box<Self>) -> Result<(), String> {
        let disk_access = self.disk_access.take().ok_or_else(|| {
            "ContentProvider StrictMode startup lease was already finished".to_owned()
        })?;
        disk_access
            .finish_content_provider_startup(self.target_sdk_version)
            .map_err(|error| error.to_string())
    }
}

impl NativeContentProviderStartupPolicy for NativeStrictModeContentProviderStartupPolicy {
    fn allow_bind_time_disk_writes(
        &self,
        target_sdk_version: i32,
    ) -> Result<Box<dyn NativeContentProviderStartupPolicyLease>, String> {
        if target_sdk_version < 0 {
            return Err(
                "ContentProvider StrictMode startup received a negative target SDK".to_owned(),
            );
        }
        let disk_access =
            NativeStrictMode::allow_thread_disk_writes().map_err(|error| error.to_string())?;
        Ok(Box::new(NativeContentProviderStartupLease {
            target_sdk_version,
            disk_access: Some(disk_access),
        }))
    }
}
