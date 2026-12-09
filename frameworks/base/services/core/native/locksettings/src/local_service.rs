// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LockSettingsService.LocalService and its early User creation/removal path.
//! All deferred state remains under the original mUserCreationAndRemovalLock in LSS.
use crate::locksettings_storage::LockSettingsService;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_lock_settings_internal::{LockSettingsInternalTable, StatusCallback, StatusRef};
use native_monitor_client::Monitor;
use std::{cell::RefCell, collections::BTreeMap, ffi::c_void, sync::Arc};

#[derive(Default)]
struct State {
    third_party_apps_started: bool,
    // SparseIntArray has ascending signed integer key order, as does BTreeMap.
    created: BTreeMap<i32, i32>,
    removed: BTreeMap<i32, i32>,
}
pub(in crate::locksettings_storage) struct UserCreationRemoval {
    lock: Monitor,
    state: RefCell<State>,
}
// Every state borrow is under this original recursive monitor and ends before callbacks/logging.
unsafe impl Sync for UserCreationRemoval {}
impl UserCreationRemoval {
    pub(in crate::locksettings_storage) fn new() -> Self { Self { lock: Monitor::new(), state: RefCell::new(State::default()) } }
    fn create(&self, owner: &Arc<LockSettingsService>, user: i32, serial: i32) -> binder::Result<()> {
        let _guard = self.lock.enter();
        if self.state.borrow().third_party_apps_started {
            return owner.initialize_created_user(user, serial).map_err(|failure|
                native_framework::native_binder_failure_sdk::callback_failure_to_status(failure));
        }
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "LockSettingsService",
            &format!("Delaying locksettings state creation for user {user} until third-party apps are started"));
        let mut state = self.state.borrow_mut();
        state.created.insert(user, serial);
        state.removed.remove(&user);
        Ok(())
    }

    pub(in crate::locksettings_storage) fn on_third_party_apps_started(&self, owner: &Arc<LockSettingsService>)
        -> Result<(), CallbackFailure> {
        let _guard = self.lock.enter();
        if self.state.borrow().third_party_apps_started {
            return Ok(());
        }
        // These are the original sorted early removals. A removal must have
        // retired all its security state before a reused ID can be initialized.
        while let Some(user) = self.next_removed() {
            owner.remove_user_security_state(user)?;
            self.state.borrow_mut().removed.remove(&user);
        }
        while let Some((user, serial)) = self.next_created() {
            owner.initialize_created_user(user, serial)?;
            self.state.borrow_mut().created.remove(&user);
        }
        owner.migrate_alive_users_to_synthetic_password()?;
        self.state.borrow_mut().third_party_apps_started = true;
        Ok(())
    }

    fn next_removed(&self) -> Option<i32> {
        self.state.borrow().removed.keys().next().copied()
    }

    fn next_created(&self) -> Option<(i32, i32)> {
        self.state.borrow().created.iter().next().map(|(&user, &serial)| (user, serial))
    }
    fn remove(&self, owner: &LockSettingsService, user: i32) -> binder::Result<()> {
        let _guard = self.lock.enter();
        if self.state.borrow().third_party_apps_started {
            return owner.remove_user_security_state(user)
                .map_err(native_framework::native_binder_failure_sdk::callback_failure_to_status);
        }
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "LockSettingsService",
            &format!("Delaying locksettings state removal for user {user} until third-party apps are started"));
        let mut state = self.state.borrow_mut();
        if state.created.remove(&user).is_none() { state.removed.insert(user, -1); }
        Ok(())
    }
}

unsafe fn finish(output: *mut c_void, callback: StatusCallback, result: binder::Result<()>) {
    match result { Ok(()) => callback(output, StatusRef::OK),
        Err(status) => callback(output, StatusRef::borrow(&status)) }
}
unsafe extern "C" fn create(context: *mut c_void, user: i32, serial: i32,
    callback: StatusCallback, output: *mut c_void) {
    let owner = &*context.cast::<Arc<LockSettingsService>>();
    finish(output, callback, owner.user_creation_removal.create(owner, user, serial));
}
unsafe extern "C" fn remove(context: *mut c_void, user: i32,
    callback: StatusCallback, output: *mut c_void) {
    let owner = &*context.cast::<Arc<LockSettingsService>>();
    finish(output, callback, owner.user_creation_removal.remove(owner, user));
}
unsafe extern "C" fn release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<LockSettingsService>>()));
}
static TABLE: LockSettingsInternalTable = LockSettingsInternalTable {
    create_new_user: create, remove_user: remove,
    unlock_user_key_if_unsecured: unlock_unsecured,
    set_reboot_escrow_listener,
};
unsafe fn set_reboot_escrow_listener(context: *mut c_void,
    listener: Arc<dyn native_framework::native_lock_settings_internal::RebootEscrowListener>) {
    (*context.cast::<Arc<LockSettingsService>>()).set_reboot_escrow_listener(listener);
}
unsafe extern "C" fn unlock_unsecured(context: *mut c_void, user: i32) -> *mut c_void {
    let owner = &*context.cast::<Arc<LockSettingsService>>();
    owner.unlock_user_key_if_unsecured(user).err().map_or(std::ptr::null_mut(),
        native_framework::native_handler_runtime::CallbackFailure::into_owned_handle)
}
pub(in crate::locksettings_storage) fn publish(owner: &Arc<LockSettingsService>)
    -> Result<(), native_framework::native_lock_settings_internal::DuplicateService> {
    unsafe { native_framework::native_lock_settings_internal::publish(
        Box::into_raw(Box::new(owner.clone())).cast(), &TABLE, release) }
}
