/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1994, 2013, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */
//! System.specialProperties -> parsePropertyAssignments, operating on the original Properties.
//! This is an initialization operation, NOT complete System initialization or a global state
//! replacement. Native runtime properties, hardcoded values and StaticProperty still need pairing.
#![allow(missing_docs)]
mod legacy_locale;
mod platform_properties;
#[cfg(native_framework_libcore)]
use crate::{
    native_android_hardcoded_system_properties, native_properties_abi as properties,
    native_system_property_init_abi, native_system_property_object as system,
    native_system_property_object_abi::Access,
};
#[cfg(not(native_framework_libcore))]
use native_properties_abi as properties;
#[cfg(not(native_framework_libcore))]
use native_system_property_object_abi::{self as system, Access};
use native_system_property_init_abi::{InitResult, StartupResult};
use std::ffi::{c_char, c_void};
extern "C" {
    fn native_system_log_error(message: *const c_char);
    fn native_system_special_properties(
        context: *mut c_void,
        append: unsafe extern "C" fn(*mut c_void, *const c_char) -> i32,
        error_number: *mut i32,
    ) -> i32;
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
}
#[cfg(native_framework_libcore)]
struct InitialProperties(std::sync::Arc<crate::native_properties::Properties>);
#[cfg(not(native_framework_libcore))]
struct InitialProperties(*const c_void);

impl InitialProperties {
    fn new() -> Self {
        #[cfg(native_framework_libcore)]
        { Self(crate::native_properties::Properties::new(None)) }
        #[cfg(not(native_framework_libcore))]
        { Self(properties::native_properties_create()) }
    }

    fn initialize_fields(&self) -> Access {
        #[cfg(native_framework_libcore)]
        { system::initialize_property_fields(self.0.clone()) }
        #[cfg(not(native_framework_libcore))]
        { unsafe { system::native_system_initialize_property_fields(self.0) } }
    }

    fn contains_key(&self, key: &[u16]) -> bool {
        #[cfg(native_framework_libcore)]
        { self.0.contains_key(key) }
        #[cfg(not(native_framework_libcore))]
        { unsafe { properties::native_properties_contains_key(self.0, key.as_ptr(), key.len()) } }
    }

    fn put(&self, key: &[u16], value: Option<&[u16]>) -> i32 {
        #[cfg(native_framework_libcore)]
        { self.0.put(Some(key), value).map_or_else(|code| code, |_| 0) }
        #[cfg(not(native_framework_libcore))]
        {
            let (value, length) = value.map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()));
            unsafe {
                let result = properties::native_properties_put(self.0, key.as_ptr(), key.len(), value, length);
                properties::native_properties_value_release(result.previous);
                result.code
            }
        }
    }

    fn remove(&self, key: &[u16]) -> i32 {
        #[cfg(native_framework_libcore)]
        { self.0.remove(Some(key)).map_or_else(|code| code, |_| 0) }
        #[cfg(not(native_framework_libcore))]
        {
            unsafe {
                let result = properties::native_properties_remove(self.0, key.as_ptr(), key.len());
                properties::native_properties_value_release(result.previous);
                result.code
            }
        }
    }
}

