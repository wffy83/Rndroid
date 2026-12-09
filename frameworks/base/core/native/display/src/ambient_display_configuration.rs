// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.hardware.display.AmbientDisplayConfiguration's admitted constructor/read path.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use crate::native_context_impl::NativeApplicationContext;
use native_system_resources_client::ResourceReadError;
use crate::native_content_settings_client::NativeSettingsIntClient;
use native_handler_runtime::CallbackFailure;
use native_context_sdk::{Context, Error as ContextError};
use std::{ffi::c_void, sync::Arc};

// This Context entry currently returns only a Native diagnostic String. Retain that
// payload without inferring an Android exception class or manufacturing a cause chain.
#[derive(Debug)]
struct StringArrayReadDiagnostic(String);

impl std::fmt::Display for StringArrayReadDiagnostic {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for StringArrayReadDiagnostic {}

mod r {
    include!(concat!(env!("OUT_DIR"), "/ambient_display_configuration_resource_ids.rs"));
}

/// One configuration object retains its original Context, including its live Resources binding.
pub struct AmbientDisplayConfiguration {
    context: NativeApplicationContext,
    // Original constructor defaults for the later per-user Settings consumers. These
    // are not product constants and are not a replacement for those Settings reads.
    always_on_by_default: bool,
    pickup_gesture_enabled_by_default: bool,
}

impl AmbientDisplayConfiguration {
    /// Read both defaults in the original order; propagate resource failures, not false.
    pub fn new(context: NativeApplicationContext) -> Result<Self, ResourceReadError> {
        let always_on = context.context_boolean_classified(r::CONFIG_DOZEALWAYSONENABLED)?;
        let pickup = context.context_boolean_classified(r::CONFIG_DOZEPICKUPGESTUREENABLED)?;
        Ok(Self { context, always_on_by_default: always_on,
            pickup_gesture_enabled_by_default: pickup })
    }

    /// The component is read live, rather than included in the constructor defaults.
    pub fn ambient_display_component(&self) -> Result<String, ResourceReadError> {
        self.context.context_string_classified(r::CONFIG_DOZECOMPONENT)
    }

    /// Original TextUtils.isEmpty check; whitespace is not treated as an empty component.
    pub fn ambient_display_available(&self) -> Result<bool, ResourceReadError> {
        Ok(!self.ambient_display_component()?.is_empty())
    }

    /// Original enabled(user) OR chain. Do not hoist availability or component reads: each
    /// preceding Settings read and each short circuit remains observable at its original point.
    pub fn enabled(&self, user: i32, settings: &NativeSettingsIntClient)
        -> Result<bool, CallbackFailure> {
        if settings.secure_for_user("doze_enabled", 1, user)? != 0
            && self.context.context_boolean_classified(r::CONFIG_PULSEONNOTIFICATIONSAVAILABLE)
                .map_err(CallbackFailure::new)?
            && self.ambient_display_available().map_err(CallbackFailure::new)? {
            return Ok(true);
        }
        if !self.context.context_string_classified(r::CONFIG_DOZELONGPRESSSENSORTYPE)
            .map_err(CallbackFailure::new)?.is_empty()
            && settings.secure_for_user("doze_pulse_on_long_press", 0, user)? != 0 {
            return Ok(true);
        }
        if self.always_on_enabled(user, settings)? { return Ok(true); }
        if settings.secure_for_user("doze_wake_lock_screen_gesture", 1, user)? != 0
            && self.context.context_boolean_classified(r::CONFIG_DOZEWAKELOCKSCREENSENSORAVAILABLE)
                .map_err(CallbackFailure::new)? {
            return Ok(true);
        }
        if settings.secure_for_user("doze_wake_display_gesture", 1, user)? != 0
            && self.context.context_boolean_classified(r::CONFIG_DOZEWAKELOCKSCREENSENSORAVAILABLE)
                .map_err(CallbackFailure::new)? {
            return Ok(true);
        }
        if self.pickup_enabled(user, settings)? { return Ok(true); }
        if settings.secure_for_user("doze_tap_screen_gesture", 1, user)? != 0 {
            let mapping = self.context.system_context_string_array(r::CONFIG_DOZETAPSENSORPOSTUREMAPPING)
                .map_err(|error| CallbackFailure::new(StringArrayReadDiagnostic(error)))?;
            let available = if mapping.is_empty() {
                !self.context.context_string_classified(r::CONFIG_DOZETAPSENSORTYPE)
                    .map_err(CallbackFailure::new)?.is_empty()
            } else {
                mapping.iter().any(|value| value.as_ref().map_or(false, |value| !value.is_empty()))
            };
            if available { return Ok(true); }
        }
        if settings.secure_for_user("doze_double_tap_gesture", 1, user)? != 0
            && !self.context.context_string_classified(r::CONFIG_DOZEDOUBLETAPSENSORTYPE)
                .map_err(CallbackFailure::new)?.is_empty() {
            return Ok(true);
        }
        if settings.secure_for_user("doze_quick_pickup_gesture", 1, user)? != 0
            && !self.context.context_string_classified(r::CONFIG_QUICKPICKUPSENSORTYPE)
                .map_err(CallbackFailure::new)?.is_empty()
            && self.pickup_enabled(user, settings)?
            && !self.always_on_enabled(user, settings)? {
            return Ok(true);
        }
        Ok(!self.context.context_string_classified(r::CONFIG_DOZEUDFPSLONGPRESSSENSORTYPE)
            .map_err(CallbackFailure::new)?.is_empty()
            && settings.secure_for_user("screen_off_udfps_enabled", 0, user)? != 0)
    }

