// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityThread's direct RuntimeInit managed-crash consumer input.
//!
//! app_process already depends on ActivityThread, so ActivityThread must not import the
//! app_process-only wrapper back and form a Rust/Soong dependency cycle. Both owners instead
//! consume RuntimeInit's one original process-local client directly. This input has no state of
//! its own: RuntimeInit retains the application Binder and re-entrancy transition;
//! Framework ActivityManager retains its original shared service Singleton.

use super::native_image::NativeAppImageParcelableCrashInfo;
use binder::SpIBinder;
use crate::native_runtimeinit_managed_crash::{
    runtime_init_managed_crash, RuntimeInitManagedCrashRuntime, RuntimeInitUncaughtCrash,
    RuntimeInitParcelableCrashInfo, RuntimeInitParcelableCrashInfoError,
};

/// ActivityThread's validated ingress for a RuntimeInit `ParcelableCrashInfo`.
///
/// RuntimeInit owns construction and validation of the API-34 `ParcelableCrashInfo(Throwable)`
/// projection. ActivityThread carries only its validated result to the existing fatal ingress;
/// it never derives a substitute from a lifecycle error string, a `scheduleCrash` type ID, or
/// opaque extras.
#[derive(Debug)]
pub(crate) struct NativeActivityThreadExactCrash {
    crash_info: RuntimeInitParcelableCrashInfo,
}

impl NativeActivityThreadExactCrash {
    /// Obtains RuntimeInit's complete, validated API-34 raw UTF-16 crash projection.
    ///
    /// This consumes only the app-image V2 decoder's complete carrier. That decoder already
    /// enforces API-34 required/nullability rules, raw UTF-16 preservation, and null crashTag;
    /// string/opaque lifecycle failures cannot call this ingress. RuntimeInit receives the
    /// same exact nine-field payload in its original Parcel order.
    pub(crate) fn from_native_app_image_exact_crash(
        crash: NativeAppImageParcelableCrashInfo,
    ) -> Result<Self, RuntimeInitParcelableCrashInfoError> {
        RuntimeInitParcelableCrashInfo::from_raw_utf16(
            Some(crash.exception_handler_class_name),
            Some(crash.exception_class_name),
            crash.exception_message,
            crash.throw_file_name,
            Some(crash.throw_class_name),
            Some(crash.throw_method_name),
            crash.throw_line_number,
            Some(crash.stack_trace),
            None,
        )
        .map(|crash_info| Self { crash_info })
    }

    pub(crate) fn into_crash_info(self) -> RuntimeInitParcelableCrashInfo {
        self.crash_info
    }
}

/// Typed RuntimeInit input retained by the process's native ActivityThread.
///
/// For launched applications the ActivityThread owner installs its actual just-created
/// ApplicationThread Binder before `attachApplication`; system attach deliberately does not.
/// The
/// app-image exact ingress may then pass RuntimeInit's constructor-produced projection through
/// [`Self::begin_uncaught_crash`]. It never creates a Binder, derives a crash payload, clears
/// Binder identity, starts a handler, or changes the existing kill/exit behavior.
/// The V2 app-image lifecycle adapter may call it only after decoding a complete raw UTF-16
/// projection. Images whose component runtimes expose only `String`, opaque errors, or a panic
/// marker remain intentionally fail-closed until their own original owner supplies that exact
/// projection.
#[derive(Clone, Copy)]
pub(crate) struct NativeActivityThreadManagedCrashInput {
    runtime: &'static RuntimeInitManagedCrashRuntime,
}

impl NativeActivityThreadManagedCrashInput {
    pub(crate) fn log_captured_crash(&self, trace: &[u16]) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.runtime.log_captured_crash(trace)
    }

    pub(crate) fn stop_current_profiling(&self) {
        self.runtime.stop_current_profiling();
    }

    pub(crate) fn log_reporting_failure(&self, failure: &dyn std::fmt::Display) {
        self.runtime.log_reporting_failure(failure);
    }

    pub(crate) fn for_process() -> Self {
        Self {
            runtime: runtime_init_managed_crash(),
        }
    }

    /// Installs RuntimeInit's `mApplicationObject` from this ActivityThread's real Binder.
    ///
    /// The caller must invoke this exactly after constructing the local ApplicationThread Binder
    /// and before `attachApplication`; RuntimeInit itself preserves replacement/reference-release
    /// semantics if Android ever recreates the thread in this process.
    pub(crate) fn install_application_thread(&self, application_thread: SpIBinder) {
        self.runtime
            .set_application_object(Some(application_thread));
    }

    /// Enters the original kill handler after logging but before stopProfiling.
    /// None still requires the caller's unconditional kill/exit finally.
    pub(crate) fn begin_uncaught_crash(&self) -> Option<RuntimeInitUncaughtCrash<'static>> {
        self.runtime.begin_uncaught_crash()
    }
}