#[cfg(not(native_framework_libcore))]
impl Drop for InitialProperties {
    fn drop(&mut self) {
        unsafe { properties::native_properties_release(self.0) };
    }
}
/// # Safety
/// Startup-only Android configuration input: locale is the NUL-terminated value selected
/// by AndroidRuntime.readLocale. No VM classpath/version fields or class initialization gate.
#[no_mangle]
pub unsafe extern "C" fn native_system_initialize_android_properties(
    locale: *const c_char,
) -> StartupResult {
    let owner = InitialProperties::new();
    let result = platform_properties::apply_platform_properties(&owner);
    if result.code != 0 {
        return StartupResult { phase: 3, result };
    }
    let result = apply_special_properties(&owner);
    if result.code != 0 {
        return StartupResult { phase: 4, result };
    }
    let result = match decode_runtime_string(locale) {
        Ok(locale) => platform_properties::put(&owner, "user.locale", Some(&locale), 0),
        Err(error) => InitResult::new(error, 0),
    };
    if result.code != 0 {
        return StartupResult { phase: 5, result };
    }
    let result = apply_hardcoded_properties(&owner);
    if result.code != 0 {
        return StartupResult { phase: 6, result };
    }
    let result = owner.initialize_fields();
    properties::native_properties_value_release(result.value);
    if result.code != 0 {
        return StartupResult {
            phase: 7,
            result: InitResult {
                code: if result.code == 5 { 2 } else { 8 },
                error_number: result.code,
                index: 0,
            },
        };
    }
    let result = legacy_locale::initialize();
    properties::native_properties_value_release(result.value);
    if result.code != 0 {
        return StartupResult {
            phase: 8,
            result: InitResult {
                code: if result.code == 5 { 2 } else { 8 },
                error_number: result.code,
                index: 0,
            },
        };
    }
    let result = system::native_system_capture_line_separator();
    properties::native_properties_value_release(result.value);
    if result.code != 0 {
        return StartupResult {
            phase: 10,
            result: InitResult {
                code: 8,
                error_number: result.code,
                index: 0,
            },
        };
    }
    StartupResult {
        phase: 0,
        result: InitResult::new(0, 0),
    }
}
/// # Safety
/// Live original System initialization Properties. Earlier built-ins and runtime assignments
/// must already have been applied. This does not publish props or create a second property table.
fn apply_hardcoded_properties(owner: &InitialProperties) -> InitResult {
    use native_android_hardcoded_system_properties::STATIC_PROPERTIES;
    for (index, (key, value)) in STATIC_PROPERTIES.iter().enumerate() {
        let mut key_units = Vec::new();
        if key_units.try_reserve_exact(key.len()).is_err() {
            return InitResult::new(2, index);
        }
        key_units.extend(key.encode_utf16());
        if owner.contains_key(&key_units) {
            // All original table keys and this literal are ASCII; their platform conversion
            // is identical. Emit before removal/replacement, as in System.java.
            let prefix = b"Ignoring command line argument: -D";
            let mut message = Vec::new();
            if message
                .try_reserve_exact(prefix.len() + key.len() + 1)
                .is_err()
            {
                return InitResult::new(2, index);
            }
            message.extend_from_slice(prefix);
            message.extend_from_slice(key.as_bytes());
            message.push(0);
            unsafe { native_system_log_error(message.as_ptr().cast()) };
        }
        let code = match value {
            None => owner.remove(&key_units),
            Some(value) => {
                let mut units = Vec::new();
                if units.try_reserve_exact(value.len()).is_err() {
                    return InitResult::new(2, index);
                }
                units.extend(value.encode_utf16());
                owner.put(&key_units, Some(&units))
            }
        };
        if code != 0 {
            return InitResult::new(2, index);
        }
    }
    InitResult::new(0, 0)
}
struct Special {
    values: Vec<Vec<u16>>,
    failure: i32,
}
unsafe extern "C" fn append(context: *mut c_void, input: *const c_char) -> i32 {
    let result = &mut *context.cast::<Special>();
    match decode_runtime_string(input) {
        Ok(units) => {
            result.values.push(units);
            1
        }
        Err(error) => {
            result.failure = error;
            0
        }
    }
}
unsafe fn decode_runtime_string(input: *const c_char) -> Result<Vec<u16>, i32> {
    // NewStringUTF's shared validator runs before the original UTF-16 allocation.
    let length = native_string_utf_length(input);
    if length > i32::MAX as usize {
        return Err(3);
    }
    let mut units = Vec::new();
    if units.try_reserve_exact(length).is_err() {
        return Err(2);
    }
    units.resize(length, 0);
    let used = native_platform_string_decode(input, units.as_mut_ptr());
    units.truncate(used);
    Ok(units)
}
fn assign(properties: &InitialProperties, input: &[u16], index: usize) -> InitResult {
    let split = match input.iter().position(|&unit| unit == 61) {
        Some(split) => split,
        None => return InitResult::new(4, index),
    };
    // Original first '=' split; later '=' and unpaired UTF-16 remain in the value.
    // put's replacement is visible before the next assignment, with no batch rollback.
    let value = &input[split + 1..];
    let code = properties.put(&input[..split], Some(value));
    InitResult::new(if code == 0 { 0 } else { 2 }, index)
}
/// # Safety
/// Properties is the live original initialization target (normally unchangeableProps under
/// construction). Do not call this in File/StaticProperty as a replacement for System startup.
unsafe fn apply_special_properties(properties: &InitialProperties) -> InitResult {
    let mut special = Special {
        values: Vec::new(),
        failure: 0,
    };
    // Original array allocation precedes any native capture or String conversion.
    if special.values.try_reserve_exact(3).is_err() {
        return InitResult::new(2, 0);
    }
    let mut error_number = 0;
    let code = native_system_special_properties(
        (&mut special as *mut Special).cast(),
        append,
        &mut error_number,
    );
    if code != 0 {
        return InitResult {
            code: if code == 3 { special.failure } else { code },
            error_number,
            index: special.values.len(),
        };
    }
    // Original specialProperties has finished materializing the entire array before any put.
    for (index, input) in special.values.iter().enumerate() {
        let result = assign(properties, input, index);
        if result.code != 0 {
            return result;
        }
    }
    InitResult::new(0, 0)
}
