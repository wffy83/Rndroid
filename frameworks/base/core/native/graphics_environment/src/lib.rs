// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/GraphicsEnvironment.java
//   Copyright 2016 The Android Open Source Project
// frameworks/base/core/jni/android_os_GraphicsEnvironment.cpp
//   Copyright 2016 The Android Open Source Project

//! Original GraphicsEnvironment.showAngleInUseDialogBox gate on its actual Context.
//! ANGLE setup/broadcast/Toast remains explicit when the original setting selects that branch.
use native_application_abi::ContentResolver;
use crate::native_content_settings_client::{NativeAppContextSettingsClient, RequiredIntError};
use native_handler_runtime::CallbackFailure;

extern "C" {
    fn native_graphics_environment_hint_activity_launch();
}

/// Original GraphicsEnvironment.hintActivityLaunch, using the mature libgraphicsenv
/// singleton and its original statistics lock, one-shot flag and native work thread.
pub fn hint_activity_launch() {
    unsafe { native_graphics_environment_hint_activity_launch(); }
}

/// Same Activity Context used by the original GraphicsEnvironment entry, not a reverse port.
pub trait AngleContext {
    /// Evaluated outside the original SettingNotFound/Security catch.
    fn package_name(&self) -> Result<String, CallbackFailure>;
    /// The actual Context.getContentResolver; transfers one original resolver lease.
    fn content_resolver(&self) -> Result<ContentResolver, CallbackFailure>;
    /// Original resolver Context user, not a process UID or hard-coded system user.
    fn user_id(&self) -> Result<i32, CallbackFailure>;
}

#[derive(Debug)]
struct AngleSetupUnfinished { package_name: String }
impl std::fmt::Display for AngleSetupUnfinished {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "GraphicsEnvironment.setupAndUseAngle/ordered broadcast/Toast is unpaired for {}",
            self.package_name)
    }
}
impl std::error::Error for AngleSetupUnfinished {}

fn is_security(failure: &CallbackFailure) -> bool {
    let status = native_binder_failure_sdk::callback_failure_with_status(failure.clone(),
        binder::Status::from(binder::StatusCode::UNKNOWN_ERROR));
    native_binder_failure_sdk::parcel_catch_membership(&status)
        == Some(native_binder_failure_sdk::CatchMembership::Security)
}

/// Original unconditional performStart suffix. Missing/invalid settings or a genuine Security
/// exception produce the original false gate; other failures keep their same original object.
/// A selected true branch is not mapped to false or to a successful no-op.
pub fn show_angle_in_use_dialog_box(context: &dyn AngleContext) -> Result<(), CallbackFailure> {
    let package_name = context.package_name()?;
    let show = (|| {
        let resolver = context.content_resolver()?;
        // Adopt immediately so any subsequent getUserId failure releases this owned lease.
        let resolver = unsafe { native_content_resolver_sdk::ContentResolverClient::from_owned(resolver) };
        let user_id = context.user_id()?;
        let settings = NativeAppContextSettingsClient::from_resolver_client(resolver, user_id)
            .map_err(|error| error.into_callback_failure())?;
        match settings.global_int_required("show_angle_in_use_dialog_box") {
            Ok(value) => Ok(value == 1),
            Err(RequiredIntError::SettingNotFound(_original)) => Ok(false),
            Err(RequiredIntError::Provider(original)) => Err(original.into_callback_failure()),
        }
    })();
    let show = match show {
        Ok(show) => show,
        Err(original) if is_security(&original) => false,
        Err(original) => return Err(original),
    };
    if !show { return Ok(()); }
    Err(CallbackFailure::new(AngleSetupUnfinished { package_name }))
}
