// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextImpl-owned PackageManager C boundary; no additional service cache or authority.
use super::NativeContextPackageManager;
use native_context_abi::{MetadataResult, PackageManagerRef, PermissionCheckResult, StatusRef};
use std::ffi::c_void;

impl super::NativeApplicationContext {
    /// Lookup remains at UserManager.get(Context)'s original call, never at AppOps construction.
    pub fn users_view(&self) -> native_context_abi::ContextUsers {
        unsafe extern "C" fn query(data: *const c_void,
            callback: unsafe extern "C" fn(*mut c_void, *const i32, usize, StatusRef),
            output: *mut c_void) {
            let context = &*data.cast::<super::NativeApplicationContext>();
            let result = context.user_manager().and_then(|manager| {
                manager.ok_or_else(|| binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER, Some("UserManager is null")))?.users()
            });
            match result {
                Ok(users) => {
                    let ids: Vec<i32> = users.into_iter().map(|user| user.id).collect();
                    callback(output, ids.as_ptr(), ids.len(), StatusRef::OK);
                }
                Err(status) => callback(output, std::ptr::null(), 0, StatusRef::borrow(&status)),
            }
        }
        unsafe extern "C" fn user_id(data: *const c_void) -> i32 {
            (*data.cast::<super::NativeApplicationContext>()).user_id() as i32
        }
        native_context_abi::ContextUsers { context: unsafe {
            native_application_abi::SharedReference::from_owned(self.native_reference())
        }, query, user_id }
    }
    /// Retains only Context now; its cached PermissionManager is selected at the actual call.
    pub fn attribution_trust_view(&self) -> native_context_abi::ContextAttributionTrust {
        unsafe extern "C" fn query(data: *const c_void, source: *mut c_void,
            callback: unsafe extern "C" fn(*mut c_void, bool, StatusRef), output: *mut c_void) {
            let context = &*data.cast::<super::NativeApplicationContext>();
            let result = (|| -> binder::Result<bool> {
                let parcel = binder::binder_impl::BorrowedParcel::from_raw(source.cast())
                    .ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
                let source = parcel.read()?;
                context.permission_manager()?.ok_or_else(|| binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER, Some("PermissionManager is null")))?
                    .is_registered_attribution_source(&source)
            })();
            match result {
                Ok(value) => callback(output, value, StatusRef::OK),
                Err(status) => callback(output, false, StatusRef::borrow(&status)),
            }
        }
        native_context_abi::ContextAttributionTrust { context: unsafe {
            native_application_abi::SharedReference::from_owned(self.native_reference())
        }, query }
    }
    /// Original Context reference; resource lookup remains at each getString call.
    pub fn string_view(&self) -> native_context_abi::ContextStrings {
        unsafe extern "C" fn read(data: *const c_void, id: u32,
            emit: native_resources_read_abi::Strings, output: *mut c_void,
            failure: *const native_resources_read_abi::ReadFailure) -> i32 {
            match (*data.cast::<super::NativeApplicationContext>()).context_string_classified(id) {
                Ok(value) => { emit(output, value.as_ptr(), value.len()); 0 }
                Err(error) => {
                    let code = if error.not_found { 1 } else { 2 };
                    ((*failure).report)((*failure).context, code, error.message.as_ptr(),
                        error.message.len(), error.original.as_ref().map_or(std::ptr::null(), |e| e));
                    code
                }
            }
        }
        native_context_abi::ContextStrings { context: unsafe {
            native_application_abi::SharedReference::from_owned(self.native_reference())
        }, read }
    }
    /// Retains this exact Context; no Package/Permission Manager is obtained until a query.
    pub fn permission_info_view(&self) -> native_context_abi::ContextPermissionInfo {
        unsafe extern "C" fn query(data: *const c_void, name: *const u8, length: usize,
            callback: native_context_abi::PermissionProtectionResult, output: *mut c_void) {
            let context = &*data.cast::<super::NativeApplicationContext>();
            let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, length));
            let result = context.package_manager().and_then(|manager| {
                manager.ok_or_else(|| binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER, Some("PackageManager is null")))?
                    .permission_definition(name)
            });
            match result {
                Ok(Some(info)) => callback(output, info.r#protectionLevel, true, StatusRef::OK),
                Ok(None) => callback(output, 0, false, StatusRef::OK),
                Err(status) => callback(output, 0, false, StatusRef::borrow(&status)),
            }
        }
        native_context_abi::ContextPermissionInfo { context: unsafe {
            native_application_abi::SharedReference::from_owned(self.native_reference())
        }, query }
    }
}

impl NativeContextPackageManager {
    /// Transfers this exact Context's PackageManager view to a C consumer. Its callbacks and
    /// destructor execute in the allocating Framework image, never through a Rust ABI.
    pub fn into_native_ref(self) -> PackageManagerRef {
        unsafe extern "C" fn release(data: *const c_void) {
            drop(Box::from_raw(data.cast_mut().cast::<NativeContextPackageManager>()));
        }
        unsafe extern "C" fn group(data: *const c_void, name: *const u8, length: usize,
            callback: MetadataResult, context: *mut c_void) {
            let name = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
            native_context_abi::reply((*data.cast::<NativeContextPackageManager>())
                .permission_group(std::str::from_utf8_unchecked(name)), callback, context);
        }
        unsafe extern "C" fn declarations(data: *const c_void, name: *const u8, length: usize,
            callback: MetadataResult, context: *mut c_void) {
            let name = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
            native_context_abi::reply((*data.cast::<NativeContextPackageManager>())
                .declared_permissions(std::str::from_utf8_unchecked(name)), callback, context);
        }
        unsafe extern "C" fn check(data: *const c_void,
            permission: *const u8, permission_length: usize, permission_present: u8,
            package: *const u8, package_length: usize, package_present: u8,
            callback: PermissionCheckResult, context: *mut c_void)
        {
            let permission = if permission_present == 0 { None } else {
                let bytes = if permission_length == 0 { &[] }
                    else { std::slice::from_raw_parts(permission, permission_length) };
                Some(std::str::from_utf8_unchecked(bytes))
            };
            let package = if package_present == 0 { None } else {
                let bytes = if package_length == 0 { &[] }
                    else { std::slice::from_raw_parts(package, package_length) };
                Some(std::str::from_utf8_unchecked(bytes))
            };
            match (*data.cast::<NativeContextPackageManager>()).check_permission(permission, package) {
                Ok(value) => callback(context, value, StatusRef::OK),
                Err(status) => callback(context, 0, StatusRef::borrow(&status)),
            }
        }
        PackageManagerRef { data: Box::into_raw(Box::new(self)).cast(), release: Some(release),
            permission_group: Some(group), declared_permissions: Some(declarations),
            check_permission: Some(check) }
    }
}
