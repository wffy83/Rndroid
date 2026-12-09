// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StatusBarManagerService.disableLocked and DisableRecord, shared by the
//! original public Binder API and LocalService.setDisableFlags.
#[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use super::{Fields, StatusBarManagerService, ignore_remote};
use binder::SpIBinder;
use binder::binder_impl::IBinderInternal;
use native_framework::native_binder_death::BinderDeathRecipient;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

struct Flags {
    first: i32,
    second: i32,
    package: Option<Vec<u16>>,
}

/// The list retains the same token and recipient. An accepted remote Binder
/// obituary separately roots this record through callback return. The inward
/// callback references are weak to the service and same record.
pub(super) struct DisableRecord {
    user: i32,
    token: SpIBinder,
    flags: Mutex<Flags>,
    recipient: BinderDeathRecipient,
}

impl DisableRecord {
    fn new(service: &StatusBarManagerService, user: i32, token: &SpIBinder) -> Arc<Self> {
        let owner = service.weak_self.clone();
        Arc::new_cyclic(|record: &std::sync::Weak<Self>| {
            let record = record.clone();
            let recipient = BinderDeathRecipient::new_fallible(move |_| {
                let record = record.upgrade().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                let owner = owner.upgrade().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                let package = record.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .package.clone();
                let mut message = "binder died for pkg=".to_utf16_vec();
                message.extend(package.as_deref().unwrap_or(&[110, 117, 108, 108]));
                native_framework::native_log_output::info_nullable(
                    native_framework::native_log_output::SYSTEM,
                    Some(&"StatusBarManagerService".to_utf16_vec()), Some(&message))?;
                owner.disable_for_user(0, Some(&record.token), package.as_deref(), user, false)?;
                owner.disable_for_user(0, Some(&record.token), package.as_deref(), user, true)?;
                record.unlink()
            });
            Self {
                user,
                token: token.clone(),
                flags: Mutex::new(Flags { first: 0, second: 0, package: None }),
                recipient,
            }
        })
    }

    fn set_flags(&self, what: i32, second: bool, package: Option<&[u16]>) -> bool {
        let mut state = self.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if second {
            state.second = what;
        } else {
            state.first = what;
        }
        state.package = package.map(<[u16]>::to_vec);
        state.first == 0 && state.second == 0
    }

    fn unlink(&self) -> Result<(), CallbackFailure> {
        self.recipient.unlink(&self.token).map(|_| ()).map_err(|error|
            native_framework::native_binder_failure_sdk::status_to_callback_failure(error.unlink_exception_status()))
    }

    // Service retirement clears the still-enrolled records even when the proxy
    // has accepted or is delivering a death callback.
    pub(super) fn retire(&self) {
        self.recipient.retire_registration(&self.token);
    }
}

impl StatusBarManagerService {
    /// Original Binder overload dispatch, with the current-user read before the
    /// permission check when the caller used the overload without user ID.
    pub(super) fn disable_public(&self, what: i32, token: Option<&SpIBinder>,
        package: Option<&[u16]>, user: Option<i32>, second: bool) -> Result<(), CallbackFailure> {
        let user = user.unwrap_or_else(|| self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).current_user);
        self.disable_for_user(what, token, package, user, second)
    }

    fn disable_for_user(&self, what: i32, token: Option<&SpIBinder>, package: Option<&[u16]>,
        user: i32, second: bool) -> Result<(), CallbackFailure> {
        self.enforce("android.permission.STATUS_BAR")?;
        let _monitor = self.lock.enter();
        let token = token.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        self.disable_locked(0, user, what, token, package, second)
    }

    /// Original global monitor spans manageDisableListLocked, Handler post and
    /// IStatusBar.disable. This couples ordering across the Binder callers.
    pub(super) fn disable_locked(&self, display: i32, user: i32, what: i32, token: &SpIBinder,
        package: Option<&[u16]>, second: bool) -> Result<(), CallbackFailure> {
        let existing = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .disable_records.iter().position(|record| record.user == user && record.token == *token);
        if !token.is_binder_alive() {
            if let Some(index) = existing {
                self.remove_disable_record(index)?;
            }
        } else if let Some(index) = existing {
            let record = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .disable_records[index].clone();
            if record.set_flags(what, second, package) {
                self.remove_disable_record(index)?;
            }
        } else {
            let record = DisableRecord::new(self, user, token);
            if let Err(error) = record.recipient.link_rooted(token, &record) {
                if !error.is_remote_failure() {
                    return Err(native_framework::native_binder_failure_sdk::status_to_callback_failure(
                        error.original_link_exception_status()));
                }
            }
            record.set_flags(what, second, package);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .disable_records.push(record);
        }

        let changed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let (net1, net2) = fields.disabled_for_current_user();
            let state = fields.displays.entry(display).or_default();
            if state.disabled1 == net1 && state.disabled2 == net2 {
                None
            } else {
                state.disabled1 = net1;
                state.disabled2 = net2;
                Some((net1, net2))
            }
        };
        if let Some((net1, net2)) = changed {
            let owner = self.root();
            self.post(move || {
                let delegate = owner.notification_delegate.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                delegate.on_set_disabled(net1)
            })?;
            if let Some(bar) = self.bar() {
                ignore_remote(bar.disable(display, net1, net2))?;
            }
        }
        Ok(())
    }

    fn remove_disable_record(&self, index: usize) -> Result<(), CallbackFailure> {
        let record = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .disable_records.remove(index);
        record.unlink()
    }
}


impl Fields {
    /// Same current-user aggregate for registration and live disable delivery.
    pub(super) fn disabled_for_current_user(&self) -> (i32, i32) {
        let mut first = 0;
        let mut second = 0;
        for record in &self.disable_records {
            if record.user == self.current_user {
                let flags = record.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                first |= flags.first;
                second |= flags.second;
            }
        }
        (first, second)
    }
}
