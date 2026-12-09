// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK calls for SettingsInitialize, retaining the selected receiver Context view.
//! No Framework manager, service cache or APP callback state lives in this client.

#[cfg(not(native_framework_libcore))]
extern crate self as native_initialize_sdk_client;
#[cfg(not(native_framework_libcore))]
extern crate native_user_info_client;

use binder::{binder_impl::Parcel, unstable_api::AsNative, StatusCode};
use native_application_abi::{Context, Reference};
use native_context_abi::{PackageManagerRef, UserManagerRef};
use native_handler_runtime::CallbackFailure;
use crate::native_user_info_client::UserInfo;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserRecord::NativeUserRecord;
use native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::
    NativeShortcutInfo::NativeShortcutInfo;
use std::ffi::c_void;

extern "C" {
    fn native_context_initialize_shortcut_manager(context: *const c_void, output: *mut bool)
        -> *mut c_void;
    fn native_shortcut_manager_get_pinned_shortcuts(context: *const c_void, output: *mut c_void)
        -> *mut c_void;
    fn native_shortcut_manager_update_shortcuts(context: *const c_void, input: *mut c_void,
        output: *mut bool) -> *mut c_void;
    fn native_context_initialize_user_manager(context: *const c_void,
        output: *mut UserManagerRef) -> *mut c_void;
    fn native_context_initialize_package_manager(context: *const c_void,
        output: *mut PackageManagerRef) -> *mut c_void;
    fn native_user_manager_get_user_info(manager: *const c_void, user: i32,
        output: *mut c_void) -> *mut c_void;
    fn native_package_manager_set_component_enabled_setting(manager: *const c_void,
        package: *const u8, package_length: usize, class: *const u8, class_length: usize,
        state: i32, flags: i32) -> *mut c_void;
    fn native_stack_trace_capture() -> *mut c_void;
}

/// An actual owner exception, or a failed SDK value transport. A transport failure is not
/// reclassified as a Java exception or used to invent a nullable/default API result.
#[derive(Debug)]
pub enum CallError {
    /// Original operation failure retained from the allocating owner, with its Throwable lease.
    Original(CallbackFailure),
    /// Actual Binder Parcel value-transport failure, not a guessed Java exception.
    Parcel(StatusCode),
}
impl std::fmt::Display for CallError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Original(error) => std::fmt::Display::fmt(error, output),
            Self::Parcel(error) => write!(output, "NativeSDK UserInfo value transport failed: {error}"),
        }
    }
}
impl std::error::Error for CallError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(error) => Some(error), Self::Parcel(_) => None }
    }
}
impl CallError {
    /// Transfers the original exception lease unchanged; SDK transport failures stay explicit.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::Original(error) => error, error => CallbackFailure::new(error) }
    }
}

unsafe fn returned_failure(handle: *mut c_void) -> Result<(), CallError> {
    if handle.is_null() { Ok(()) }
    else { Err(CallError::Original(CallbackFailure::from_owned_handle(handle))) }
}

/// The implicit null-receiver throw is a real RuntimeException, not a service-unavailable
/// diagnostic. Its Native capture is created here once; leaf storage/print/release are shared.
pub fn null_instance_failure() -> CallbackFailure {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    let operations = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, java_error: false, thread_death: false,
        runtime_exception: true,
    };
    unsafe {
        let trace = native_stack_trace_capture();
        let payload = leaf::native_throwable_leaf_create(
            native_throwable_text_abi::Description::utf8("java.lang.NullPointerException", None), trace);
        CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
            error: native_thread_client::Failure { payload,
                destroy: Some(leaf::native_throwable_leaf_release), describe: operations.describe },
            thread_death: false, print_stack: operations.print_stack,
            readout: native_throwable_print_abi::BorrowedException { context: payload, operations },
        })
    }
}

fn null_receiver() -> CallError { CallError::Original(null_instance_failure()) }

/// ReceiverRestrictedContext's selected Application outer identity and unchanged base view.
/// Only the admitted delegated getters are exposed; this is not an unrestricted Context API.
#[derive(Clone)]
pub struct ReceiverContext {
    // This reference retains PublishedApplication and therefore the actual APP image/code.
    _outer_application: native_application_abi::SharedReference,
    base: Context,
}
impl ReceiverContext {
    /// Original Context.getUserId, distinct from the process's UserHandle.myUserId.
    pub fn user_id(&self) -> i32 {
        unsafe { (self.base.user_id)(self.base.object.as_ptr()) }
    }

    /// Same selected ContextWrapper's package; no service lookup or separate Context cache.
    pub fn package_name(&self) -> String {
        self.base.package_name()
    }

