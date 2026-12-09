// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_power::effects::NativePowerEffects;
use crate::native_power::shutdown::ShutdownInitEffects;
use std::ffi::{c_void, CStr, CString};
use std::os::raw::{c_char, c_int};
use std::sync::Arc;
use once_cell::sync::OnceCell;
use native_framework::native_handler_runtime::CallbackFailure;
#[cfg(target_os = "android")]
use native_core_oj::{native_print_writer, native_string_writer};

type NativePowerService = OnceCell<Arc<crate::native_power::NativePowerAuthority>>;

// The one original nativeInit strong reference. Only C++ sees this language carrier;
// its callbacks and all captured destructors are resident system_server code.
#[repr(C)]
struct NativePowerUserActivitySource {
    context: *mut c_void,
    invoke: unsafe extern "C" fn(*mut c_void, i64, i32, i32, i32) -> *mut c_void,
    retain: unsafe extern "C" fn(*mut c_void),
    release: unsafe extern "C" fn(*mut c_void),
    complete: unsafe extern "C" fn(*mut c_void),
}

// ABI-INTEROP: android_server_PowerManagerService_userActivity
unsafe extern "C" fn user_activity(context: *mut c_void, time: i64, event: i32,
    display: i32, flags: i32) -> *mut c_void {
    let service = &*context.cast::<NativePowerService>();
    // The only native policy consumer starts after PMS construction/publication.
    // This is an internal protocol failure, not the original pre-nativeInit null gate.
    let Some(power) = service.get() else {
        return CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "PMS native callback preceded completion of its sole constructor binding"))
            .into_owned_handle();
    };
    match power.user_activity_from_native(time, event, display, flags) {
        Ok(()) => std::ptr::null_mut(),
        // Same PMS root outlives the caught error's original readout and release RETURN.
        Err(error) => error.into_callback_failure()
            .into_owned_handle(),
    }
}

// ABI-INTEROP: nativeInit
unsafe extern "C" fn retain_service(context: *mut c_void) {
    Arc::increment_strong_count(context.cast::<NativePowerService>());
}

// ABI-INTEROP: nativeInit
unsafe extern "C" fn release_service(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<NativePowerService>()));
}

struct CallbackException(native_thread_client::UncaughtFailure);
impl Drop for CallbackException {
    fn drop(&mut self) { unsafe {
        self.0.error.destroy.expect("original PMS callback exception owner")(self.0.error.payload);
    } }
}

// ABI-INTEROP: checkAndClearExceptionFromCallback
unsafe extern "C" fn complete_user_activity(failure: *mut c_void) {
    if failure.is_null() { return; }
    let failure = CallbackFailure::from_owned_handle(failure);
    let tag: Vec<u16> = "PowerManagerService-JNI".to_utf16_vec();
    let log = |text: &[u16]| {
        native_framework::native_log_println::println_buffer(0, 6, &tag, text);
    };
    log(&"An exception was thrown by callback 'userActivityFromNative'."
        .to_utf16_vec());
    // JNIHelp.GetStackTraceOrSummary uses StringWriter + PrintWriter, NOT Log's
    // cause traversal/UnknownHost suppression. Keep the same original readout.
    let original = failure.uncaught().map(CallbackException);
    if let Some(original) = original.as_ref() {
        let readout = original.0.readout;
        let stack = (|| {
            let string = Arc::new(native_string_writer::StringWriter::new()?);
            let writer = native_print_writer::PrintWriter::from_resident(string.clone());
            let print = readout.operations.print_stack?;
            let result = print(readout.context, &writer.target());
            if !matches!(result, native_throwable_print_abi::CallResult::Complete) {
                // Clear the actual secondary printing failure before summary fallback.
                drop(native_framework::native_throwable_sdk::callback_failure_from_print_completion(result));
                return None;
            }
            string.snapshot()
        })();
        if let Some(stack) = stack { log(&stack); return; }
        // Original GetExceptionSummary reads the caught object's actual class/message.
        // The immutable producer fields remain borrowed under this same exception lease.
        if let Some(view) = readout.root().filter(|view| !view.description.is_null()) {
            let text = (*view.description).text();
            if text.code == 0 {
                log(std::slice::from_raw_parts(text.units, text.length));
                text.release.expect("original summary text owner")(text.release_context,
                    text.units, text.length, text.capacity);
            } else {
                log(&"No memory to report exception".to_utf16_vec());
            }
            return;
        }
    }
    // Missing Native Throwable capability stays an explicit diagnostic, with the
    // same caught CF retained until the final report and original release RETURN.
    log(&format!("Original Throwable readout unavailable: {failure}")
        .to_utf16_vec());
}

const ERROR_CAPACITY: usize = 256;

