// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Service Context views over the actual ContextImpl/SystemServiceRegistry instances.
use crate::native_context_impl::{NativeApplicationContext, NativeAppOpsConstructionError, NativeContextAppOpsManager, NativeContextPackageManager, NativeContextStorageManager};
use native_application_abi::{Reference, SharedReference};
use native_context_abi::StatusRef;
use native_service_context_client::{AppOpsManager, AppOpsManagerParts, ManagerResult, ModeResult, ServiceContext, ServiceContextParts};
use std::{ffi::c_void, sync::Arc};

pub(super) fn view(context: &NativeApplicationContext) -> ServiceContext {
    let parts = ServiceContextParts { reference: context.shared_native_reference(), get_app_ops, get_package_manager,
        check_permission, enforce_permission, get_storage_manager,
        get_text_classification_manager,
        create_resource_application_context:
            super::context_notification_builder::create_resource_application_context,
        notification_builder_base_context:
            super::context_notification_builder::notification_builder_base_context };
    // Each operation borrows the same ContextImpl retained by the table.
    unsafe { ServiceContext::from_owner_parts(parts) }
}

unsafe extern "C" fn get_text_classification_manager(data: *const c_void,
    receive: native_service_context_client::TextClassificationManagerResult,
    output: *mut c_void) -> *mut c_void {
    unsafe extern "C" fn retain(data: *const c_void) {
        Arc::increment_strong_count(data.cast::<super::system_service_registry::NativeContextTextClassificationManager>());
    }
    unsafe extern "C" fn release(data: *const c_void) {
        drop(Arc::from_raw(data.cast::<super::system_service_registry::NativeContextTextClassificationManager>()));
    }
    let context = &*data.cast::<NativeApplicationContext>();
    if let Some(manager) = context.text_classification_manager() {
        let reference = unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(manager)).cast(), retain, release) };
        receive(output, &reference);
    }
    std::ptr::null_mut()
}

unsafe extern "C" fn get_storage_manager(data: *const c_void,
    complete: native_service_context_client::StorageManagerResult, output: *mut c_void) {
    use native_service_context_client::{StorageManager, StorageManagerParts, StorageThresholdSettings};
    type SettingsClient = crate::native_content_settings_client::NativeAppStorageThresholdSettingsClient;
    unsafe extern "C" fn retain(data: *const c_void) {
        Arc::increment_strong_count(data.cast::<NativeContextStorageManager>());
    }
    unsafe extern "C" fn release(data: *const c_void) {
        drop(Arc::from_raw(data.cast::<NativeContextStorageManager>()));
    }
    unsafe extern "C" fn user_id(data: *const c_void) -> i32 {
        (*data.cast::<NativeContextStorageManager>()).context_user_id()
    }
    unsafe extern "C" fn settings(data: *const c_void,
        complete: native_service_context_client::StorageThresholdSettingsResult, output: *mut c_void) {
        unsafe extern "C" fn retain(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<SettingsClient>());
        }
        unsafe extern "C" fn release(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<SettingsClient>()));
        }
        unsafe extern "C" fn percentage(data: *const c_void, output: *mut i32) -> *mut c_void {
            match (*data.cast::<SettingsClient>()).threshold_percentage() {
                Ok(value) => { *output = value; std::ptr::null_mut() }
                Err(error) => native_handler_runtime::CallbackFailure::new(error).into_owned_handle(),
            }
        }
        unsafe extern "C" fn max_bytes(data: *const c_void, output: *mut i64) -> *mut c_void {
            match (*data.cast::<SettingsClient>()).threshold_max_bytes() {
                Ok(value) => { *output = value; std::ptr::null_mut() }
                Err(error) => native_handler_runtime::CallbackFailure::new(error).into_owned_handle(),
            }
        }
        let client = (*data.cast::<NativeContextStorageManager>()).threshold_settings();
        let settings = StorageThresholdSettings {
            reference: unsafe { Reference::from_raw_parts(Arc::into_raw(client).cast(), retain, release) },
            percentage, max_bytes,
        };
        complete(output, &settings, std::ptr::null(), 0);
    }
    let context = &*data.cast::<NativeApplicationContext>();
    let result = context.main_thread_handler()
        .map_err(|error| format!("StorageManager main thread Handler: {error}"))
        .and_then(|handler| context.storage_manager(
            native_handler_runtime::HandlerExecutor::new(&handler)));
    match result {
        Ok(Some(manager)) => {
            let manager = StorageManager::from_owner_parts(StorageManagerParts {
                reference: Reference::from_raw_parts(Arc::into_raw(Arc::new(manager)).cast(), retain, release),
                context_user_id: user_id,
                get_threshold_settings: settings,
            });
            complete(output, &manager, std::ptr::null(), 0);
        }
        Ok(None) => complete(output, std::ptr::null(), std::ptr::null(), 0),
        Err(error) => complete(output, std::ptr::null(), error.as_ptr(), error.len()),
    }
}

