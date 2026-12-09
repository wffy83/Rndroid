// Copyright (c) 2018, 2021, Oracle and/or its affiliates. All rights reserved.
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original jdk.internal.util.StaticProperty, retaining the original System property Strings.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(not(native_framework_libcore))]
use crate::native_properties_abi as properties;
use crate::native_static_property_abi::View;
#[cfg(not(native_framework_libcore))]
use crate::native_system_property_object_abi as system;
use once_cell::sync::Lazy;
#[cfg(not(native_framework_libcore))]
use std::ffi::c_void;

#[cfg(native_framework_libcore)]
type Property = std::sync::Arc<Vec<u16>>;
#[cfg(not(native_framework_libcore))]
struct Property(properties::Value);
// Values are immutable original shared Strings. Their owner reference remains retained here.
#[cfg(not(native_framework_libcore))]
unsafe impl Send for Property {}
#[cfg(not(native_framework_libcore))]
unsafe impl Sync for Property {}
#[cfg(not(native_framework_libcore))]
impl Drop for Property {
    fn drop(&mut self) {
        let value = std::mem::replace(
            &mut self.0,
            properties::Value {
                units: std::ptr::null(),
                length: 0,
                reference: std::ptr::null(),
            },
        );
        unsafe { properties::native_properties_value_release(value) };
    }
}
#[cfg(not(native_framework_libcore))]
struct Properties(*const c_void);
#[cfg(not(native_framework_libcore))]
impl Drop for Properties {
    fn drop(&mut self) {
        if !self.0.is_null() { unsafe { system::native_system_properties_release(self.0) }; }
    }
}
#[derive(Clone, Copy)]
struct Error {
    code: u32,
    index: u32,
}
// Only user.dir has a confirmed consumer at this boundary. Java/VM fields and unrelated
// class initialization failures are not prerequisites for Native file operations.
static USER_DIR: Lazy<Result<Property, Error>> = Lazy::new(load_user_dir);

#[cfg(native_framework_libcore)]
fn load_user_dir() -> Result<Property, Error> {
    let properties = crate::native_system_property_object::current_properties()
        .ok_or(Error { code: 1, index: 2 })?;
    properties.get_owned(&"user.dir".to_utf16_vec())
        .ok_or(Error { code: 2, index: 2 })
}

#[cfg(not(native_framework_libcore))]
fn load_user_dir() -> Result<Property, Error> {
    let props = Properties(unsafe { system::native_system_get_properties() });
    if props.0.is_null() {
        return Err(Error { code: 1, index: 2 });
    }
    let key: Vec<u16> = "user.dir".to_utf16_vec();
    let value = Property(unsafe { system::native_system_properties_get(props.0, key.as_ptr(), key.len()) });
    if value.0.reference.is_null() {
        return Err(Error { code: 2, index: 2 });
    }
    Ok(value)
}

#[no_mangle]
pub extern "C" fn native_static_property_user_dir() -> View {
    match &*USER_DIR {
        Err(error) => View::failure(error.code, error.index),
        Ok(value) => {
            #[cfg(native_framework_libcore)]
            let (units, length) = (value.as_ptr(), value.len());
            #[cfg(not(native_framework_libcore))]
            let (units, length) = (value.0.units, value.0.length);
            View { code: 0, index: 0, units, length }
        }
    }
}
