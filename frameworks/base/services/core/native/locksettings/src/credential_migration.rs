// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! LockSettingsService's post-AMS synthetic password and CE protection sequence.
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

use super::{Fields, LockSettingsService, LockSettingsUnlockDiagnostic, LockSettingsUnlockReady};
use crate::locksettings_storage::synthetic_password_manager::{SpUnlockError, SyntheticPassword};
use native_framework::native_binder_death::failure::status_to_callback_failure;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_throwable_sdk as throwable;
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;

const CURRENT_PROTECTOR: &str = "sp-handle";
const PREVIOUS_PROTECTOR: &str = "prev-sp-handle";
const LAST_CHANGED: &str = "sp-handle-ts";
const USER_SERIAL_NUMBER: &str = "serial-number";
const MIGRATED_ALL_USERS: &str = "migrated_all_users_to_sp_and_bound_ce";

impl LockSettingsService {
    pub(in crate::locksettings_storage) fn migrate_alive_users_to_synthetic_password(self: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        let fields = self.fields.get().ok_or_else(throwable::null_pointer_failure)?;
        if self.read_boot_setting(MIGRATED_ALL_USERS, 0)?.is_some() { return Ok(()); }
        let manager = fields._user_manager.as_ref().ok_or_else(throwable::null_pointer_failure)?;
        let users = manager.get_alive_users().map_err(status_to_callback_failure)?;
        for user in users {
            self.remove_state_for_reused_user(user.id, user.serialNumber)?;
            self.migrate_user_to_synthetic_password(fields, user.id)?;
        }
        self.write_boot_setting(MIGRATED_ALL_USERS, "true", 0)
    }

