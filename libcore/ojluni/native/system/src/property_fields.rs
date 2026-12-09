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
//! Original System.unchangeableProps and System.props; references, not copied property tables.
//! The short field lock only protects Native reference acquisition/publication. No Properties
//! monitor, logging, allocation callback or caller code runs while it is held.
use super::*;
use crate::native_system_property_object_abi::Access;
use std::sync::Mutex;
#[cfg(native_framework_libcore)]
pub(super) type Defaults = Arc<Properties>;
#[cfg(not(native_framework_libcore))]
pub(super) struct Defaults(pub(super) *const c_void);
// Original synchronized Properties; the owning reference remains live for all operations.
#[cfg(not(native_framework_libcore))]
unsafe impl Send for Defaults {}
#[cfg(not(native_framework_libcore))]
unsafe impl Sync for Defaults {}
#[cfg(not(native_framework_libcore))]
impl Clone for Defaults {
    fn clone(&self) -> Self {
        unsafe {
            p::native_properties_retain(self.0);
        }
        Self(self.0)
    }
}
#[cfg(not(native_framework_libcore))]
impl Drop for Defaults {
    fn drop(&mut self) {
        unsafe {
            p::native_properties_release(self.0);
        }
    }
}
struct Fields {
    unchangeable: Option<Defaults>,
    props: Option<Arc<Protected>>,
    line_separator: Option<SharedValue>,
}
struct SharedValue(Value);
// Immutable String reference; drop consumes its own retention, reads only acquire a new one.
unsafe impl Send for SharedValue {}
impl Drop for SharedValue {
    fn drop(&mut self) {
        unsafe {
            p::native_properties_value_release(std::mem::replace(&mut self.0, empty()));
        }
    }
}
static FIELDS: Mutex<Fields> = Mutex::new(Fields {
    unchangeable: None,
    props: None,
    line_separator: None,
});
#[no_mangle]
pub extern "C" fn native_system_line_separator() -> Value {
    captured_line_separator()
}
fn captured_line_separator() -> Value {
    let fields = FIELDS.lock().unwrap();
    unsafe {
        p::native_properties_value_retain(
            fields
                .line_separator
                .as_ref()
                .map_or(ptr::null(), |value| value.0.reference),
        )
    }
}

/// Borrows the original startup-captured String through the callback's return.
/// The field lock ends before the callback; this same String is retained until
/// afterward. A null value is preserved, rather than replaced with a default.
pub fn with_line_separator<R>(read: impl FnOnce(Option<&[u16]>) -> R) -> R {
    let value = SharedValue(captured_line_separator());
    let units = if value.0.reference.is_null() { None } else {
        Some(if value.0.length == 0 { &[][..] } else {
            unsafe { std::slice::from_raw_parts(value.0.units, value.0.length) }
        })
    };
    read(units)
}

#[cfg(native_framework_libcore)]
use crate::native_system::StringReference;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_system_sdk::StringReference;

/// Returns a reference to the original captured String, not the live Properties value.
// API: M:java.lang.System#lineSeparator()
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn native_system_sdk_line_separator() -> StringReference {
    sdk_line_separator()
}

#[cfg(target_os = "android")]
pub(crate) fn sdk_line_separator() -> StringReference {
    let value = captured_line_separator();
    StringReference { units: value.units, length: value.length,
        data: value.reference, retain: line_separator_retain, release: line_separator_release }
}
// API: M:java.lang.System#lineSeparator()
#[cfg(target_os = "android")]
unsafe extern "C" fn line_separator_retain(data: *const c_void) {
    let _ = p::native_properties_value_retain(data);
}
// API: M:java.lang.System#lineSeparator()
#[cfg(target_os = "android")]
unsafe extern "C" fn line_separator_release(data: *const c_void) {
    p::native_properties_value_release(Value { units: ptr::null(), length: 0, reference: data });
}
/// Original lineSeparator assignment after Version.initSystemProperties, before streams.
/// # Safety
/// Called once at original System startup, after property publication and Version assignment.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_system_capture_line_separator() -> Access {
    let key = [
        108u16, 105, 110, 101, 46, 115, 101, 112, 97, 114, 97, 116, 111, 114,
    ];
    let value = native_system_get_property(key.as_ptr(), key.len());
    if value.code != 0 {
        return value;
    }
    let previous = FIELDS
        .lock()
        .unwrap()
        .line_separator
        .replace(SharedValue(value.value));
    drop(previous);
    error(0)
}
fn error(code: i32) -> Access {
    Access {
        code,
        value: empty(),
    }
}
fn mutation(result: Mutation) -> Access {
    Access {
        code: match result.code {
            0 => 0,
            1 => 4,
            2 => 1,
            _ => 5,
        },
        value: result.previous,
    }
}
fn check_key(key: *const u16, len: usize) -> Result<(), Access> {
    if key.is_null() {
        Err(error(1))
    } else if len == 0 {
        Err(error(2))
    } else {
        Ok(())
    }
}
pub(crate) fn current_properties() -> Option<Arc<Protected>> {
    FIELDS.lock().unwrap().props.clone()
}
fn defaults() -> Option<Defaults> {
    FIELDS.lock().unwrap().unchangeable.clone()
}
fn initialized(defaults: &Defaults) -> Result<Arc<Protected>, Access> {
    let object = Protected::new(defaults);
    let result = object.apply_changeable_defaults();
    if result.code != 0 {
        return Err(mutation(result));
    }
    Ok(object)
}
fn publish(object: Arc<Protected>) {
    let previous = FIELDS.lock().unwrap().props.replace(object);
    // Releasing a displaced reference does not mutate the old object retained by callers.
    drop(previous);
}
/// # Safety
/// Startup-only, after original unchangeable initialization passes; live non-null defaults.
/// The caller owns System's initialization protocol and must not call this to repair readiness.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_system_initialize_property_fields(input: *const c_void) -> Access {
    p::native_properties_retain(input);
    initialize_property_tables(Defaults(input))
}

