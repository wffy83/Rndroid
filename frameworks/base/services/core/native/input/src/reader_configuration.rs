// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Synchronous InputReaderConfiguration callback carrier into AOSP libinputflinger.
//! The original C++ policy retains its mLock-owned fields and applies them after this call.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{load_excluded_device_names, resources, InputAssociations, TAG};
use native_framework::native_context_impl::NativeApplicationContext;
use std::collections::HashMap;
use std::ffi::c_void;
use std::fmt::Display;
use native_framework::native_handler_runtime::CallbackFailure;

// These are the exact Android 14 ViewConfiguration static values reached by the Reader
// callback. Long press is deliberately queried from the caller's shared ActivityThread
// core-settings owner at each invocation, not cached or pinned to its initial default.
const HOVER_TAP_TIMEOUT_MILLIS: i32 = 150;
const DOUBLE_TAP_TIMEOUT_MILLIS: i32 = 300;
const HOVER_TAP_SLOP: i32 = 20;
const KEY_REPEAT_DELAY_MILLIS: i32 = 50;

#[repr(C)]
struct NativeInputUtf16 {
    data: *const u16,
    length: usize,
}
#[repr(C)]
struct NativeInputStringPair {
    key: NativeInputUtf16,
    value: NativeInputUtf16,
}
#[repr(C)]
struct NativeInputReaderValues {
    has_virtual_key_quiet_time: u8,
    virtual_key_quiet_time_millis: i32,
    excluded_names: *const NativeInputUtf16,
    excluded_name_count: usize,
    ports: *const NativeInputStringPair,
    port_count: usize,
    unique_ids: *const NativeInputStringPair,
    unique_id_count: usize,
    device_types: *const NativeInputStringPair,
    device_type_count: usize,
    keyboard_layouts: *const NativeInputStringPair,
    keyboard_layout_count: usize,
    has_pointer_gesture_timing: u8,
    hover_tap_timeout_millis: i32,
    double_tap_timeout_millis: i32,
    long_press_timeout_millis: i32,
    has_hover_tap_slop: u8,
    hover_tap_slop: i32,
}

extern "C" {
    fn native_input_apply_reader_configuration(
        configuration: *mut c_void,
        values: *const NativeInputReaderValues,
        policy_state: *mut c_void,
    );
    fn native_input_apply_dispatcher_configuration(
        configuration: *mut c_void,
        has_key_repeat_timeout: u8,
        key_repeat_timeout_millis: i32,
        has_key_repeat_delay: u8,
        key_repeat_delay_millis: i32,
    );
}

fn slice(value: &[u16]) -> NativeInputUtf16 {
    NativeInputUtf16 {
        data: value.as_ptr(),
        length: value.len(),
    }
}

struct EncodedStrings {
    _storage: Vec<Vec<u16>>,
    raw: Vec<NativeInputUtf16>,
}
impl EncodedStrings {
    fn new(values: Vec<String>) -> Self {
        let storage: Vec<Vec<u16>> = values
            .into_iter()
            .map(|value| value.to_utf16_vec())
            .collect();
        let raw = storage.iter().map(|value| slice(value)).collect();
        Self {
            _storage: storage,
            raw,
        }
    }
}

struct EncodedPairs {
    _storage: Vec<(Vec<u16>, Vec<u16>)>,
    raw: Vec<NativeInputStringPair>,
}
impl EncodedPairs {
    fn new(values: HashMap<String, String>) -> Self {
        let storage: Vec<(Vec<u16>, Vec<u16>)> = values
            .into_iter()
            .map(|(key, value)| (key.to_utf16_vec(), value.to_utf16_vec()))
            .collect();
        let raw = storage
            .iter()
            .map(|(key, value)| NativeInputStringPair {
                key: slice(key),
                value: slice(value),
            })
            .collect();
        Self {
            _storage: storage,
            raw,
        }
    }
}

fn callback_failure(name: &str, error: impl Display) {
    native_framework::native_log_output::error(
        native_framework::native_log_output::SYSTEM,
        TAG,
        &format!("Exception in callback {name}: {error}"),
    );
}

/// Original checkAndClearExceptionFromCallback catches every getter failure. A native
/// error without Java readout still has its real Display diagnostic; missing stack data
/// does not turn this caught error into an uncaught error on the input thread.
fn clear_timeout_callback_failure(name: &str, error: CallbackFailure) {
    native_framework::native_log_output::error(native_framework::native_log_output::MAIN,
        "InputManager-JNI", &format!("An exception was thrown by callback '{name}'."));
    let Some(readout) = native_framework::native_throwable_sdk::borrowed_readout(&error)
        .filter(|readout| !readout.context.is_null()) else {
        native_framework::native_log_output::error(native_framework::native_log_output::MAIN,
            "InputManager-JNI", &format!("[Native diagnostic; stack unavailable] {error}"));
        return;
    };
    let tag: Vec<u16> = "InputManager-JNI".to_utf16_vec();
    if let Err(failure) = unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::MAIN, 6, &tag, &[], readout) } {
        // LOGE_EX's diagnostic failure is itself cleared by the same callback boundary.
        let failure = native_framework::native_log_output::LogPrintFailure::into_callback_failure(failure);
        native_framework::native_log_output::error(native_framework::native_log_output::MAIN,
            "InputManager-JNI", &format!("Exception diagnostic failed: {failure}"));
    }
}

