// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextImpl's reference to LoadedApk, across the original owner's narrow C boundary.
use std::ffi::c_void;
use std::ptr::NonNull;
use native_context_abi::{StatusRef, UserManagerRef, UserSerialResult};

use crate::native_activity_thread_package_manager::native_loaded_apk_application_cached;
use crate::native_activity_thread_package_manager::native_loaded_apk_application_get;
use crate::native_activity_thread_package_manager::native_loaded_apk_application_new;
use crate::native_activity_thread_package_manager::native_loaded_apk_application_release;
use crate::native_activity_thread_package_manager::native_loaded_apk_application_set;
/// The actual Application identity, rooted by ActivityThread.mAllApplications for process life.
/// It is not an owned Arc handle and cannot be released or interpreted by another image.
#[derive(Clone, Copy)]
pub struct ApplicationContext(NonNull<c_void>);
unsafe impl Send for ApplicationContext {}
unsafe impl Sync for ApplicationContext {}
impl ApplicationContext {
    /// Projects this LoadedApk's same published Application through its allocator.
    /// The immutable reader retains the publication across the typed projection.
    pub fn actual_application(self)
        -> Result<std::sync::Arc<dyn crate::native_application::ActivityApplication>,
            native_handler_runtime::CallbackFailure> {
        let lease = unsafe { crate::native_activity_thread_package_manager::application_object(
            self.as_owner_handle()) };
        crate::native_application::activity_application_from_owner(lease.owner())
    }

    /// Retains the published Application with the API table for its attached Context.
    pub(super) fn sdk_result(self) -> native_application_abi::ApplicationContextResult {
        // The LoadedApk-owned Application supplies both halves of this result.
        unsafe { native_application_abi::ApplicationContextResult::from_owner_parts(
            self.native_reference(), self.context_view()) }
    }

    /// The same published Application's original inherited base, retained by that owner.
    /// No foreign Rust payload is interpreted by this Context projection.
    pub fn inherited_base_context(self)
        -> Result<std::sync::Arc<dyn crate::native_context_theme_wrapper::BaseContext>,
            native_handler_runtime::CallbackFailure> {
        // mAllApplications owns this handle for its process lifetime.
        unsafe { crate::native_activity_thread_package_manager::application_base_context(
            self.as_owner_handle()) }
    }
    /// Retains this published Application's canonical outward source, including
    /// its actual declared fields and image code. SourceBinding::rooted issues
    /// this same reference; neither operation substitutes the base ContextImpl.
    pub fn native_reference(self) -> native_application_abi::Reference {
        self.shared_reference().into_reference()
    }

