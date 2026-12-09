// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StorageManagerInternal's two synchronous ProcessList queries (API 34 SMS4358/4715).
//! Policy stays here; Package/Permission/AppOps are queried live, never copied into a UID table.
#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::StorageManagerLifecycle;
use super::super::{ProcessStartSpec, ProcessStorageProfile, ProcessStorageSource};
use binder::{Status, ExceptionCode};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_binder_failure_sdk::status_to_callback_failure;
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeAppOpTarget::NativeAppOpTarget;

impl StorageManagerLifecycle {
    /// IStorageManager.getVolumeList, evaluated on the Binder caller thread. The identity-cleared
    /// block ends before the owner takes mLock and builds Framework StorageVolume values.
    pub(crate) fn get_volume_list(&self, user_id: i32, calling_package: Option<&str>, flags: i32)
        -> Result<Vec<native_framework::native_storage_listener_client::FrameworkStorageVolumeValue>, CallbackFailure> {
        let uid = native_framework::native_binder_process::BinderTransactionContext::capture().calling_uid() as i32;
        let calling_user_id = uid / 100_000;
        if uid != 1000 {
            let pm = self.producer.package_manager_internal()
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            if !pm.is_same_app(calling_package, uid, calling_user_id)
                .map_err(status_to_callback_failure)? {
                return Err(native_framework::native_throwable_sdk::security_message(
                    Some(&"callingPackage does not match UID".to_utf16_vec())));
            }
        }
        if calling_user_id != user_id {
            self.producer.context().enforce_calling_or_self_permission(
                "android.permission.INTERACT_ACROSS_USERS",
                Some("Need INTERACT_ACROSS_USERS to get volumes for another user"))
                .map_err(status_to_callback_failure)?;
        }
        let caller_is_media_store = self.endpoint.media_store_app_id() == Some((uid % 100_000) as u32);
        if flags & (1 << 12) != 0 {
            // The shared-profile permission/visibility branch must be completed with its real
            // Package, User, and Storage authorities before it can return any volume.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Storage getVolumeList shared-profile branch is unfinished")));
        }
        let system_user_unlocked = self.producer.system_user_unlocked();
        let (user_is_demo, storage_permission, user_key_unlocked) = {
            let _identity = BinderCallingIdentity::clear();
            let user_manager = native_user_manager_internal_client::UserManagerInternal::get()
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            let demo = user_manager.user_info_is_demo(user_id).map_err(status_to_callback_failure)?
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            let permission = self.has_external_storage_for_volume_list(uid, calling_package)
                .map_err(status_to_callback_failure)?;
            let unlocked = self.producer.local_user_key_unlocked(user_id)
                .map_err(status_to_callback_failure)?;
            (demo, permission, unlocked)
        };
        self.producer.get_volume_list(super::super::vold_listener::VolumeListBuildRequest {
            user_id, flags, caller_is_media_store, system_user_unlocked, user_is_demo,
            user_key_unlocked, storage_permission,
        })
    }

    /// StorageManagerInternal.hasExternalStorage in getVolumeList's identity-cleared block.
    /// System UID bypasses Package/AppOps; only the original RemoteException branch returns
    /// MOUNT_EXTERNAL_NONE. Other authority failures remain errors.
    fn has_external_storage_for_volume_list(&self, uid: i32, package: Option<&str>)
        -> binder::Result<bool> {
        if uid == 1000 { return Ok(true); }
        match self.mount_mode_inner(uid, package) {
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(false),
            result => result.map(|mode| mode != super::super::MOUNT_EXTERNAL_NONE),
        }
    }

