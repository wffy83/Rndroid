// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless transport to UserManagerService.LocalService in the shared LocalServices registry.
//! Original C callbacks remain paired; new same-platform queries use Rust function slots.
#[cfg(native_framework_libcore)]
use crate::native_local_services;
#[cfg(native_services_image)]
use native_framework::native_local_services;
#[cfg(not(any(native_framework_libcore, native_services_image)))]
use native_local_services_client as native_local_services;
use native_local_services::{DuplicateService, LocalService};
#[cfg(native_services_image)]
pub use native_framework::native_context_abi::StatusRef;
#[cfg(not(native_services_image))]
pub use native_context_abi::StatusRef;
use std::{ffi::c_void, sync::Arc};

const NAME: &str = "com.android.server.pm.UserManagerInternal";
/// Synchronous borrowed cached-ID result, with no snapshot state in this transport.
pub type UserIdsResult = unsafe extern "C" fn(*mut c_void, *const u32, usize, StatusRef);
/// Synchronous borrowed profile IDs in the User owner's mUsers iteration order.
pub type UserProfileIdsResult = unsafe extern "C" fn(*mut c_void, *const i32, usize, StatusRef);
/// Nullable UserInfo.isDemo result: a missing UserInfo remains null for the caller to dereference.
pub type UserInfoDemoResult = unsafe extern "C" fn(*mut c_void, bool, bool, StatusRef);
/// Nullable UserInfo profile-type projection for notification policy restore.
pub type UserProfileKindsResult =
    unsafe extern "C" fn(*mut c_void, bool, bool, bool, StatusRef);
