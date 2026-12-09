// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! HealthConnectManager's original lazy permission set, in the querying process.
use binder::{ExceptionCode, Status};
#[cfg(native_framework_image)]
use crate::native_activity_thread_package_manager::{native_activity_thread_current_application,
    native_activity_thread_release_application, native_activity_thread_application_package_manager};
#[cfg(native_framework_image)]
use crate::native_log_output;
use native_context_abi::{PackageManagerRef, PackageManagerResult, StatusRef};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativePackageDeclaredPermissions::NativePackageDeclaredPermissions;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::
    NativePermissionGroup::NativePermissionGroup;
use once_cell::sync::Lazy;
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

const GROUP: &str = "android.permission-group.HEALTH";
const PREFIX: &str = "android.permission.health.";
const TAG: &str = "HealthConnectManager";
static HEALTH_PERMISSIONS: Lazy<Mutex<Option<Arc<HashSet<String>>>>> = Lazy::new(|| Mutex::new(None));

#[cfg(not(native_framework_image))]
extern "C" {
    fn native_activity_thread_current_application() -> *const c_void;
    fn native_activity_thread_release_application(application: *const c_void);
    fn native_activity_thread_application_package_manager(application: *const c_void,
        callback: PackageManagerResult, context: *mut c_void);
}

struct Application(*const c_void);
impl Application {
    fn current() -> Self {
        #[cfg(native_framework_image)]
        let application = native_activity_thread_current_application();
        #[cfg(not(native_framework_image))]
        let application = unsafe { native_activity_thread_current_application() };
        Self(application)
    }

    fn is_health_permission(&self, permission: &str) -> binder::Result<bool> {
        if !permission.starts_with(PREFIX) {
            return Ok(false);
        }
        let values = unsafe { permissions(self.0, current_application_package_manager)? };
        Ok(values.contains(permission))
    }
}
impl Drop for Application {
    fn drop(&mut self) { unsafe { native_activity_thread_release_application(self.0) } }
}
struct PackageManager(PackageManagerRef);
impl Drop for PackageManager {
    fn drop(&mut self) {
        if let Some(release) = self.0.release { unsafe { release(self.0.data) } }
    }
}
fn null_pointer(message: &str) -> Status {
    Status::new_exception_str(ExceptionCode::NULL_POINTER, Some(message))
}

type PackageManagerProvider = unsafe extern "C" fn(*const c_void, PackageManagerResult, *mut c_void);

fn package_manager(data: *const c_void, provider: PackageManagerProvider) -> binder::Result<PackageManager> {
    unsafe extern "C" fn receive(context: *mut c_void, value: PackageManagerRef, status: StatusRef) {
        let value = PackageManager(value);
        let result = status.copy_result().and_then(|()| {
            if value.0.data.is_null() { Err(null_pointer("PackageManager is null")) }
            else { Ok(value) }
        });
        *context.cast::<Option<binder::Result<PackageManager>>>() = Some(result);
    }
    let mut result: Option<binder::Result<PackageManager>> = None;
    unsafe { provider(data, receive,
        (&mut result as *mut Option<binder::Result<PackageManager>>).cast()) };
    result.expect("Application PackageManager callback must return exactly once")
}

fn publish(value: HashSet<String>) -> Arc<HashSet<String>> {
    *HEALTH_PERMISSIONS.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(value));
    // The Java volatile return is a separate field read, not necessarily this call's value.
    HEALTH_PERMISSIONS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().unwrap().clone()
}

fn missing_metadata(name: &str) -> Arc<HashSet<String>> {
    // Only the Framework NameNotFound result is caught. Preserve ERROR, its message and the
    // originating metadata failure; do not turn Binder/permission/null errors into an empty set.
    native_log_output::error(native_log_output::MAIN, TAG, &format!(
        "Health permission group or HC package not found\n{name}\n{}",
        std::backtrace::Backtrace::force_capture()));
    publish(HashSet::new())
}

/// Looks up the original lazy health permission set through this Context's PackageManager.
/// The provider supplies one owned result synchronously on a cache miss.
pub(crate) unsafe fn permissions(data: *const c_void, provider: PackageManagerProvider) -> binder::Result<Arc<HashSet<String>>> {
    let present = HEALTH_PERMISSIONS.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    if present {
        return Ok(HEALTH_PERMISSIONS.lock().unwrap_or_else(|e| e.into_inner())
            .as_ref().unwrap().clone());
    }
    // Concurrent misses intentionally duplicate queries; no cache lock spans Context/Binder.
    // Context and PackageManager null failures precede the first permission-group query.
    let pm = package_manager(data, provider)?;
    let group: Option<NativePermissionGroup> = unsafe {
        native_context_abi::query(pm.0.data,
            pm.0.permission_group.expect("Context PackageManager group callback"), GROUP)?
    };
    let Some(group) = group else { return Ok(missing_metadata(GROUP)); };
    let info: Option<NativePackageDeclaredPermissions> = unsafe {
        native_context_abi::query(pm.0.data,
            pm.0.declared_permissions.expect("Context PackageManager declarations callback"),
            &group.r#declaringPackage)?
    };
    let Some(info) = info else { return Ok(missing_metadata(&group.r#declaringPackage)); };
    let declarations = info.r#permissions.ok_or_else(|| null_pointer("PackageInfo.permissions is null"))?;
    let mut values = HashSet::new();
    for declaration in declarations {
        let declaration = declaration.ok_or_else(|| null_pointer("PermissionInfo is null"))?;
        if declaration.r#group.as_deref() == Some(GROUP) {
            // getHealthPermissions includes every member of the group, even a non-prefix name.
            values.insert(declaration.r#name);
        }
    }
    Ok(publish(values))
}

/// Classifies a permission using the caller process's current Application.
#[cfg(native_framework_image)]
pub(crate) fn is_permission(permission: &str) -> binder::Result<bool> {
    // AppOps evaluates currentApplication before the prefix check. Reading the Application
    // field performs no service lookup.
    Application::current().is_health_permission(permission)
}

/// Synchronous result; its StatusRef message is borrowed only until the callback returns.
#[cfg(not(native_framework_image))]
pub type HealthPermissionResult = unsafe extern "C" fn(*mut c_void, u8, StatusRef);

/// Host AppOps classification on the original Application.
/// # Safety
/// permission is valid UTF-8 for length bytes (zero length permits null). callback/context are
/// valid for this synchronous call and may not unwind or retain a borrowed status message.
#[cfg(not(native_framework_image))]
#[no_mangle]
pub unsafe extern "C" fn native_health_is_permission(permission: *const u8, length: usize,
    callback: HealthPermissionResult, context: *mut c_void) {
    let application = Application::current();
    let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(permission, length) };
    match application.is_health_permission(std::str::from_utf8_unchecked(bytes)) {
        Ok(value) => callback(context, u8::from(value), StatusRef::OK),
        Err(status) => callback(context, 0, StatusRef::borrow(&status)),
    }
}
unsafe extern "C" fn current_application_package_manager(data: *const c_void,
    callback: PackageManagerResult, context: *mut c_void) {
    if data.is_null() {
        let status = null_pointer("Application Context is null");
        callback(context, PackageManagerRef::NULL, StatusRef::borrow(&status));
    } else {
        native_activity_thread_application_package_manager(data, callback, context);
    }
}