    pub(super) fn shared_reference(self) -> native_application_abi::SharedReference {
        unsafe { crate::native_activity_thread_package_manager::application_source_reference(
            self.as_owner_handle()) }
    }
    pub(super) fn telephony_registry_manager(self) -> binder::Result<Option<native_application_abi::Reference>> {
        use crate::native_activity_thread_package_manager::native_activity_thread_application_telephony_registry_manager;
        unsafe extern "C" fn receive(output: *mut c_void, reference: *const native_application_abi::Reference, status: StatusRef) {
            *output.cast::<Option<binder::Result<Option<native_application_abi::Reference>>>>() =
                Some(status.copy_result().map(|()| reference.as_ref().cloned()));
        }
        let mut result = None;
        unsafe { native_activity_thread_application_telephony_registry_manager(self.as_owner_handle(), receive,
            (&mut result as *mut Option<binder::Result<Option<native_application_abi::Reference>>>).cast()); }
        result.expect("synchronous Application RegistryManager lookup")
    }
    pub(super) fn op_package_name(self) -> binder::Result<String> {
        extern "C" { fn native_activity_thread_application_op_package_name(handle: *const c_void,
            callback: native_context_abi::ContextStringResult, output: *mut c_void); }
        unsafe extern "C" fn receive(output: *mut c_void, text: *const u8, length: usize, status: StatusRef) {
            *output.cast::<Option<binder::Result<String>>>() = Some(status.copy_result().map(|()|
                std::str::from_utf8_unchecked(std::slice::from_raw_parts(text, length)).to_owned()));
        }
        let mut result = None;
        unsafe { native_activity_thread_application_op_package_name(self.as_owner_handle(), receive,
            (&mut result as *mut Option<binder::Result<String>>).cast()); }
        result.expect("synchronous Application operation package")
    }
    /// Original UserManager.get(Application Context), keeping the actual base Context's cache.
    pub fn user_manager(self) -> binder::Result<Option<ApplicationUserManager>> {
        use crate::native_activity_thread_package_manager::native_activity_thread_application_user_manager;
        unsafe extern "C" fn receive(context: *mut c_void, manager: UserManagerRef, status: StatusRef) {
            let manager = if manager.data.is_null() { None } else { Some(ApplicationUserManager(manager)) };
            // An unexpected handle accompanying an error is released as well; no owner reference
            // leaks merely because the consumer propagates the failed lookup.
            *context.cast::<Option<binder::Result<Option<ApplicationUserManager>>>>() =
                Some(status.copy_result().map(|()| manager));
        }
        let mut result = None;
        unsafe { native_activity_thread_application_user_manager(self.as_owner_handle(), receive,
            (&mut result as *mut Option<binder::Result<Option<ApplicationUserManager>>>).cast()); }
        result.expect("synchronous Application UserManager result")
    }
    pub fn context_view(self) -> native_application_abi::Context {
        use crate::native_activity_thread_package_manager::native_activity_thread_application_context;
        unsafe { native_activity_thread_application_context(self.as_owner_handle()) }
    }
    pub fn as_owner_handle(self) -> *const c_void { self.0.as_ptr() }
    pub(super) fn from_pointer(value: *const c_void) -> Option<Self> { NonNull::new(value.cast_mut()).map(Self) }
}

/// Retained reference to UserManager in the allocating Application Context's original cache.
/// This client owns no service reference, profile cache, Context or identity policy of its own.
pub struct ApplicationUserManager(UserManagerRef);
// Only the original Context owner creates these immutable handles to thread-safe UserManager
// fields; its callback code stays resident with ActivityThread's rooted Application.
unsafe impl Send for ApplicationUserManager {}
unsafe impl Sync for ApplicationUserManager {}
impl ApplicationUserManager {
    pub fn serial_number_for_user(&self, user: i32) -> binder::Result<i64> {
        unsafe extern "C" fn receive(context: *mut c_void, value: i64, status: StatusRef) {
            *context.cast::<Option<binder::Result<i64>>>() = Some(status.copy_result().map(|()| value));
        }
        let mut result = None;
        let query = self.0.serial_number.expect("original UserManager serial operation");
        unsafe { query(self.0.data, user, receive as UserSerialResult,
            (&mut result as *mut Option<binder::Result<i64>>).cast()); }
        result.expect("synchronous UserManager serial result")
    }
}
impl Drop for ApplicationUserManager {
    fn drop(&mut self) { unsafe {
        self.0.release.expect("original UserManager reference release")(self.0.data);
    } }
}

pub(super) struct LoadedApkApplication(NonNull<c_void>);
unsafe impl Send for LoadedApkApplication {}
unsafe impl Sync for LoadedApkApplication {}
impl Default for LoadedApkApplication {
    fn default() -> Self { Self(NonNull::new(native_loaded_apk_application_new()).unwrap()) }
}
impl Drop for LoadedApkApplication {
    fn drop(&mut self) { unsafe { native_loaded_apk_application_release(self.0.as_ptr()); } }
}
impl LoadedApkApplication {
    pub fn get(&self) -> Option<ApplicationContext> {
        ApplicationContext::from_pointer(unsafe { native_loaded_apk_application_get(self.0.as_ptr()) })
    }
    pub fn cached(&self, package: &str) -> Option<ApplicationContext> {
        ApplicationContext::from_pointer(unsafe { native_loaded_apk_application_cached(self.0.as_ptr(), package.as_ptr(), package.len()) })
    }
    pub unsafe fn set(&self, package: &str, application: *const c_void) {
        native_loaded_apk_application_set(self.0.as_ptr(), package.as_ptr(), package.len(), application);
    }
}
