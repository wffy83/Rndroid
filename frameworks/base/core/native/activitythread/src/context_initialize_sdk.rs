// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK projections for SettingsInitialize's original Context/User/PackageManager calls.
//!
//! Context service caches, Binder identity and manager state stay in ContextImpl and their
//! original owners. Successful manager outputs use their existing release operations.

use super::{NativeApplicationContext, NativeContextPackageManager, NativeContextUserManager};
use binder::binder_impl::BorrowedParcel;
use native_handler_runtime::CallbackFailure;
use native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::{
    NativeShortcutQuery::NativeShortcutQuery, NativeShortcutMutation::NativeShortcutMutation,
    NativeShortcutInfo::NativeShortcutInfo,
};
use native_context_abi::{PackageManagerRef, UserManagerRef};
use std::ffi::c_void;

#[derive(Debug)]
struct ShortcutValueTransport(binder::StatusCode);
impl std::fmt::Display for ShortcutValueTransport {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "NativeSDK Shortcut value transport failed: {}", self.0)
    }
}
impl std::error::Error for ShortcutValueTransport {}
fn shortcut_transport(error: binder::StatusCode) -> CallbackFailure {
    CallbackFailure::new(ShortcutValueTransport(error))
}
impl NativeApplicationContext {
    /// ReceiverRestrictedContext's original selected outer Application and this exact base
    /// Context view. Field lookup does not call Context.getApplicationContext, select the
    /// process initial Application, or allocate another Context/cache. The caller keeps both
    /// owned references alive while borrowing them across its existing image dispatch ABI.
    pub fn selected_receiver_context(&self)
        -> Option<(native_application_abi::Reference, native_application_abi::Context)> {
        self.application_context().map(|application| (
            application.native_reference(), self.for_application_attach(),
        ))
    }
}

fn failure(result: binder::Result<()>) -> *mut c_void {
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(status) => native_binder_death::failure::status_to_callback_failure(status)
            .into_owned_handle(),
    }
}

fn shortcut_failure(status: binder::Status) -> CallbackFailure {
    let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
        native_binder_death::remote_exception::rethrow_from_system_server(status)
    } else { status };
    native_binder_death::failure::status_to_callback_failure(status)
}

/// Original Context.getSystemService(ShortcutManager.class) cached constructor.
/// A null mService does not make the manager itself null.
///
/// # Safety
/// Context and writable output are borrowed for this synchronous SDK call.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_initialize_shortcut_manager(
    context: *const c_void, output: *mut bool,
) -> *mut c_void {
    let context = &*context.cast::<NativeApplicationContext>();
    match context.services.shortcut() {
        Ok(manager) => { *output = manager.is_some(); std::ptr::null_mut() }
        Err(status) => native_binder_death::failure::status_to_callback_failure(status).into_owned_handle(),
    }
}