    fn package_service(&self) -> binder::Result<binder::Strong<dyn super::StoragePackageService>> {
        super::lock_unpoisoned(&self.services).0.clone().ok_or_else(||
            Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("Storage mIPackageManager is null")))
    }

    pub(super) fn check_storage_op(&self, code: i32, uid: i32, package: &str) -> binder::Result<i32> {
        let service = super::lock_unpoisoned(&self.services).1.clone().ok_or_else(||
            Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("Storage mIAppOpsService is null")))?;
        service.checkOperation(code, &NativeAppOpTarget {
            uid, packageName: Some(package.to_owned()), attributionTag: None,
        }, false)
    }

    fn mount_mode_inner(&self, uid: i32, package: Option<&str>) -> binder::Result<i32> {
        let app_id = uid % 100_000;
        if (90_000..=99_999).contains(&app_id) || (20_000..=29_999).contains(&app_id) {
            return Ok(super::super::MOUNT_EXTERNAL_NONE);
        }
        let packages = self.package_service()?.r#getPackagesForUid(uid)?;
        let Some(first) = packages.first() else { return Ok(super::super::MOUNT_EXTERNAL_NONE); };
        let package = package.unwrap_or(&first.packageName);
        {
            let _identity = BinderCallingIdentity::clear();
            if self.package_local.is_instant_app(package, (uid / 100_000) as u32)? {
                return Ok(super::super::MOUNT_EXTERNAL_NONE);
            }
        }
        // Original volatile provider fields have -1/absent defaults; no all-provider gate.
        if self.endpoint.owner.snapshots.load().providers.media_store == Some(app_id as u32) {
            return Ok(super::super::MOUNT_EXTERNAL_PASS_THROUGH);
        }
        if self.endpoint.owner.snapshots.load().providers.downloads == Some(app_id as u32)
            || self.endpoint.owner.snapshots.load().providers.external_storage_documents == Some(app_id as u32) {
            return Ok(super::super::MOUNT_EXTERNAL_ANDROID_WRITABLE);
        }
        let pm = self.package_service()?;
        if pm.r#checkUidPermission("android.permission.ACCESS_MTP", uid)? == 0
            && pm.r#getApplicationInfo(package, 0, uid / 100_000)?
                .map_or(false, |info| info.signedWithPlatformKey) {
            return Ok(super::super::MOUNT_EXTERNAL_ANDROID_WRITABLE);
        }
        let install = pm.r#checkUidPermission("android.permission.INSTALL_PACKAGES", uid)? == 0;
        let mut install_op = false;
        // AOSP checks AppOps even when INSTALL_PACKAGES is granted; short-circuit only after
        // the first allowed op, in the Package owner membership order.
        for candidate in packages {
            if self.check_storage_op(66, uid, &candidate.packageName)? == 0 {
                install_op = true;
                break;
            }
        }
        Ok(if install || install_op { super::super::MOUNT_EXTERNAL_INSTALLER }
            else { super::super::MOUNT_EXTERNAL_DEFAULT })
    }

    pub(super) fn mount_mode(&self, uid: i32, package: &str) -> binder::Result<i32> {
        match self.mount_mode_inner(uid, Some(package)) {
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) =>
                Ok(super::super::MOUNT_EXTERNAL_NONE),
            result => result,
        }
    }

    pub(super) fn external_access_inner(&self, uid: i32, package: &str) -> binder::Result<bool> {
        let mode = self.check_storage_op(92, uid, package)?;
        if mode == 3 {
            Ok(self.package_service()?.r#checkUidPermission("android.permission.MANAGE_EXTERNAL_STORAGE", uid)? == 0)
        } else { Ok(mode == 0) }
    }
}

impl ProcessStorageSource for StorageManagerLifecycle {
    fn media_store_authority_process_name(&self) -> Result<Option<String>, CallbackFailure> {
        Ok(self.endpoint.owner.snapshots.load().media_store_authority_process_name.clone())
    }
    fn storage_profile(&self, spec: &ProcessStartSpec)
        -> Result<ProcessStorageProfile, native_framework::native_handler_runtime::CallbackFailure> {
        let uid = i32::try_from(spec.start_uid).map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "Storage UID exceeds Android range")))?;
        let mount_external = self.mount_mode(uid, &spec.package_name)
            .map_err(status_to_callback_failure)?;
        // This second query is not conditional on the selected mount mode, including SDK sandbox.
        let external_storage_access = match self.external_access_inner(uid, &spec.package_name) {
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                let failure = status_to_callback_failure(error);
                let tag = format!("Failed to check MANAGE_EXTERNAL_STORAGE access for {}",
                    spec.package_name).to_utf16_vec();
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5, &tag, &[],
                    native_framework::native_throwable_sdk::borrowed_readout(&failure)
                        .ok_or_else(|| failure.clone())?) }
                    .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                false
            }
            result => result.map_err(status_to_callback_failure)?,
        };
        Ok(ProcessStorageProfile { mount_external, external_storage_access })
    }
}