/// InputManagerService's Java-side getters followed by the original C++ map/gesture
/// translation. The caller must invoke this synchronously from its getReaderConfiguration
/// policy callback, then apply the original mLock-owned pointer, viewport and device fields.
///
/// # Safety
/// `configuration` must point to a live AOSP `android::InputReaderConfiguration` and must
/// remain exclusively borrowed until this call returns. `policy_state` must point to the one
/// live C++ NativeInputManager policy state. The C++ bridge retains no pointers.
pub unsafe fn apply_reader_configuration(
    associations: &InputAssociations,
    context: &NativeApplicationContext,
    get_long_press_timeout: impl FnOnce() -> Result<i32, CallbackFailure>,
    configuration: *mut c_void,
    policy_state: *mut c_void,
) {
    // Original order: resource, excluded XML, port/UID/type/layout maps, three timing
    // getters, slop. A failed callback affects only its field; maps are still cleared.
    let quiet =
        match context.context_integer_classified(resources::CONFIG_VIRTUALKEYQUIETTIMEMILLIS) {
            Ok(value) => Some(value),
            Err(error) => {
                callback_failure("getVirtualKeyQuietTimeMillis", error);
                None
            }
        };
    let excluded = match load_excluded_device_names() {
        Ok(value) => value,
        Err(error) => {
            callback_failure("getExcludedDeviceNames", error);
            Vec::new()
        }
    };
    let ports = associations
        .merged_port_associations()
        .into_iter()
        .map(|(key, value)| (key, value.to_string()))
        .collect();
    let unique_ids = associations.unique_ids();
    let device_types = associations.device_types();
    let keyboard_layouts = associations.keyboard_layouts();
    let long_press = match get_long_press_timeout() {
        Ok(value) => Some(value),
        Err(error) => {
            clear_timeout_callback_failure("getLongPressTimeout", error);
            None
        }
    };

    let excluded = EncodedStrings::new(excluded);
    let ports = EncodedPairs::new(ports);
    let unique_ids = EncodedPairs::new(unique_ids);
    let device_types = EncodedPairs::new(device_types);
    let keyboard_layouts = EncodedPairs::new(keyboard_layouts);
    let values = NativeInputReaderValues {
        has_virtual_key_quiet_time: u8::from(quiet.is_some()),
        virtual_key_quiet_time_millis: quiet.unwrap_or_default(),
        excluded_names: excluded.raw.as_ptr(),
        excluded_name_count: excluded.raw.len(),
        ports: ports.raw.as_ptr(),
        port_count: ports.raw.len(),
        unique_ids: unique_ids.raw.as_ptr(),
        unique_id_count: unique_ids.raw.len(),
        device_types: device_types.raw.as_ptr(),
        device_type_count: device_types.raw.len(),
        keyboard_layouts: keyboard_layouts.raw.as_ptr(),
        keyboard_layout_count: keyboard_layouts.raw.len(),
        has_pointer_gesture_timing: u8::from(long_press.is_some()),
        hover_tap_timeout_millis: HOVER_TAP_TIMEOUT_MILLIS,
        double_tap_timeout_millis: DOUBLE_TAP_TIMEOUT_MILLIS,
        long_press_timeout_millis: long_press.unwrap_or_default(),
        has_hover_tap_slop: 1,
        hover_tap_slop: HOVER_TAP_SLOP,
    };
    // SAFETY: the caller upholds the configuration pointer contract; all borrowed arrays
    // are held by the local encoded owners until the synchronous C++ call returns.
    unsafe { native_input_apply_reader_configuration(configuration, &values, policy_state) };
    // The caught timing failure suppresses only timing stores. The original later slop
    // and mLock-owned field stores still execute; no failure is staged on the thread.
}

/// Original getDispatcherConfiguration: independently queries the shared current long-press
/// timeout and ViewConfiguration's fixed key-repeat delay, retaining C++ defaults on failure.
///
/// # Safety
/// `configuration` must point to a live, exclusively borrowed AOSP
/// `android::InputDispatcherConfiguration`; the C++ bridge retains no pointer.
pub unsafe fn apply_dispatcher_configuration(
    get_long_press_timeout: impl FnOnce() -> Result<i32, CallbackFailure>,
    configuration: *mut c_void,
) {
    let key_repeat_timeout = match get_long_press_timeout() {
        Ok(value) => Some(value),
        Err(error) => {
            clear_timeout_callback_failure("getKeyRepeatTimeout", error);
            None
        }
    };
    // SAFETY: the caller upholds the configuration pointer contract; no values are retained.
    unsafe {
        native_input_apply_dispatcher_configuration(
            configuration,
            u8::from(key_repeat_timeout.is_some()),
            key_repeat_timeout.unwrap_or_default(),
            1,
            KEY_REPEAT_DELAY_MILLIS,
        )
    };
}
