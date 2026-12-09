// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUConfig: one original Properties instance, using the same module resource bytes.
#![allow(missing_docs)]
use native_icu_config_abi::View;
use native_icu_data_abi as data;
use native_properties_abi as properties;
use native_system_property_object_abi as system;
use once_cell::sync::Lazy;
use std::{ffi::c_void, ptr};
struct Input {
    bytes: &'static [u8],
    offset: usize,
}
unsafe extern "C" fn read(
    context: *mut c_void,
    output: *mut u8,
    capacity: usize,
) -> properties::ReadResult {
    let input = &mut *context.cast::<Input>();
    let remaining = &input.bytes[input.offset..];
    let count = capacity.min(remaining.len());
    ptr::copy_nonoverlapping(remaining.as_ptr(), output, count);
    input.offset += count;
    properties::ReadResult {
        count: if remaining.is_empty() {
            -1
        } else {
            count as i32
        },
        failure: properties::Failure::success(),
    }
}
struct Config {
    properties: *const c_void,
    load_code: i32,
}
unsafe impl Send for Config {}
unsafe impl Sync for Config {}
static CONFIG: Lazy<Config> = Lazy::new(|| unsafe {
    let properties = properties::native_properties_create();
    let name: Vec<u16> = "android/icu/ICUConfig.properties".encode_utf16().collect();
    let resource = data::native_icu_data_resource(name.as_ptr(), name.len(), false);
    let mut load_code = 0;
    if resource.code == 0 {
        let mut input = Input {
            bytes: std::slice::from_raw_parts(resource.data, resource.length),
            offset: 0,
        };
        let result =
            properties::native_properties_load(properties, (&mut input as *mut Input).cast(), read);
        // The stream carrier is immutable module storage: no I/O failure/FD can
        // arise here, and original close has no resource to release. Malformed
        // properties are not the MissingResource/IOException caught by ICUConfig.
        assert!(result.failure.payload.is_null());
        load_code = result.code;
    }
    Config {
        properties,
        load_code,
    }
});
struct ResultOwner {
    code: i32,
    detail: i32,
    value: properties::Value,
    fallback: Option<Vec<u16>>,
}
fn absent() -> properties::Value {
    properties::Value {
        units: ptr::null(),
        length: 0,
        reference: ptr::null(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_config_get(
    key: *const u16,
    length: usize,
    fallback: *const u16,
    fallback_length: usize,
) -> *mut c_void {
    let config = &*CONFIG; // Original module config is initialized before System.getProperty.
    let mut out = ResultOwner {
        code: 0,
        detail: 0,
        value: absent(),
        fallback: None,
    };
    if config.load_code != 0 {
        out.code = 2;
        out.detail = config.load_code;
    } else {
        // Android's System.getSecurityManager is null; no Java security framework.
        let access = system::native_system_get_property(key, length);
        out.value = access.value;
        if access.code != 0 {
            out.code = 1;
            out.detail = access.code;
        } else if out.value.reference.is_null() || out.value.length == 0 {
            properties::native_properties_value_release(std::mem::replace(
                &mut out.value,
                absent(),
            ));
            out.value = properties::native_properties_get(config.properties, key, length);
            if out.value.reference.is_null() && !fallback.is_null() {
                out.fallback = Some(std::slice::from_raw_parts(fallback, fallback_length).to_vec());
            }
        }
    }
    Box::into_raw(Box::new(out)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_config_view(result: *const c_void, output: *mut View) {
    let out = &*result.cast::<ResultOwner>();
    let (value, length) = out
        .fallback
        .as_ref()
        .map_or((out.value.units, out.value.length), |s| {
            (s.as_ptr(), s.len())
        });
    *output = View {
        code: out.code,
        detail: out.detail,
        is_null: out.value.reference.is_null() && out.fallback.is_none(),
        value,
        length,
    };
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_config_release(result: *mut c_void) {
    let out = Box::from_raw(result.cast::<ResultOwner>());
    properties::native_properties_value_release(out.value);
}
