// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Frame-resident BaseProtoLogImpl API receiver, including its single protected
//! LOG_GROUPS table. Original enum objects remain with their issuing owner.
use super::base::{BaseProtoLogImpl, ViewerConfig, unpaired};
use native_handler_runtime::CallbackFailure;
use crate::native_protolog_base_sdk::{Created, GroupReference, Utf16};
use once_cell::sync::Lazy;
use std::{collections::BTreeMap, ffi::c_void, sync::{Arc, Mutex, MutexGuard}};

#[allow(dead_code)] // Original status/enable command readers are not selected startup calls.
enum RegisteredGroup { Framework(usize), Foreign(GroupReference) }
static LOG_GROUPS: Lazy<Mutex<BTreeMap<String, RegisteredGroup>>> =
    Lazy::new(|| Mutex::new(BTreeMap::new()));
pub(super) fn register_framework_groups(names: &[&str]) {
    for (ordinal, name) in names.iter().enumerate() {
        let old = lock(&LOG_GROUPS).insert((*name).to_owned(), RegisteredGroup::Framework(ordinal));
        drop(old);
    }
}

// API: C:com.android.internal.protolog.BaseProtoLogImpl#<init>(File,String,int,ProtoLogViewerConfigReader)
/// Original selected four-argument constructor, retaining its actual fields.
/// # Safety
/// Present Strings span the borrowed unit counts until synchronous return.
#[no_mangle]
pub unsafe extern "C" fn native_protolog_base_sdk_new(file: Utf16, viewer: Utf16,
    capacity: i32) -> Created {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let file = units(file).ok_or_else(native_throwable_sdk::null_pointer_failure)?.to_vec();
        let viewer = units(viewer).ok_or_else(native_throwable_sdk::null_pointer_failure)?.to_vec();
        // These selected constructor arguments create the actual empty reader
        // before entering Base, not an eager JSON reader or subclass field copy.
        let reader = ViewerConfig::new();
        Ok::<_, CallbackFailure>(Arc::into_raw(Arc::new(
            BaseProtoLogImpl::new(file, viewer, capacity, reader, 0))).cast_mut().cast())
    })).unwrap_or_else(|_| Err(unpaired("NativeBoundary: BaseProtoLog constructor unwound")));
    match result { Ok(object) => Created { object, original: std::ptr::null_mut() },
        Err(original) => Created { object: std::ptr::null_mut(), original: original.into_owned_handle() } }
}
// API: C:com.android.internal.protolog.BaseProtoLogImpl#<init>(File,String,int,ProtoLogViewerConfigReader)
/// Retires one original constructor-issued object reference.
/// # Safety
/// Non-null object is one owned reference from this exact producer.
#[no_mangle]
pub unsafe extern "C" fn native_protolog_base_sdk_release(object: *mut c_void) {
    if !object.is_null() { drop(Arc::from_raw(object.cast::<BaseProtoLogImpl>())); }
}
// API: M:com.android.internal.protolog.BaseProtoLogImpl#addLogGroupEnum(IProtoLogGroup[])
/// Original protected class registration, one put per enum in source order.
/// # Safety
/// Groups, immutable views and callbacks are valid through this call. The
/// each successful put owns that same enum object; application code is resident.
#[no_mangle]
pub unsafe extern "C" fn native_protolog_base_sdk_add_groups(groups: *const GroupReference,
    length: usize) -> *mut c_void {
    let result = (|| {
        if length != 0 && groups.is_null() {
            return Err(unpaired("NativeBoundary: ProtoLog enum array absent"));
        }
        let groups = if length == 0 { &[] } else { std::slice::from_raw_parts(groups, length) };
        // Original loop commits each put independently, before the next enum.
        // No map borrow spans foreign retain/drop or user callbacks.
        for group in groups {
            if group.name.data.is_null() {
                return Err(unpaired("NativeBoundary: ProtoLog enum name absent"));
            }
            let name = std::str::from_utf8(std::slice::from_raw_parts(group.name.data, group.name.length))
                .map_err(|_| unpaired("NativeBoundary: ProtoLog enum declaration is not UTF-8"))?;
            let registered = RegisteredGroup::Foreign(group.clone());
            let old = lock(&LOG_GROUPS).insert(name.to_owned(), registered);
            drop(old); // Retire replaced enums outside the LOG_GROUPS lock.
        }
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:com.android.internal.protolog.BaseProtoLogImpl#log(LogLevel,IProtoLogGroup,int,int,String,Object[])
/// Original selected log virtual readers and shared Base text/error owner.
/// # Safety
/// Base, group and String views stay valid until return.
#[no_mangle]
pub unsafe extern "C" fn native_protolog_base_sdk_log(object: *const c_void,
    group: *const GroupReference, priority: i32, hash: i32, format: Utf16,
    args: *const Utf16, length: usize) -> *mut c_void {
    let result = (|| {
        let base = object.cast::<BaseProtoLogImpl>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let group = group.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if length != 0 && args.is_null() {
            return Err(unpaired("NativeBoundary: ProtoLog argument array absent"));
        }
        // The caller borrows the same owned group through virtual getters.
        // Returned failures own their data independently.
        // Original logToProto comes BEFORE the later isLogToLogcat getter.
        base.log_proto_if_enabled((group.log_to_proto)(group.object.as_ptr()))?;
        if !(group.log_to_logcat)(group.object.as_ptr()) { return Ok(()); }
        let tag = units(group.tag).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let args = if length == 0 { &[] } else { std::slice::from_raw_parts(args, length) };
        let args: Vec<_> = args.iter().map(|arg| units(*arg)).collect();
        base.log_strings(false, true, tag, priority, hash, units(format), &args)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn units<'a>(value: Utf16) -> Option<&'a [u16]> {
    if value.data.is_null() { None }
    else { Some(std::slice::from_raw_parts(value.data, value.length)) }
}

// API: M:com.android.internal.protolog.BaseProtoLogImpl#isProtoEnabled()
/// Original same Base instance's lock-free flag, not a Shell-side cached constant.
/// # Safety
/// object is a live original constructor-issued Base reference through return.
#[no_mangle]
pub unsafe extern "C" fn native_protolog_base_sdk_is_proto_enabled(object: *const c_void) -> bool {
    (*object.cast::<BaseProtoLogImpl>()).is_proto_enabled()
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
