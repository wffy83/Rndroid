// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUData module resources: one linked copy of the original names and bytes.
//! Native module loading replaces only the JAR/ClassLoader stream carrier. No resource
//! contents, lookup errors or required/optional decisions are supplied by a fake loader.
use native_icu_data_abi::Resource;
mod data { include!(concat!(env!("OUT_DIR"), "/icu_resources.rs")); }

/// # Safety
/// Borrowed prefix and synchronous receiver. Resource names live in this module.
#[no_mangle]
pub unsafe extern "C" fn native_icu_data_children(prefix: *const u16, length: usize,
    context: *mut std::ffi::c_void, receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const u16, usize)) {
    let prefix = std::slice::from_raw_parts(prefix, length);
    for &(name, _) in data::RESOURCES {
        if let Some(child) = name.strip_prefix(prefix) {
            if !child.is_empty() && !child.contains(&47) { receive(context, child.as_ptr(), child.len()); }
        }
    }
}

/// # Safety
/// name is a readable non-null UTF-16 span. The returned bytes borrow this shared module.
#[no_mangle]
pub unsafe extern "C" fn native_icu_data_resource(name: *const u16, length: usize, required: bool) -> Resource {
    let name = std::slice::from_raw_parts(name, length);
    for &(key, bytes) in data::RESOURCES {
        if name == key { return Resource { data: bytes.as_ptr(), length: bytes.len(), code: 0 }; }
    }
    Resource { data: std::ptr::null(), length: 0, code: if required { 2 } else { 1 } }
}