    /// Borrows only the already-selected Context SDK view for the original value API builder.
    /// The returned view does not replace ReceiverRestrictedContext or transfer its ownership.
    pub fn borrowed_sdk_view(&self) -> &Context { &self.base }
    /// # Safety
    /// Both borrowed views belong to this delivery's actual selected Application. Their
    /// retain/release operations are the original Framework SDK operations and stay loaded.
    /// The receiver restriction has already been selected by ActivityThread; this client does
    /// not replace it with getApplicationContext or a newly constructed Application Context.
    pub unsafe fn from_borrowed(outer_application: &Reference, base: &Context) -> Self {
        Self { _outer_application: native_application_abi::SharedReference::from_owned(outer_application.clone()), base: base.clone() }
    }

    /// Gets the selected Context's cached UserManager, preserving original null and failure.
    pub fn user_manager(&self) -> Result<Option<UserManager>, CallError> {
        let mut output = UserManagerRef::NULL;
        unsafe { returned_failure(native_context_initialize_user_manager(
            self.base.object.as_ptr(), &mut output))?; }
        Ok(if output.data.is_null() { None } else { Some(UserManager(output)) })
    }

    /// Gets the same selected Context's PackageManager without creating another Context cache.
    pub fn package_manager(&self) -> Result<Option<PackageManager>, CallError> {
        let mut output = PackageManagerRef::NULL;
        unsafe { returned_failure(native_context_initialize_package_manager(
            self.base.object.as_ptr(), &mut output))?; }
        Ok(if output.data.is_null() { None } else { Some(PackageManager(output)) })
    }

    /// The original cached ShortcutManager. This strong view retains its selected mContext;
    /// only ContextImpl holds the immutable nullable mService and service-cache authority.
    pub fn shortcut_manager(&self) -> Result<Option<ShortcutManager>, CallError> {
        let mut present = false;
        unsafe { returned_failure(native_context_initialize_shortcut_manager(
            self.base.object.as_ptr(), &mut present))?; }
        Ok(present.then(|| ShortcutManager { context: self.clone() }))
    }
}

/// SDK lease of the same selected Context and its original cached ShortcutManager field.
pub struct ShortcutManager { context: ReceiverContext }
impl ShortcutManager {
    /// Queries pinned shortcuts through this cached manager; null produces its original throw.
    pub fn get_pinned_shortcuts(manager: Option<&Self>)
        -> Result<Vec<NativeShortcutInfo>, CallError> {
        let manager = manager.ok_or_else(null_receiver)?;
        let mut output = Parcel::new();
        unsafe {
            returned_failure(native_shortcut_manager_get_pinned_shortcuts(
                manager.context.base.object.as_ptr(), output.as_native_mut().cast()))?;
            output.set_data_position(0).map_err(CallError::Parcel)?;
        }
        output.read().map_err(CallError::Parcel)
    }

    /// Applies the actual supplied update list, including empty lists, and returns the reply.
    pub fn update_shortcuts(manager: Option<&Self>, shortcuts: &[NativeShortcutInfo])
        -> Result<bool, CallError> {
        let manager = manager.ok_or_else(null_receiver)?;
        let mut input = Parcel::new();
        input.write(shortcuts).map_err(CallError::Parcel)?;
        let mut updated = false;
        unsafe {
            input.set_data_position(0).map_err(CallError::Parcel)?;
            returned_failure(native_shortcut_manager_update_shortcuts(
                manager.context.base.object.as_ptr(), input.as_native_mut().cast(), &mut updated))?;
        }
        Ok(updated)
    }
}

/// One owned view of the original Context-cached UserManager, not a new Binder connection.
pub struct UserManager(UserManagerRef);
impl UserManager {
    /// A null manager throws only when this original instance method is called.
    pub fn get_user_info(manager: Option<&Self>, user: i32)
        -> Result<Option<UserInfo>, CallError> {
        let manager = manager.ok_or_else(null_receiver)?;
        let mut output = Parcel::new();
        unsafe {
            returned_failure(native_user_manager_get_user_info(manager.0.data, user,
                output.as_native_mut().cast()))?;
            output.set_data_position(0).map_err(CallError::Parcel)?;
        }
        let record: Option<NativeUserRecord> = output.read().map_err(CallError::Parcel)?;
        Ok(record.map(UserInfo::from_record))
    }
}
impl Drop for UserManager {
    fn drop(&mut self) {
        unsafe { self.0.release.expect("owned UserManager release")(self.0.data); }
    }
}

/// One owned view of the PackageManager evaluated before the profile setup branches.
pub struct PackageManager(PackageManagerRef);
impl PackageManager {
    /// Preserve an original null dereference at the mutation, rather than rejecting getPM.
    pub fn set_component_enabled_setting(manager: Option<&Self>, package: &str, class: &str,
        state: i32, flags: i32) -> Result<(), CallError> {
        let manager = manager.ok_or_else(null_receiver)?;
        unsafe { returned_failure(native_package_manager_set_component_enabled_setting(
            manager.0.data, package.as_ptr(), package.len(), class.as_ptr(), class.len(),
            state, flags)) }
    }
}
impl Drop for PackageManager {
    fn drop(&mut self) {
        unsafe { self.0.release.expect("owned PackageManager release")(self.0.data); }
    }
}
