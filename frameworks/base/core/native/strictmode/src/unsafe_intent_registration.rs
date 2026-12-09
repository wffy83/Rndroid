// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! StrictMode.registerIntentMatchingRestrictionCallback's original AMS request/catch boundary.
//! Uses Framework's original shared Singleton; no extra cache, Handler or process registry.
use binder::{BinderFeatures, ExceptionCode, Interface, Status, StatusCode};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent;
use native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::INativeUnsafeIntentStrictModeCallback::{BnNativeUnsafeIntentStrictModeCallback, INativeUnsafeIntentStrictModeCallback};
use super::{NativeStrictMode, DETECT_VM_UNSAFE_INTENT_LAUNCH};

struct UnsafeIntentStrictModeCallback;
impl Interface for UnsafeIntentStrictModeCallback {}
impl INativeUnsafeIntentStrictModeCallback for UnsafeIntentStrictModeCallback {
    fn onImplicitIntentMatchedInternalComponent(&self, intent: &NativeIntent) -> binder::Result<()> {
        // Original oneway callback runs on the receiving Binder thread, not the app main Handler.
        if NativeStrictMode::current_vm_policy().mask() & DETECT_VM_UNSAFE_INTENT_LAUNCH == 0 {
            return Ok(());
        }
        let intent = crate::native_application_thread_client::intent_from_aidl(intent)
            .map_err(|error| Status::new_exception_str(ExceptionCode::BAD_PARCELABLE, Some(&error)))?;
        let message = format!("Launch of unsafe implicit intent: {intent}");
        NativeStrictMode::note_unsafe_intent_launch(std::sync::Arc::new(intent), message)
            .map_err(|error| Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(&error.to_string())))
    }
}

pub(super) fn register_unsafe_intent_callback() -> binder::Result<()> {
    let register = || {
        let manager = crate::native_activity_manager_framework_client::get_component_service()?;
        // A new Stub on every setVmPolicy, including repeated policies, as in AOSP.
        let callback = BnNativeUnsafeIntentStrictModeCallback::new_binder(
            UnsafeIntentStrictModeCallback, BinderFeatures::default());
        manager.registerStrictModeCallback(&callback)
    };
    match register() {
        Ok(()) => Ok(()),
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
            // Original DeadObjectException is silent; other checked RemoteException failures
            // are logged and swallowed. Security/runtime service exceptions still propagate.
            if error.transaction_error() != StatusCode::DEAD_OBJECT {
                crate::native_log_output::error(crate::native_log_output::MAIN, "StrictMode",
                    &format!("RemoteException handling StrictMode violation: {error}"));
            }
            Ok(())
        }
        Err(error) => Err(error),
    }
}
