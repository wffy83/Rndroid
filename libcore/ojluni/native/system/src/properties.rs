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
//! Original System.PropertiesWithNonOverrideableDefaults; composition replaces only inheritance.
//! Its inherited table/defaults and this monitor remain in the shared Properties owner.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_system_property_object;
#[cfg(not(native_framework_libcore))]
extern crate native_properties_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_system_property_object_abi;

mod property_fields;
use property_fields::Defaults;
pub(crate) use property_fields::clear_property;
#[cfg(native_framework_libcore)]
pub(crate) use property_fields::current_properties;
pub use property_fields::{set_property, with_line_separator};
#[cfg(native_framework_libcore)]
pub(crate) use property_fields::sdk_line_separator;
#[cfg(native_framework_libcore)]
pub(crate) use property_fields::{
    initialize_property_fields, native_system_capture_line_separator, native_system_get_property,
    native_system_set_unchangeable_property, with_property,
};
use crate::native_properties_abi as p;
use crate::native_properties_abi::{Mutation, Value};
#[cfg(native_framework_libcore)]
use crate::native_properties::{Properties, value};
use std::{
    ffi::{c_char, c_void},
    ptr,
    sync::Arc,
};
pub(crate) struct Protected {
    #[cfg(native_framework_libcore)]
    table: Arc<Properties>,
    #[cfg(not(native_framework_libcore))]
    table: *const c_void,
    #[cfg(not(native_framework_libcore))]
    defaults: *const c_void,
}

// Reference builds borrow the original Properties owner through its retained table.
#[cfg(not(native_framework_libcore))]
unsafe impl Send for Protected {}
#[cfg(not(native_framework_libcore))]
unsafe impl Sync for Protected {}
#[cfg(not(native_framework_libcore))]
impl Drop for Protected {
    fn drop(&mut self) {
        unsafe { p::native_properties_release(self.table) };
    }
}
extern "C" {
    fn native_system_log_error(message: *const c_char);
    fn native_platform_string_encode(
        input: *const u16,
        length: usize,
        output: *mut c_char,
    ) -> usize;
}
fn empty() -> Value {
    Value {
        units: ptr::null(),
        length: 0,
        reference: ptr::null(),
    }
}
fn failure(code: i32) -> Mutation {
    Mutation {
        code,
        previous: empty(),
    }
}
fn log(key: &[u16], value: Option<Option<&[u16]>>) -> Result<(), ()> {
    let prefix = if value.is_some() {
        "Ignoring attempt to set property \""
    } else {
        "Ignoring attempt to remove property \""
    };
    let null = [110u16, 117, 108, 108];
    let mut message = Vec::new();
    let value_len = value.flatten().map_or(4, |v| v.len());
    let length = prefix
        .len()
        .checked_add(key.len())
        .and_then(|n| n.checked_add(value_len))
        .and_then(|n| n.checked_add(16))
        .ok_or(())?;
    message.try_reserve_exact(length).map_err(|_| ())?;
    message.extend(prefix.encode_utf16());
    message.extend_from_slice(key);
    if let Some(value) = value {
        message.extend("\" to value \"".encode_utf16());
        message.extend_from_slice(value.unwrap_or(&null));
    }
    message.extend("\".".encode_utf16());
    let capacity = message
        .len()
        .checked_mul(3)
        .and_then(|n| n.checked_add(1))
        .ok_or(())?;
    let mut encoded = Vec::new();
    encoded.try_reserve_exact(capacity).map_err(|_| ())?;
    encoded.resize(capacity, 0u8);
    unsafe {
        native_platform_string_encode(message.as_ptr(), message.len(), encoded.as_mut_ptr().cast());
        native_system_log_error(encoded.as_ptr().cast());
    }
    Ok(())
}

impl Protected {
    fn new(defaults: &Defaults) -> Arc<Self> {
        #[cfg(native_framework_libcore)]
        let object = Self { table: Properties::new(Some(defaults.clone())) };
        #[cfg(not(native_framework_libcore))]
        let object = Self {
            table: unsafe { p::native_properties_create_with_defaults(defaults.0) },
            defaults: defaults.0,
        };
        Arc::new(object)
    }

    #[cfg(native_framework_libcore)]
    fn defaults(&self) -> &Properties {
        self.table.defaults().expect("original System defaults were supplied")
    }