extern "C" {
    fn native_power_initialize(source: NativePowerUserActivitySource);
    fn native_power_acquire_suspend_blocker(
        name: *const c_char,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn native_power_release_suspend_blocker(
        name: *const c_char,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn native_power_set_auto_suspend(
        enabled: bool,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn native_power_set_boost(
        boost: c_int,
        duration_millis: c_int,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn native_power_set_mode(
        mode: c_int,
        enabled: bool,
        supported: *mut bool,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn native_power_force_suspend(
        suspended: *mut bool,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn native_power_clear_calling_identity() -> i64;
    fn native_power_restore_calling_identity(token: i64);
    fn native_power_shutdown_set_action(
        reboot: bool,
        reason: *const c_char,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn native_power_shutdown_set_safe_mode(error: *mut c_char, error_capacity: usize) -> c_int;
    fn native_power_userspace_reboot_supported() -> bool;
    fn native_power_last_shutdown_reason() -> c_int;
    fn native_power_low_level_reboot(
        reason: *const c_char,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn native_power_low_level_shutdown(
        reason: *const c_char,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
}

pub(in crate::native_power) struct PowerCallingIdentity(i64);

impl PowerCallingIdentity {
    pub(in crate::native_power) fn clear() -> Self {
        Self(unsafe { native_power_clear_calling_identity() })
    }
}

impl Drop for PowerCallingIdentity {
    fn drop(&mut self) {
        unsafe { native_power_restore_calling_identity(self.0) }
    }
}

pub struct CppPowerNativeEffects;
pub struct CppShutdownInitEffects;

impl CppPowerNativeEffects {
    fn call(invoke: impl FnOnce(*mut c_char, usize) -> c_int) -> Result<(), String> {
        let mut error = [0 as c_char; ERROR_CAPACITY];
        if invoke(error.as_mut_ptr(), error.len()) == 0 {
            Ok(())
        } else {
            let message = unsafe { CStr::from_ptr(error.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            Err(if message.is_empty() {
                "native Power operation failed".into()
            } else {
                message
            })
        }
    }

    fn name(value: &str) -> Result<CString, String> {
        CString::new(value).map_err(|_| "suspend-blocker name contains NUL".into())
    }
}

impl CppShutdownInitEffects {
    fn reason(value: Option<&str>) -> Result<Option<CString>, String> {
        value
            .map(|value| CString::new(value).map_err(|_| "shutdown reason contains NUL".into()))
            .transpose()
    }

    fn reason_ptr(value: &Option<CString>) -> *const c_char {
        value
            .as_ref()
            .map_or(std::ptr::null(), |value| value.as_ptr())
    }
}

impl ShutdownInitEffects for CppShutdownInitEffects {
    fn ensure_ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn userspace_reboot_supported(&self) -> bool {
        unsafe { native_power_userspace_reboot_supported() }
    }

    fn set_shutdown_action(&self, reboot: bool, reason: Option<&str>) -> Result<(), String> {
        let reason = Self::reason(reason)?;
        CppPowerNativeEffects::call(|error, capacity| unsafe {
            native_power_shutdown_set_action(reboot, Self::reason_ptr(&reason), error, capacity)
        })
    }

    fn set_safe_mode(&self) -> Result<(), String> {
        CppPowerNativeEffects::call(|error, capacity| unsafe {
            native_power_shutdown_set_safe_mode(error, capacity)
        })
    }

    fn last_shutdown_reason(&self) -> Result<i32, String> {
        Ok(unsafe { native_power_last_shutdown_reason() })
    }

    fn low_level_reboot(&self, reason: Option<&str>) -> Result<(), String> {
        let reason = crate::native_power::quiescent::reboot_reason(reason);
        let reason = Self::reason(Some(&reason))?;
        CppPowerNativeEffects::call(|error, capacity| unsafe {
            native_power_low_level_reboot(Self::reason_ptr(&reason), error, capacity)
        })
    }

    fn low_level_shutdown(&self, reason: Option<&str>) -> Result<(), String> {
        let reason = Self::reason(reason)?;
        CppPowerNativeEffects::call(|error, capacity| unsafe {
            native_power_low_level_shutdown(Self::reason_ptr(&reason), error, capacity)
        })
    }
}

impl NativePowerEffects for CppPowerNativeEffects {
    fn initialize(&self, service: Arc<NativePowerService>) -> Result<(), CallbackFailure> {
        let source = NativePowerUserActivitySource {
            context: Arc::into_raw(service).cast_mut().cast(),
            invoke: user_activity, retain: retain_service, release: release_service,
            complete: complete_user_activity,
        };
        // Transfer the one original strong global reference before HAL init. The
        // C++ reference carrier itself allocates nothing and calls no Android owner.
        unsafe { native_power_initialize(source) };
        Ok(())
    }

    fn acquire_suspend_blocker(&self, name: &str) -> Result<(), String> {
        let name = Self::name(name)?;
        Self::call(|error, capacity| unsafe {
            native_power_acquire_suspend_blocker(name.as_ptr(), error, capacity)
        })
    }

    fn release_suspend_blocker(&self, name: &str) -> Result<(), String> {
        let name = Self::name(name)?;
        Self::call(|error, capacity| unsafe {
            native_power_release_suspend_blocker(name.as_ptr(), error, capacity)
        })
    }

    fn set_auto_suspend(&self, enabled: bool) -> Result<(), String> {
        Self::call(|error, capacity| unsafe {
            native_power_set_auto_suspend(enabled, error, capacity)
        })
    }

    fn set_power_boost(&self, boost: i32, duration_millis: i32) -> Result<(), String> {
        Self::call(|error, capacity| unsafe {
            native_power_set_boost(boost, duration_millis, error, capacity)
        })
    }

    fn set_power_mode(&self, mode: i32, enabled: bool) -> Result<bool, String> {
        let mut supported = false;
        Self::call(|error, capacity| unsafe {
            native_power_set_mode(mode, enabled, &mut supported, error, capacity)
        })?;
        Ok(supported)
    }

    fn force_suspend(&self) -> Result<bool, String> {
        let mut suspended = false;
        Self::call(|error, capacity| unsafe {
            native_power_force_suspend(&mut suspended, error, capacity)
        })?;
        Ok(suspended)
    }
}