#[cfg(native_framework_libcore)]
pub(crate) fn initialize_property_fields(input: Arc<crate::native_properties::Properties>) -> Access {
    initialize_property_tables(input)
}

fn initialize_property_tables(input: Defaults) -> Access {
    let previous = FIELDS.lock().unwrap().unchangeable.replace(input.clone());
    drop(previous);
    // Preserve original publication order and partial state on construction failure.
    let object = match initialized(&input) {
        Ok(object) => object,
        Err(error) => return error,
    };
    publish(object);
    error(0)
}
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_system_get_properties() -> *const c_void {
    current_properties().map_or(ptr::null(), |object| Arc::into_raw(object).cast())
}
/// # Safety
/// Non-null key is readable for len UTF-16 units. Android's getSecurityManager is always null.
#[no_mangle]
pub unsafe extern "C" fn native_system_get_property(key: *const u16, len: usize) -> Access {
    if let Err(error) = check_key(key, len) {
        return error;
    }
    match property_value(std::slice::from_raw_parts(key, len)) {
        Ok(value) => Access { code: 0, value },
        Err(code) => error(code),
    }
}

fn property_value(key: &[u16]) -> Result<Value, i32> {
    if key.is_empty() {
        return Err(2);
    }
    let object = current_properties().ok_or(3)?;
    Ok(object.get(key))
}

#[cfg(native_framework_libcore)]
pub(crate) fn with_property<R>(key: &[u16], read: impl FnOnce(Option<&[u16]>) -> R) -> Result<R, i32> {
    if key.is_empty() {
        return Err(2);
    }
    let object = current_properties().ok_or(3)?;
    let value = object.get_owned(key);
    Ok(read(value.as_deref().map(Vec::as_slice)))
}
/// Sets a property on the current protected System Properties and returns the previous value.
pub fn set_property(key: Option<&[u16]>, value: Option<&[u16]>) -> Result<Option<Vec<u16>>, i32> {
    let key = key.ok_or(1)?;
    if key.is_empty() {
        return Err(2);
    }
    let object = current_properties().ok_or(3)?;
    let result = mutation(object.set(key, value));
    let previous = SharedValue(result.value);
    if result.code != 0 {
        return Err(result.code);
    }
    Ok((!previous.0.reference.is_null()).then(|| unsafe {
        std::slice::from_raw_parts(previous.0.units, previous.0.length).to_vec()
    }))
}
// The Hook ignores the previous String. Release its reference at this boundary.
pub(crate) fn clear_property(key: &[u16]) -> Result<(), i32> {
    if key.is_empty() {
        return Err(2);
    }
    let object = current_properties().ok_or(3)?;
    let result = mutation(object.remove(key));
    let _previous = SharedValue(result.value);
    if result.code == 0 { Ok(()) } else { Err(result.code) }
}
/// # Safety
/// Non-null spans are readable for their lengths; changes the same original defaults object.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_system_set_unchangeable_property(
    key: *const u16,
    len: usize,
    value: *const u16,
    value_len: usize,
) -> Access {
    if let Err(error) = check_key(key, len) {
        return error;
    }
    let defaults = match defaults() {
        Some(defaults) => defaults,
        None => return error(3),
    };
    #[cfg(native_framework_libcore)]
    let result = {
        let key = std::slice::from_raw_parts(key, len);
        let value = (!value.is_null()).then(|| std::slice::from_raw_parts(value, value_len));
        mutation(mutation_value(defaults.put(Some(key), value)))
    };
    #[cfg(not(native_framework_libcore))]
    let result = mutation(p::native_properties_put(defaults.0, key, len, value, value_len));
    // Original System.setUnchangeableSystemProperty is void: do not leak a previous value.
    p::native_properties_value_release(result.value);
    error(result.code)
}
#[no_mangle]
pub extern "C" fn native_system_reset_properties() -> Access {
    let defaults = match defaults() {
        Some(defaults) => defaults,
        None => return error(3),
    };
    let object = match initialized(&defaults) {
        Ok(object) => object,
        Err(error) => return error,
    };
    publish(object);
    error(0)
}