    fn pickup_enabled(&self, user: i32, settings: &NativeSettingsIntClient)
        -> Result<bool, CallbackFailure> {
        Ok(settings.secure_for_user("doze_pulse_on_pick_up",
            i32::from(self.pickup_gesture_enabled_by_default), user)? != 0
            && self.context.context_boolean_classified(r::CONFIG_DOZEPULSEPICKUP)
                .map_err(CallbackFailure::new)?)
    }

    /// Original Settings→availability→inversion order, preserving each short circuit.
    /// The handle is the caller Context's existing resolver, not a Power-owned settings copy.
    pub fn always_on_enabled(&self, user: i32, settings: &NativeSettingsIntClient)
        -> Result<bool, CallbackFailure> {
        self.always_on_enabled_with(|name, default| settings.secure_for_user(name, default, user))
    }

    fn always_on_enabled_with(&self, read_secure: impl Fn(&str, i32) -> Result<i32, CallbackFailure>)
        -> Result<bool, CallbackFailure> {
        if read_secure("doze_always_on", i32::from(self.always_on_by_default))? == 0 {
            return Ok(false);
        }
        let debugging = native_system_properties::get_boolean("debug.doze.aod", false)
            .map_err(CallbackFailure::new)?
            && crate::native_runtime_abi::boot_runtime_abi_facts().map_err(CallbackFailure::new)?.is_debuggable();
        if !(debugging || self.context.context_boolean_classified(r::CONFIG_DOZEALWAYSONDISPLAYAVAILABLE)
            .map_err(CallbackFailure::new)?) || !self.ambient_display_available().map_err(CallbackFailure::new)? {
            return Ok(false);
        }
        Ok(read_secure("accessibility_display_inversion_enabled", 0)? == 0)
    }
}

fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: C:android.hardware.display.AmbientDisplayConfiguration#<init>(android.content.Context)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::<AmbientDisplayConfiguration>::increment_strong_count(data.cast());
}

// API: C:android.hardware.display.AmbientDisplayConfiguration#<init>(android.content.Context)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<AmbientDisplayConfiguration>()));
}

/// Runs the original constructor and returns a lease of its existing Framework owner.
/// # Safety
/// Context is the actual ContextImpl loan, and output is uninitialized writable storage.
// API: C:android.hardware.display.AmbientDisplayConfiguration#<init>(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_ambient_display_configuration_sdk_new(context: *const c_void,
    output: *mut native_application_abi::Reference) -> *mut c_void {
    complete((|| {
        let context = context.cast::<NativeApplicationContext>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let config = Arc::new(AmbientDisplayConfiguration::new(context.clone())
            .map_err(CallbackFailure::new)?);
        output.write(unsafe { native_application_abi::Reference::from_raw_parts(
            Arc::into_raw(config).cast(), retain, release,
        ) });
        Ok(())
    })())
}

/// Uses the same Context's resolver and the Framework decision used by system_server.
/// # Safety
/// Owner is a live AmbientDisplayConfiguration and output is writable.
// API: M:android.hardware.display.AmbientDisplayConfiguration#alwaysOnEnabled(int)
#[no_mangle]
pub unsafe extern "C" fn native_ambient_display_configuration_sdk_always_on(owner: *const c_void,
    user: i32, output: *mut bool) -> *mut c_void {
    complete((|| {
        let owner = owner.cast::<AmbientDisplayConfiguration>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reference = owner.context.for_application_attach();
        let context = Context::from_borrowed(&reference);
        // The private helper keeps availability and inversion at their original points.
        // Reuse the selecting Context's resolver for both reads.
        let resolver = context.content_resolver()
            .map_err(ContextError::into_callback_failure)?.resolver_client();
        let enabled = owner.always_on_enabled_with(|name, default|
            native_settings_app_sdk::secure_int_for_user(&resolver, name, default, user))?;
        output.write(enabled);
        Ok(())
    })())
}