/// ShortcutManager.getPinnedShortcuts with its original mContext and final nullable mService.
///
/// # Safety
/// Context is a live original Reference payload; output borrows an empty writable AParcel.
// API: M:android.content.pm.ShortcutManager#getPinnedShortcuts()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_manager_get_pinned_shortcuts(
    context: *const c_void, output: *mut c_void,
) -> *mut c_void {
    let result = (|| -> Result<(), CallbackFailure> {
        let context = &*context.cast::<NativeApplicationContext>();
        let manager = context.services.shortcut().map_err(
            native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(super::context_failure::null_pointer)?;
        // Java evaluates all arguments before dereferencing the already-selected receiver.
        let package = context.package_name();
        let user = context.registration_user_id();
        let query = NativeShortcutQuery {
            r#kind: 2, r#userId: user, r#packageName: Some(package.clone()),
            r#callingPackage: Some(package), ..Default::default()
        };
        let service = manager.cached_service().ok_or_else(super::context_failure::null_pointer)?;
        let shortcuts = service.r#query(&query).map_err(shortcut_failure)?;
        BorrowedParcel::from_raw(output.cast()).ok_or_else(||
            super::context_failure::boundary("Shortcut SDK output AParcel is null"))?
            .write(&shortcuts).map_err(shortcut_transport)?;
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// ShortcutManager.updateShortcuts; false retains real owner rate-limit semantics.
///
/// # Safety
/// Context, input AParcel and boolean output remain live through the synchronous call.
// API: M:android.content.pm.ShortcutManager#updateShortcuts(java.util.List<android.content.pm.ShortcutInfo>)
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_manager_update_shortcuts(
    context: *const c_void, input: *mut c_void, output: *mut bool,
) -> *mut c_void {
    let result = (|| -> Result<(), CallbackFailure> {
        let context = &*context.cast::<NativeApplicationContext>();
        let manager = context.services.shortcut().map_err(
            native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(super::context_failure::null_pointer)?;
        let package = context.package_name();
        let shortcuts: Vec<NativeShortcutInfo> = BorrowedParcel::from_raw(input.cast())
            .ok_or_else(|| super::context_failure::boundary("Shortcut SDK input AParcel is null"))?
            .read().map_err(shortcut_transport)?;
        let user = context.registration_user_id();
        let mutation = NativeShortcutMutation {
            r#kind: 2, r#userId: user, r#packageName: package,
            r#shortcuts, ..Default::default()
        };
        let service = manager.cached_service().ok_or_else(super::context_failure::null_pointer)?;
        *output = service.r#mutate(&mutation).map_err(shortcut_failure)?.r#success;
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Context.getSystemService(USER_SERVICE), at this call's service-cache lookup point.
/// A successful null manager is preserved, not turned into an unavailable-service exception.
///
/// # Safety
/// `context` borrows the original ContextImpl Reference payload. `output` is a writable,
/// uninitialized manager-output slot. The caller adopts and releases a non-null result once.
// API: M:android.content.Context#getSystemService(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_initialize_user_manager(
    context: *const c_void,
    output: *mut UserManagerRef,
) -> *mut c_void {
    failure((*context.cast::<NativeApplicationContext>()).user_manager().map(|manager| {
        output.write(manager.map_or(UserManagerRef::NULL, NativeContextUserManager::into_native_ref));
    }))
}

/// Original Context.getPackageManager, evaluated even if getUserInfo returned null.
///
/// # Safety
/// `context` borrows the original ContextImpl Reference payload. `output` is writable and the
/// caller adopts the returned manager lease, including when it performs no component mutation.
// API: M:android.content.Context#getPackageManager()
#[no_mangle]
pub unsafe extern "C" fn native_context_initialize_package_manager(
    context: *const c_void,
    output: *mut PackageManagerRef,
) -> *mut c_void {
    failure((*context.cast::<NativeApplicationContext>()).package_manager().map(|manager| {
        output.write(manager.map_or(PackageManagerRef::NULL, NativeContextPackageManager::into_native_ref));
    }))
}

/// UserManager.getUserInfo with the caller's explicit UserHandle.myUserId value. User owner
/// supplies permissions, nullable record, name completion and the original exception lease.
///
/// # Safety
/// `manager` is a live non-null UserManagerRef payload. `output` borrows an empty writable
/// AParcel for this synchronous call; a null UserManager must fail at the caller dereference,
/// not enter this function. The caller never interprets this owner's manager layout.
// API: M:android.os.UserManager#getUserInfo(int)
#[no_mangle]
pub unsafe extern "C" fn native_user_manager_get_user_info(
    manager: *const c_void,
    user_id: i32,
    output: *mut c_void,
) -> *mut c_void {
    failure((|| -> binder::Result<()> {
        let record = (*manager.cast::<NativeContextUserManager>()).user_info(user_id)?;
        let mut parcel = BorrowedParcel::from_raw(output.cast())
            .ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
        parcel.write(&record)?;
        Ok(())
    })())
}

/// Original ApplicationPackageManager.setComponentEnabledSetting on the already-obtained
/// manager. Its Context user, permission checks, persistence and kill flags remain unchanged.
/// Only the original RemoteException catch performs rethrowFromSystemServer.
///
/// # Safety
/// `manager` is a live non-null PackageManagerRef payload. Text borrows initialized UTF-8 for
/// this call; a zero-length view may have a null pointer. No argument or result is retained.
// API: M:android.content.pm.PackageManager#setComponentEnabledSetting(android.content.ComponentName,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_package_manager_set_component_enabled_setting(
    manager: *const c_void,
    package: *const u8,
    package_length: usize,
    class: *const u8,
    class_length: usize,
    new_state: i32,
    flags: i32,
) -> *mut c_void {
    let package = if package_length == 0 { &[] } else {
        std::slice::from_raw_parts(package, package_length)
    };
    let class = if class_length == 0 { &[] } else {
        std::slice::from_raw_parts(class, class_length)
    };
    let result = (*manager.cast::<NativeContextPackageManager>()).set_component_enabled_setting(
        std::str::from_utf8_unchecked(package), std::str::from_utf8_unchecked(class),
        new_state, flags,
    ).map_err(|status| {
        if native_binder_death::is_remote_aidl_exception_status(&status) {
            native_binder_death::remote_exception::rethrow_from_system_server(status)
        } else {
            status
        }
    });
    failure(result)
}