unsafe extern "C" fn check_permission(data: *const c_void, bytes: *const u8, len: usize,
    pid: i32, uid: i32, complete: native_service_context_client::PermissionResult, output: *mut c_void) {
    let permission = std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, len));
    match (*data.cast::<NativeApplicationContext>()).check_permission(Some(permission), pid, uid) {
        Ok(result) => complete(output, result, StatusRef::OK),
        Err(error) => complete(output, 0, StatusRef::borrow(&error)),
    }
}

unsafe extern "C" fn enforce_permission(data: *const c_void, bytes: *const u8, len: usize,
    pid: i32, uid: i32, message: *const u8, message_len: usize,
    complete: native_service_context_client::PermissionResult, output: *mut c_void) {
    let permission = std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, len));
    let message = std::str::from_utf8_unchecked(std::slice::from_raw_parts(message, message_len));
    match (*data.cast::<NativeApplicationContext>()).enforce_permission(permission, pid, uid, Some(message)) {
        Ok(()) => complete(output, 0, StatusRef::OK),
        Err(error) => complete(output, 0, StatusRef::borrow(&error)),
    }
}

unsafe extern "C" fn get_package_manager(data: *const c_void,
    complete: native_service_context_client::PackageManagerResult, output: *mut c_void) {
    use native_service_context_client::{PackageManager, PackageManagerParts, PackageNameResult, PackageUidResult};
    unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<NativeContextPackageManager>()); }
    unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<NativeContextPackageManager>())); }
    unsafe extern "C" fn name(data: *const c_void, complete: PackageNameResult, output: *mut c_void) {
        match (*data.cast::<NativeContextPackageManager>()).permission_controller_package_name() {
            Ok(name) => complete(output, name.as_ptr(), name.len(), StatusRef::OK),
            Err(error) => complete(output, std::ptr::null(), 0, StatusRef::borrow(&error)),
        }
    }
    unsafe extern "C" fn uid(data: *const c_void, bytes: *const u8, len: usize, user: i32,
        complete: PackageUidResult, output: *mut c_void) {
        let package = if bytes.is_null() { None } else {
            Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, len))) };
        match (*data.cast::<NativeContextPackageManager>()).package_uid_for_user(package, user) {
            Ok(uid) => complete(output, uid.unwrap_or(-1), StatusRef::OK),
            Err(error) => complete(output, -1, StatusRef::borrow(&error)),
        }
    }
    unsafe extern "C" fn sdk_sandbox(data: *const c_void, complete: PackageNameResult, output: *mut c_void) {
        match (*data.cast::<NativeContextPackageManager>()).sdk_sandbox_package_name() {
            Ok(Some(name)) => complete(output, name.as_ptr(), name.len(), StatusRef::OK),
            Ok(None) => complete(output, std::ptr::null(), 0, StatusRef::OK),
            Err(error) => complete(output, std::ptr::null(), 0, StatusRef::borrow(&error)),
        }
    }
    unsafe extern "C" fn network_stack_services(data: *const c_void,
        complete: native_service_context_client::NetworkStackServicesResult, output: *mut c_void) {
        use native_service_context_client::NetworkStackServiceCandidateView;
        match (*data.cast::<NativeContextPackageManager>()).network_stack_services() {
            Ok(rows) => {
                let views: Vec<_> = rows.iter().map(|row| NetworkStackServiceCandidateView {
                    package_name: row.packageName.as_ptr(), package_name_length: row.packageName.len(),
                    class_name: row.className.as_ptr(), class_name_length: row.className.len(), system: row.system,
                }).collect();
                complete(output, views.as_ptr(), views.len(), StatusRef::OK);
            }
            Err(error) => complete(output, std::ptr::null(), 0, StatusRef::borrow(&error)),
        }
    }
    unsafe extern "C" fn application_target_sdk_as_user(data: *const c_void,
        bytes: *const u8, len: usize, flags: i64, user: i32,
        complete: native_service_context_client::ApplicationTargetSdkResult,
        output: *mut c_void) {
        if bytes.is_null() {
            let error = binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some("package name is null"));
            complete(output, false, 0, StatusRef::borrow(&error));
            return;
        }
        let package = match std::str::from_utf8(std::slice::from_raw_parts(bytes, len)) {
            Ok(value) => value,
            Err(_) => {
                let error = binder::Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("invalid package name UTF-8"));
                complete(output, false, 0, StatusRef::borrow(&error));
                return;
            }
        };
        match (*data.cast::<NativeContextPackageManager>())
            .full_application_info_as_user(package, flags, user) {
            Ok(Some(info)) => complete(output, true, info.targetSdkVersion, StatusRef::OK),
            Ok(None) => complete(output, false, 0, StatusRef::OK),
            Err(error) => complete(output, false, 0, StatusRef::borrow(&error)),
        }
    }
    match (*data.cast::<NativeApplicationContext>()).package_manager() {
        Ok(Some(manager)) => {
            let manager = PackageManager::from_owner_parts(PackageManagerParts {
                reference: SharedReference::from_owned(Reference::from_raw_parts(
                    Arc::into_raw(Arc::new(manager)).cast(), retain, release,
                )),
                permission_controller_name: name,
                uid_for_user: uid,
                sdk_sandbox_name: sdk_sandbox,
                network_stack_services,
                application_target_sdk_as_user,
            });
            complete(output, &manager, StatusRef::OK);
        }
        Ok(None) => complete(output, std::ptr::null(), StatusRef::OK),
        Err(error) => complete(output, std::ptr::null(), StatusRef::borrow(&error)),
    }
}

