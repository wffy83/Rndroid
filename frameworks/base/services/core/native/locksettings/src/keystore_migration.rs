// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! LockSettingsService.migrateOldData, using the real Keystore maintenance AIDL.
use super::LockSettingsService;
use crate::locksettings_storage::synthetic_password_manager::SyntheticPasswordManager;
use android_security_maintenance::aidl::android::security::maintenance::IKeystoreMaintenance::IKeystoreMaintenance;
use android_system_keystore2::aidl::android::system::keystore2::{
    Domain::Domain, KeyDescriptor::KeyDescriptor, ResponseCode::ResponseCode,
};
use binder::FromIBinder;
use native_framework::native_binder_death::failure::status_to_callback_failure;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_throwable_sdk::null_pointer_failure;
use native_utf16::EncodeUtf16 as _;

const TAG: &str = "LockSettingsService";
const KEYSTORE_LOG_TAG: &str = "SyntheticPasswordCrypto";

impl LockSettingsService {
    pub(in crate::locksettings_storage) fn migrate_old_key_namespaces(&self) -> Result<(), CallbackFailure> {
        let marker = "migrated_keystore_namespace".to_utf16_vec();
        self.check_database_read_permission(Some(&marker), 0).map_err(status_to_callback_failure)?;
        let storage = self.storage();
        if storage.get_string(Some(&marker), None, 0).map_err(CallbackFailure::new)?.is_some() {
            return Ok(());
        }
        let fields = self.fields.get().ok_or_else(null_pointer_failure)?;
        let users = fields._user_manager.as_ref().ok_or_else(null_pointer_failure)?;
        let mut success = true;
        {
            let _monitor = fields._synthetic_passwords.monitor().enter();
            // SyntheticPasswordManager enumerates every user's SP state before
            // it migrates the keys. Preserve the independent profile-key pass.
            let all_users = users.users().map_err(status_to_callback_failure)?;
            let mut protectors_by_user = std::collections::BTreeMap::new();
            for user in all_users {
                protectors_by_user.insert(user.id, storage.list_synthetic_password_protectors(
                    user.id, "spblob").map_err(CallbackFailure::new)?);
            }
            for protectors in protectors_by_user.values() {
                for id in protectors {
                    success &= migrate_lock_settings_key(SyntheticPasswordManager::protector_alias(*id));
                }
            }
        }
        for user in users.users().map_err(status_to_callback_failure)? {
            if !self.is_credential_sharable_with_parent(fields, user.id)? {
                continue;
            }
            let separate = {
                let _guard = self._separate_challenge_lock.enter();
                storage.get_boolean(Some(&"lockscreen.profilechallenge".to_utf16_vec()), false,
                    user.id).map_err(CallbackFailure::new)?
            };
            if !separate {
                success &= migrate_lock_settings_key(format!("profile_key_name_encrypt_{}", user.id));
                success &= migrate_lock_settings_key(format!("profile_key_name_decrypt_{}", user.id));
            }
        }
        if success {
            self.context().enforce_calling_or_self_permission(
                "android.permission.ACCESS_KEYGUARD_SECURE_STORAGE", Some("LockSettingsWrite"))
                .map_err(status_to_callback_failure)?;
            storage.write_key_value(Some(&marker), Some(&"true".to_utf16_vec()), 0)
                .map_err(CallbackFailure::new)?;
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                TAG, "Migrated keys to LSS namespace");
        } else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                TAG, "Failed to migrate keys to LSS namespace");
        }
        Ok(())
    }
}

fn migrate_lock_settings_key(alias: String) -> bool {
    let source = KeyDescriptor { domain: Domain::APP, nspace: -1,
        alias: Some(alias.clone()), blob: None };
    let destination = KeyDescriptor { domain: Domain::SELINUX, nspace: 103,
        alias: Some(alias), blob: None };
    let result = maintenance().and_then(|owner| owner.migrateKeyNamespace(&source, &destination));
    let message = match result {
        Ok(()) => return true,
        Err(error) if error.exception_code() == binder::ExceptionCode::SERVICE_SPECIFIC
            && error.service_specific_error() == ResponseCode::KEY_NOT_FOUND.0 => "Key does not exist",
        Err(error) if error.exception_code() == binder::ExceptionCode::SERVICE_SPECIFIC
            && error.service_specific_error() == ResponseCode::INVALID_ARGUMENT.0 => "Key already exists",
        Err(error) => {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                KEYSTORE_LOG_TAG, &format!("Failed to migrate key: {error}"));
            return false;
        }
    };
    native_framework::native_log_output::info(
        native_framework::native_log_output::SYSTEM, KEYSTORE_LOG_TAG, message);
    true
}

fn maintenance() -> binder::Result<binder::Strong<dyn IKeystoreMaintenance>> {
    use binder::unstable_api::{AIBinder, new_spibinder};
    extern "C" { fn AServiceManager_checkService(name: *const std::ffi::c_char) -> *mut AIBinder; }
    let binder = unsafe { new_spibinder(AServiceManager_checkService(
        b"android.security.maintenance\0".as_ptr().cast())) }
        .ok_or_else(|| binder::Status::from(binder::StatusCode::NAME_NOT_FOUND))?;
    <dyn IKeystoreMaintenance>::try_from(binder).map_err(Into::into)
}