/// Original LocalService.exists result; failures are not converted into a missing user.
pub type UserExistsResult = unsafe extern "C" fn(*mut c_void, bool, StatusRef);
/// Synchronous diagnostic carrier for existing Native lifecycle callback failures.
pub type ListenerError = unsafe extern "C" fn(*mut c_void, *const u8, usize);
/// Owned callback for AppOps' onUserCreated(UserInfo, token), which observes only UserInfo.id.
#[repr(C)]
pub struct UserCreatedListener {
    /// Opaque consumer-owned allocation, transferred to the original User listener registry.
    pub context: *mut c_void,
    /// Invokes synchronously on User's original dispatch thread under its lifecycle monitor.
    pub created: unsafe extern "C" fn(*mut c_void, i32, ListenerError, *mut c_void) -> bool,
    /// Releases the allocation in the image that created it.
    pub release: unsafe extern "C" fn(*mut c_void),
}
/// Original owner-specific interface, extended only by reached consumers.
#[repr(C)]
pub struct UserManagerInternalTable {
    /// Reads User's existing cached ID array at the actual call.
    pub get_user_ids: unsafe extern "C" fn(*mut c_void, UserIdsResult, *mut c_void),
    /// Transfers a creation-only listener to the original addUserLifecycleListener list.
    pub add_user_created_listener: unsafe extern "C" fn(*mut c_void, UserCreatedListener),
    /// UserManagerInternal.getUserInfo(userId), including partial users and a nullable result.
    pub get_user_info_is_demo:
        unsafe extern "C" fn(*mut c_void, i32, UserInfoDemoResult, *mut c_void),
    /// LocalService.exists uses getUserInfoNoChecks, including partial and pre-created users.
    pub exists: unsafe extern "C" fn(*mut c_void, i32, UserExistsResult, *mut c_void),
    /// Original UserVisibilityMediator read, without a public Binder permission gate.
    pub is_user_visible: unsafe extern "C" fn(*mut c_void, i32, UserExistsResult, *mut c_void),
    /// Original getUserInfo lookup; missing user is distinct from two false predicates.
    pub get_user_profile_kinds:
        unsafe extern "C" fn(*mut c_void, i32, UserProfileKindsResult, *mut c_void),
    /// LocalService.getProfileIds(userId, enabledOnly), without Binder permission checks.
    pub get_profile_ids:
        unsafe extern "C" fn(*mut c_void, i32, bool, UserProfileIdsResult, *mut c_void),
    /// Same-platform UserVisibilityMediator lookup, with no Binder or copied user state.
    pub get_user_assigned_to_display: unsafe fn(*mut c_void, i32) -> i32,
    /// Reads the original User state; an owner failure is retained rather than becoming false.
    pub is_user_unlocked: unsafe fn(*mut c_void, i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>,
    /// Same original user-state lookup, including key-state fallback during stop/shutdown.
    pub is_user_unlocking_or_unlocked: unsafe fn(*mut c_void, i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>,
    /// Original signed profile-parent lookup without public Binder permission checks.
    pub get_profile_parent_id: unsafe fn(*mut c_void, i32)
        -> Result<i32, native_handler_runtime::CallbackFailure>,
    /// Same original mUserStates lookup, excluding STOPPING and SHUTDOWN.
    pub is_user_running: unsafe fn(*mut c_void, i32)
        -> Result<bool, native_handler_runtime::CallbackFailure>,
    /// Original LocalService.hasUserRestriction with no public Binder user or
    /// permission gate. Effective restriction state remains in the User owner.
    pub has_user_restriction: unsafe fn(*mut c_void, &str, i32) -> bool,
    /// Original LocalService.isProfileAccessible, preserving signed IDs and the owner's
    /// mUsersLock/partial-user/logging/throw-or-warn policy. Ordinary same-build Rust slot.
    pub is_profile_accessible: unsafe fn(*mut c_void, i32, i32, &str, bool)
        -> Result<bool, native_handler_runtime::CallbackFailure>,
}
/// Publishes the original LocalService; rejection also consumes the supplied reference.
/// # Safety
/// Context and table must remain paired and thread-safe, with their allocating image loaded
/// throughout every registry lease. Release must consume that reference without unwinding.
pub unsafe fn publish(context: *mut c_void, table: &'static UserManagerInternalTable,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateService> {
    native_local_services::add_service(NAME, context,
        (table as *const UserManagerInternalTable).cast(), release)
}
/// A lease on User's actual LocalService; neither registry nor User state is duplicated.
#[derive(Clone)]
pub struct UserManagerInternal(Arc<LocalService>);
impl UserManagerInternal {
    /// Same original UserManagerService.LocalService; no public Binder permission or
    /// same-profile cache is substituted for this policy call.
    pub fn is_profile_accessible(&self, calling_user: i32, target_user: i32,
        message: &str, throw_security: bool) -> Result<bool, native_handler_runtime::CallbackFailure> {
        unsafe { (self.0.table::<UserManagerInternalTable>().is_profile_accessible)(
            self.0.context(), calling_user, target_user, message, throw_security) }
    }

    /// Same nullable-acquired LocalService and effective restrictions owner.
    pub fn has_user_restriction(&self, key: &str, user_id: i32) -> bool {
        unsafe { (self.0.table::<UserManagerInternalTable>().has_user_restriction)(
            self.0.context(), key, user_id) }
    }
    /// Original LocalService query without public permission or settings readiness gates.
    pub fn is_user_running(&self, user_id: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        unsafe { (self.0.table::<UserManagerInternalTable>().is_user_running)(
            self.0.context(), user_id) }
    }
    /// Original LocalService.isUserUnlockingOrUnlocked on the same User owner at this call.
    pub fn is_user_unlocking_or_unlocked(&self, user_id: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        unsafe { (self.0.table::<UserManagerInternalTable>().is_user_unlocking_or_unlocked)(
            self.0.context(), user_id) }
    }

    /// Returns the original parent ID, or the same signed input for missing/non-profile users.
    /// The LocalService lease retains the owner through the synchronous lookup.
    pub fn get_profile_parent_id(&self, user_id: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        unsafe { (self.0.table::<UserManagerInternalTable>().get_profile_parent_id)(
            self.0.context(), user_id) }
    }

    /// Original LocalService.isUserUnlocked, including its STOPPING/SHUTDOWN key-state query.
    /// There is no public Binder permission check or client-side state/readiness cache here.
    pub fn is_user_unlocked(&self, user_id: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        unsafe { (self.0.table::<UserManagerInternalTable>().is_user_unlocked)(
            self.0.context(), user_id) }
    }

    /// Returns the live user assigned to the display, or the original current-user fallback.
    /// The same User owner holds the mediator lock; this lease does not cache a user ID.
    pub fn get_user_assigned_to_display(&self, display_id: i32) -> i32 {
        unsafe { (self.0.table::<UserManagerInternalTable>().get_user_assigned_to_display)(
            self.0.context(), display_id) }
    }

    /// Returns the live same-group profile IDs, including the anchor when eligible. The
    /// original User lock, partial/removing exclusion, and optional disabled filter remain
    /// entirely in UserManagerService; this client copies only the synchronous result.
    pub fn get_profile_ids(&self, user_id: i32, enabled_only: bool) -> binder::Result<Vec<i32>> {
        unsafe extern "C" fn receive(
            output: *mut c_void, ids: *const i32, length: usize, status: StatusRef,
        ) {
            *output.cast::<Option<binder::Result<Vec<i32>>>>() = Some(status.copy_result().map(|()| {
                if length == 0 { Vec::new() } else { std::slice::from_raw_parts(ids, length).to_vec() }
            }));
        }
        let mut result: Option<binder::Result<Vec<i32>>> = None;
        unsafe { (self.0.table::<UserManagerInternalTable>().get_profile_ids)(
            self.0.context(), user_id, enabled_only, receive,
            (&mut result as *mut Option<binder::Result<Vec<i32>>>).cast(),
        ); }
        result.expect("paired UserManagerInternal getProfileIds callback")
    }

    /// Reads UserInfo for the policy reader. The caller retains the original forRestore
    /// short-circuit and null dereference; this boundary does not impose either branch.
    pub fn get_user_profile_kinds(&self, user_id: i32) -> binder::Result<Option<(bool, bool)>> {
        type ResultValue = binder::Result<Option<(bool, bool)>>;
        unsafe extern "C" fn receive(output: *mut c_void, present: bool,
            managed: bool, clone: bool, status: StatusRef) {
            *output.cast::<Option<ResultValue>>() =
                Some(status.copy_result().map(|()| present.then_some((managed, clone))));
        }
        let mut result: Option<ResultValue> = None;
        unsafe { (self.0.table::<UserManagerInternalTable>().get_user_profile_kinds)(
            self.0.context(), user_id, receive,
            (&mut result as *mut Option<ResultValue>).cast()); }
        result.expect("paired UserManagerInternal getUserInfo profile callback")
    }

    /// Original nullable LocalServices lookup, without Binder, waits, or readiness gates.
    pub fn get() -> Option<Self> { LocalService::get(NAME).map(|value| Self(Arc::new(value))) }
    /// AppOps' original listener has a no-op removal callback and is never unregistered.
    /// Registration retains the callback even if a subsequent AppOps ready step fails.
    pub fn add_user_created_listener<F>(&self, listener: F)
        where F: Fn(i32) -> Result<(), String> + Send + Sync + 'static {
        unsafe extern "C" fn invoke<F: Fn(i32) -> Result<(), String>>(
            context: *mut c_void, user: i32, report: ListenerError, output: *mut c_void) -> bool {
            match (*context.cast::<F>())(user) {
                Ok(()) => true,
                Err(error) => { report(output, error.as_ptr(), error.len()); false }
            }
        }
        unsafe extern "C" fn release<F>(context: *mut c_void) { drop(Box::from_raw(context.cast::<F>())); }
        let listener = UserCreatedListener { context: Box::into_raw(Box::new(listener)).cast(),
            created: invoke::<F>, release: release::<F> };
        unsafe { (self.0.table::<UserManagerInternalTable>().add_user_created_listener)(
            self.0.context(), listener); }
    }
    /// Original cached User IDs, not getUsers()/getAliveUsers filtering.
    pub fn user_ids(&self) -> binder::Result<Vec<u32>> {
        unsafe extern "C" fn receive(output: *mut c_void, ids: *const u32,
            length: usize, status: StatusRef) {
            *output.cast::<Option<binder::Result<Vec<u32>>>>() = Some(status.copy_result().map(|()| {
                if length == 0 { Vec::new() } else { std::slice::from_raw_parts(ids, length).to_vec() }
            }));
        }
        let mut result = None;
        unsafe { (self.0.table::<UserManagerInternalTable>().get_user_ids)(self.0.context(),
            receive, (&mut result as *mut Option<binder::Result<Vec<u32>>>).cast()); }
        result.expect("paired UserManagerInternal getUserIds callback")
    }

    /// Reads the same original users map at this call; no cached result or readiness gate.
    pub fn exists(&self, user_id: i32) -> binder::Result<bool> {
        unsafe extern "C" fn receive(output: *mut c_void, exists: bool, status: StatusRef) {
            *output.cast::<Option<binder::Result<bool>>>() =
                Some(status.copy_result().map(|()| exists));
        }
        let mut result = None;
        unsafe { (self.0.table::<UserManagerInternalTable>().exists)(self.0.context(), user_id,
            receive, (&mut result as *mut Option<binder::Result<bool>>).cast()); }
        result.expect("paired UserManagerInternal exists callback")
    }

    /// Reads the live UserVisibilityMediator state at the original WMS call site.
    pub fn is_user_visible(&self, user_id: i32) -> binder::Result<bool> {
        unsafe extern "C" fn receive(output: *mut c_void, visible: bool, status: StatusRef) {
            *output.cast::<Option<binder::Result<bool>>>() =
                Some(status.copy_result().map(|()| visible));
        }
        let mut result: Option<binder::Result<bool>> = None;
        unsafe { (self.0.table::<UserManagerInternalTable>().is_user_visible)(self.0.context(),
            user_id, receive, (&mut result as *mut Option<binder::Result<bool>>).cast()); }
        result.expect("paired UserManagerInternal isUserVisible callback")
    }

    /// The original LocalService returns nullable UserInfo; a caller's `.isDemo()` supplies the
    /// null-dereference behavior, rather than this transport inventing a default false value.
    pub fn user_info_is_demo(&self, user_id: i32) -> binder::Result<Option<bool>> {
        unsafe extern "C" fn receive(
            output: *mut c_void, present: bool, is_demo: bool, status: StatusRef,
        ) {
            *output.cast::<Option<binder::Result<Option<bool>>>>() =
                Some(status.copy_result().map(|()| present.then_some(is_demo)));
        }
        let mut result = None;
        unsafe {
            (self.0.table::<UserManagerInternalTable>().get_user_info_is_demo)(
                self.0.context(), user_id, receive,
                (&mut result as *mut Option<binder::Result<Option<bool>>>).cast(),
            );
        }
        result.expect("paired UserManagerInternal getUserInfo callback")
    }
}