unsafe extern "C" fn get_app_ops(data: *const c_void, complete: ManagerResult, output: *mut c_void) {
    let context = &*data.cast::<NativeApplicationContext>();
    match context.appops_manager() {
        Ok(Some(manager)) => {
            unsafe extern "C" fn retain(data: *const c_void) {
                Arc::increment_strong_count(data.cast::<NativeContextAppOpsManager>());
            }
            unsafe extern "C" fn release(data: *const c_void) {
                drop(Arc::from_raw(data.cast::<NativeContextAppOpsManager>()));
            }
            let manager = AppOpsManager::from_owner_parts(AppOpsManagerParts {
                reference: Reference::from_raw_parts(Arc::into_raw(Arc::new(manager)).cast(), retain, release),
                check_raw,
                historical,
            });
            // Borrow only for this callback. Consumer clones retain the same original view.
            complete(output, &manager, StatusRef::OK, std::ptr::null(), 0);
        }
        Ok(None) => complete(output, std::ptr::null(), StatusRef::OK, std::ptr::null(), 0),
        Err(NativeAppOpsConstructionError::Framework(status)) =>
            complete(output, std::ptr::null(), StatusRef::borrow(&status), std::ptr::null(), 0),
        Err(NativeAppOpsConstructionError::Pending(reason)) =>
            complete(output, std::ptr::null(), StatusRef::OK, reason.as_ptr(), reason.len()),
    }
}

unsafe extern "C" fn historical(data: *const c_void, request: *mut c_void,
    listener: *const native_appops_framework_client::HistoricalListener,
    complete: ModeResult, output: *mut c_void) {
    (*data.cast::<NativeContextAppOpsManager>()).get_historical_ops_raw(request, listener, complete, output);
}

unsafe extern "C" fn check_raw(data: *const c_void, code: i32, uid: i32,
    package: *const u8, length: usize, complete: ModeResult, output: *mut c_void) {
    let manager = &*data.cast::<NativeContextAppOpsManager>();
    let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(package, length));
    use native_appops_framework_client::QueryError;
    match manager.unsafe_check_op_raw_no_throw(code, uid, package) {
        Ok(mode) => complete(output, mode, StatusRef::OK, 0),
        Err(error) => {
            let (status, kind) = match &error {
                QueryError::Framework(status) => (status, 0),
                QueryError::DeadSystem(status) => (status, 1),
                QueryError::RemoteFromSystemServer(status) => (status, 2),
            };
            complete(output, 0, StatusRef::borrow(status), kind);
        }
    }
}