    fn migrate_user_to_synthetic_password(self: &Arc<Self>, fields: &Fields, user: i32)
        -> Result<(), CallbackFailure> {
        let _guard = fields._synthetic_passwords.monitor().enter();
        let protector = self.read_boot_long(CURRENT_PROTECTOR, user)?.unwrap_or(0);
        let credential = fields._synthetic_passwords.credential_type(protector, user)
            .map_err(SpUnlockError::into_callback_failure)?;
        if credential != -1 {
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
                "LockSettingsService", &format!("User {user} is secured; no migration needed"));
            return Ok(());
        }
        if protector == 0 {
            log_info(&format!("Migrating unsecured user {user} to SP-based credential"));
            return self.initialize_synthetic_password(fields, user);
        }
        log_info(&format!("Existing unsecured user {user} has a synthetic password; re-encrypting CE key"));
        let gatekeeper = self.gatekeeper_service()
            .map_err(|failure| CallbackFailure::new(LockSettingsUnlockReady(failure)))?;
        let password = fields._synthetic_passwords.unlock_lskf_none(gatekeeper.as_ref(), protector, user)
            .map_err(SpUnlockError::into_callback_failure)?;
        self.set_user_key_protection(fields, user, &password)
    }

    pub(in crate::locksettings_storage) fn initialize_created_user(self: &Arc<Self>, user: i32, serial: i32)
        -> Result<(), CallbackFailure> {
        self.remove_state_for_reused_user(user, serial)?;
        log_info(&format!("Creating locksettings state for user {user}"));
        let fields = self.fields.get().ok_or_else(throwable::null_pointer_failure)?;
        let _guard = fields._synthetic_passwords.monitor().enter();
        self.initialize_synthetic_password(fields, user)
    }

    fn initialize_synthetic_password(self: &Arc<Self>, fields: &Fields, user: i32)
        -> Result<(), CallbackFailure> {
        log_info(&format!("Initializing synthetic password for user {user}"));
        if self.read_boot_long(CURRENT_PROTECTOR, user)?.unwrap_or(0) != 0 {
            return Err(throwable::illegal_state_message(Some(
                &"Cannot reinitialize SP".to_utf16_vec())));
        }
        // A provisioned device can require clearing the previous FRP credential
        // via the original persistent-data-block owner. Until that path is
        // paired, do not publish a new protector that implies it has run.
        let frp = native_framework::native_framework_service_manager::get_service(
            "persistent_data_block").map_err(CallbackFailure::new)?;
        if frp.is_some() && fields.lock_settings_settings.device_provisioned()
            .map_err(|error| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, error)))? {
            return Err(CallbackFailure::new(LockSettingsUnlockDiagnostic(
                "SyntheticPasswordManager FRP credential synchronization is not paired")));
        }
        self.gatekeeper_service()
            .map_err(|failure| CallbackFailure::new(LockSettingsUnlockReady(failure)))?;
        let (protector, password) = fields._synthetic_passwords.create_unsecured_protector(user)
            .map_err(SpUnlockError::into_callback_failure)?;

        self.write_boot_setting(CURRENT_PROTECTOR, &protector.to_string(), user)?;
        self.write_boot_setting(PREVIOUS_PROTECTOR, "0", user)?;
        let now = native_framework::native_system_clock_client::current_time_micro() / 1_000;
        self.write_boot_setting(LAST_CHANGED, &now.to_string(), user)?;
        self.set_user_key_protection(fields, user, &password)?;
        self.on_synthetic_password_known(user, &password, true)?;
        log_info(&format!("Successfully initialized synthetic password for user {user}"));
        Ok(())
    }

    fn set_user_key_protection(&self, fields: &Fields, user: i32, password: &SyntheticPassword)
        -> Result<(), CallbackFailure> {
        let secret = password.derive_subkey(b"fbe-key")
            .map_err(SpUnlockError::into_callback_failure)?;
        let _identity = BinderCallingIdentity::clear();
        let mount = fields._storage_manager.clone().ok_or_else(throwable::null_pointer_failure)?;
        native_framework::native_storage_listener_client::set_user_key_protection(mount, user,
            secret.bytes()).map_err(|failure| {
                let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&failure);
                let original = status_to_callback_failure(failure);
                if remote {
                    if let Some(cause) = throwable::retained_cause(&original) {
                        if !cause.readout.context.is_null() {
                            return throwable::illegal_state_message_cause(
                                Some(&format!("Failed to protect CE key for user {user}").to_utf16_vec()), cause);
                        }
                        if let Some(release) = cause.release { unsafe { release(cause.context); } }
                    }
                }
                original
            })
    }

    fn remove_state_for_reused_user(&self, user: i32, serial: i32) -> Result<(), CallbackFailure> {
        if user == 0 { return Ok(()); }
        let stored = self.read_boot_long(USER_SERIAL_NUMBER, user)?.unwrap_or(-1);
        if stored == i64::from(serial) { return Ok(()); }
        if stored != -1 {
            log_info(&format!("Removing stale state for reused userId {user} (serial {stored} => {serial})"));
            self.remove_user_security_state(user)?;
        }
        self.write_boot_setting(USER_SERIAL_NUMBER, &serial.to_string(), user)
    }

    pub(in crate::locksettings_storage) fn remove_user_security_state(&self, _user: i32) -> Result<(), CallbackFailure> {
        // Original removal includes enrolled biometrics, escrow, strong-auth,
        // GateKeeper SID, Keystore state and storage in that order. A failed
        // removal must retain the serial record and block reinitialization.
        Err(CallbackFailure::new(LockSettingsUnlockDiagnostic(
            "LockSettings removal of previous user security state is not paired")))
    }

    fn read_boot_setting(&self, key: &str, user: i32) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let key = key.to_utf16_vec();
        self.check_database_read_permission(Some(&key), user).map_err(status_to_callback_failure)?;
        self.storage().get_string(Some(&key), None, user)
            .map_err(|error| error.into_callback_failure())
    }

    fn read_boot_long(&self, key: &str, user: i32) -> Result<Option<i64>, CallbackFailure> {
        let Some(value) = self.read_boot_setting(key, user)?.filter(|value| !value.is_empty())
            else { return Ok(None); };
        native_decimal_parse::i64_from_utf16(&value).map(Some).ok_or_else(|| {
            let mut message = "For input string: \"".to_utf16_vec();
            message.extend_from_slice(&value);
            message.push(u16::from(b'"'));
            throwable::number_format_message(Some(&message))
        })
    }

    fn write_boot_setting(&self, key: &str, value: &str, user: i32) -> Result<(), CallbackFailure> {
        self.context().enforce_calling_or_self_permission(
            "android.permission.ACCESS_KEYGUARD_SECURE_STORAGE", Some("LockSettingsWrite"))
            .map_err(status_to_callback_failure)?;
        self.storage().write_key_value(Some(&key.to_utf16_vec()), Some(&value.to_utf16_vec()), user)
            .map_err(|error| error.into_callback_failure())
    }
}

fn log_info(message: &str) {
    native_framework::native_log_output::info(
        native_framework::native_log_output::SYSTEM, "LockSettingsService", message);
}
