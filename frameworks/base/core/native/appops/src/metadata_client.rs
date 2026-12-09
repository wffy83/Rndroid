// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless access to the original Framework DSO's immutable permission/op entries.

#[repr(C)]
struct PermissionMetadata {
    code: i32,
    permission: *const u8,
    permission_length: usize,
    name: *const u8,
    name_length: usize,
}
extern "C" {
    fn native_appops_metadata_op_name(code: i32, bytes: *mut *const u8, length: *mut usize) -> i32;
    fn native_appops_metadata_permission(bytes: *const u8, length: usize) -> PermissionMetadata;
    fn native_appops_metadata_code(code: u32) -> PermissionMetadata;
    fn native_appops_metadata_name(bytes: *const u8, length: usize) -> PermissionMetadata;
}

/// Original sAppOpInfos indexed name, including null versus out-of-bounds distinction.
pub fn op_name(code: i32) -> Result<Option<&'static str>, i32> {
    let mut bytes = std::ptr::null();
    let mut length = 0;
    match unsafe { native_appops_metadata_op_name(code, &mut bytes, &mut length) } {
        -1 => Err(code),
        0 => Ok(None),
        _ => Ok(Some(unsafe { std::str::from_utf8_unchecked(
            std::slice::from_raw_parts(bytes, length)) })),
    }
}

/// Built-in permission map only; Health membership is queried by the Framework, not this data.
pub fn permission_to_op(permission: &str) -> Option<(u32, &'static str)> {
    let entry = unsafe { native_appops_metadata_permission(permission.as_ptr(), permission.len()) };
    if entry.code == -1 { None } else {
        // The supplying DSO is a DT_NEEDED dependency, retained for this consumer's lifetime.
        Some((entry.code as u32, unsafe { std::str::from_utf8_unchecked(
            std::slice::from_raw_parts(entry.name, entry.name_length)) }))
    }
}

/// Original permission attached to a permission-bearing op, borrowed from the linked owner.
pub fn permission_for_code(code: u32) -> Option<&'static str> {
    let entry = unsafe { native_appops_metadata_code(code) };
    if entry.code == -1 { None } else {
        Some(unsafe { std::str::from_utf8_unchecked(
            std::slice::from_raw_parts(entry.permission, entry.permission_length)) })
    }
}

/// Numeric code for a permission-bearing op name.
pub fn permission_op_code(name: &str) -> Option<u32> {
    let entry = unsafe { native_appops_metadata_name(name.as_ptr(), name.len()) };
    (entry.code != -1).then_some(entry.code as u32)
}