    fn contains_default(&self, key: &[u16]) -> bool {
        #[cfg(native_framework_libcore)]
        { self.defaults().contains_key(key) }
        #[cfg(not(native_framework_libcore))]
        unsafe { p::native_properties_contains_key(self.defaults, key.as_ptr(), key.len()) }
    }

    fn default_value(&self, key: &[u16]) -> Value {
        #[cfg(native_framework_libcore)]
        { value(self.defaults().own(key)) }
        #[cfg(not(native_framework_libcore))]
        unsafe { p::native_properties_get_own(self.defaults, key.as_ptr(), key.len()) }
    }

    /// Original setDefaultChangeableProperties for initProperties and setProperties(null).
    fn apply_changeable_defaults(&self) -> Mutation {
        for (key, value) in [("java.io.tmpdir", "/tmp"), ("user.home", "")] {
            let mut key_units = Vec::new();
            if key_units.try_reserve_exact(key.len()).is_err() {
                return failure(3);
            }
            key_units.extend(key.encode_utf16());
            if !self.contains_default(&key_units) {
                let mut units = Vec::new();
                if units.try_reserve_exact(value.len()).is_err() {
                    return failure(3);
                }
                units.extend(value.encode_utf16());
                // The original virtual put takes its own monitor as needed.
                let result = self.put(&key_units, Some(&units));
                if result.code != 0 {
                    return result;
                }
                unsafe { p::native_properties_value_release(result.previous) };
            }
        }
        failure(0)
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn get_owned(&self, key: &[u16]) -> Option<Arc<Vec<u16>>> {
        self.table.get(key)
    }

    fn get(&self, key: &[u16]) -> Value {
        #[cfg(native_framework_libcore)]
        { value(self.get_owned(key)) }
        #[cfg(not(native_framework_libcore))]
        unsafe { p::native_properties_get(self.table, key.as_ptr(), key.len()) }
    }

    fn put(&self, key: &[u16], input: Option<&[u16]>) -> Mutation {
        // The caller checks the key before the inherited null-value check.
        if self.contains_default(key) {
            if log(key, Some(input)).is_err() {
                return failure(3);
            }
            return Mutation { code: 0, previous: self.default_value(key) };
        }
        #[cfg(native_framework_libcore)]
        { mutation_value(self.table.put(Some(key), input)) }
        #[cfg(not(native_framework_libcore))]
        unsafe {
            let (input, length) = input.map_or((ptr::null(), 0), |value| (value.as_ptr(), value.len()));
            p::native_properties_put(self.table, key.as_ptr(), key.len(), input, length)
        }
    }

    fn set(&self, key: &[u16], value: Option<&[u16]>) -> Mutation {
        #[cfg(native_framework_libcore)]
        { self.table.with_monitor(|| self.put(key, value)) }
        #[cfg(not(native_framework_libcore))]
        {
            let mut args = Set { owner: self, key, value };
            unsafe {
                p::native_properties_with_monitor(
                    self.table, (&mut args as *mut Set<'_>).cast(), set,
                )
            }
        }
    }

    fn remove(&self, key: &[u16]) -> Mutation {
        if self.contains_default(key) {
            return failure(if log(key, None).is_err() { 3 } else { 0 });
        }
        #[cfg(native_framework_libcore)]
        { mutation_value(self.table.remove(Some(key))) }
        #[cfg(not(native_framework_libcore))]
        unsafe { p::native_properties_remove(self.table, key.as_ptr(), key.len()) }
    }
}

#[cfg(native_framework_libcore)]
fn mutation_value(result: Result<Option<Arc<Vec<u16>>>, i32>) -> Mutation {
    match result {
        Ok(previous) => Mutation { code: 0, previous: value(previous) },
        Err(code) => failure(code),
    }
}

#[cfg(not(native_framework_libcore))]
struct Set<'a> {
    owner: &'a Protected,
    key: &'a [u16],
    value: Option<&'a [u16]>,
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn set(context: *mut c_void) -> Mutation {
    let args = &*context.cast::<Set<'_>>();
    args.owner.put(args.key, args.value)
}

/// # Safety
/// The handle retains this reference build's original protected property object.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_system_properties_release(owner: *const c_void) {
    drop(Arc::from_raw(owner.cast::<Protected>()));
}

/// # Safety
/// The original owner is live and the key is a readable non-null UTF-16 span.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_system_properties_get(
    owner: *const c_void, key: *const u16, len: usize,
) -> Value {
    (*owner.cast::<Protected>()).get(std::slice::from_raw_parts(key, len))
}
