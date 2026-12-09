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
//! System.addLegacyLocaleSystemProperties. Locale parsing and default-cache initialization
//! are separate original operations; this path never writes the Locale default cache.
#[cfg(native_framework_libcore)]
use crate::{
    native_system_property_object as system,
    native_system_property_object_abi::{Access, Value},
};
#[cfg(not(native_framework_libcore))]
use native_system_property_object_abi::{self as system, Access, Value};
use super::properties;
#[cfg(not(native_framework_libcore))]
use std::ffi::c_void;
use std::ptr;

#[cfg(not(native_framework_libcore))]
extern "C" {
    fn native_locale_for_language_tag(input: *const u16, length: usize) -> *mut c_void;
    fn native_locale_value_destroy(value: *mut c_void);
    fn native_locale_value_component(
        value: *const c_void,
        component: u8,
        callback: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
        context: *mut c_void,
    ) -> bool;
}
fn success(code: i32) -> Access {
    Access {
        code,
        value: Value {
            units: ptr::null(),
            length: 0,
            reference: ptr::null(),
        },
    }
}
struct Property(Value);
impl Property {
    fn units(&self) -> &[u16] {
        if self.0.reference.is_null() {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.0.units, self.0.length) }
        }
    }
}
impl Drop for Property {
    fn drop(&mut self) {
        let value = std::mem::replace(&mut self.0, success(0).value);
        unsafe {
            properties::native_properties_value_release(value);
        }
    }
}
#[cfg(not(native_framework_libcore))]
struct Locale(*mut c_void);
#[cfg(not(native_framework_libcore))]
impl Drop for Locale {
    fn drop(&mut self) {
        unsafe {
            native_locale_value_destroy(self.0);
        }
    }
}
fn key(key: &str) -> Result<Vec<u16>, Access> {
    let mut units = Vec::new();
    units.try_reserve_exact(key.len()).map_err(|_| success(5))?;
    units.extend(key.encode_utf16());
    Ok(units)
}
unsafe fn get(name: &str) -> Result<Property, Access> {
    let key = key(name)?;
    let result = system::native_system_get_property(key.as_ptr(), key.len());
    if result.code != 0 {
        return Err(result);
    }
    Ok(Property(result.value))
}
unsafe fn put(name: &str, value: &[u16]) -> Access {
    let key = match key(name) {
        Ok(key) => key,
        Err(error) => return error,
    };
    system::native_system_set_unchangeable_property(
        key.as_ptr(),
        key.len(),
        value.as_ptr(),
        value.len(),
    )
}
#[cfg(not(native_framework_libcore))]
struct Component {
    key: &'static str,
    result: Access,
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn assign(context: *mut c_void, value: *const u16, length: usize) -> bool {
    let context = &mut *context.cast::<Component>();
    context.result = put(context.key, std::slice::from_raw_parts(value, length));
    context.result.code == 0
}
pub(super) unsafe fn initialize() -> Access {
    let locale = match get("user.locale") {
        Ok(value) => value,
        Err(error) => return error,
    };
    if !locale.units().is_empty() {
        #[cfg(native_framework_libcore)]
        {
            let parsed = crate::native_core_locale::parse_language_tag(locale.units());
            for (name, units) in [("user.language", parsed.language()),
                ("user.region", parsed.country()), ("user.variant", parsed.variant())] {
                let result = put(name, units);
                if result.code != 0 {
                    return result;
                }
                properties::native_properties_value_release(result.value);
            }
        }
        #[cfg(not(native_framework_libcore))]
        {
            let parsed = Locale(native_locale_for_language_tag(
                locale.units().as_ptr(),
                locale.units().len(),
            ));
            for (component, key) in ["user.language", "user.region", "user.variant"]
                .iter()
                .enumerate()
            {
                let mut context = Component {
                    key,
                    result: success(0),
                };
                native_locale_value_component(
                    parsed.0,
                    component as u8,
                    assign,
                    (&mut context as *mut Component).cast(),
                );
                if context.result.code != 0 {
                    return context.result;
                }
                properties::native_properties_value_release(context.result.value);
            }
        }
    } else {
        // Both property reads precede the first assignment in the original source.
        let language = match get("user.language") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let region = match get("user.region") {
            Ok(value) => value,
            Err(error) => return error,
        };
        if language.units().is_empty() {
            let result = put("user.language", &[101, 110]);
            if result.code != 0 {
                return result;
            }
            properties::native_properties_value_release(result.value);
        }
        if region.units().is_empty() {
            let result = put("user.region", &[85, 83]);
            if result.code != 0 {
                return result;
            }
            properties::native_properties_value_release(result.value);
        }
    }
    success(0)
}
