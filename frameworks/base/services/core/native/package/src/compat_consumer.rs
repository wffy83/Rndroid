// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned application facts consumed by PlatformCompat.

use super::PackageSnapshotAuthority;
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_platform_compat_runtime::{CompatApplication, CompatPackageSource};

/// The PackageManagerInternal view uses the same live dependencies as Package's Binder facade.
pub(crate) struct NativeCompatPackageSource {
    pub authority: PackageSnapshotAuthority,
    pub metadata: super::package_binder::MetadataSources,
}

const APPLICATION_FLAG_DEBUGGABLE: u32 = 1 << 1;

impl PackageSnapshotAuthority {
    fn compat_application_locked(
        snapshot: &super::PackageSnapshot,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<CompatApplication>, String> {
        let Some(setting) = snapshot.settings.package(package_name) else {
            return Ok(None);
        };
        if !snapshot
            .user_states
            .state(user_id, package_name)
            .map_or(false, |state| state.installed)
        {
            return Ok(None);
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for PlatformCompat".to_owned()
        })?;
        let manifest = manifests.package(package_name).ok_or_else(|| {
            format!("active package {package_name:?} has no reconciled manifest for PlatformCompat")
        })?;
        let user_base = user_id
            .checked_mul(PER_USER_RANGE)
            .ok_or_else(|| format!("Android user {user_id} UID range overflows"))?;
        let uid = user_base
            .checked_add(setting.app_id())
            .ok_or_else(|| format!("package {package_name:?} UID overflows"))?;
        Ok(Some(CompatApplication {
            uid: i32::try_from(uid)
                .map_err(|_| format!("package {package_name:?} UID {uid} exceeds Android range"))?,
            package_name: package_name.to_owned(),
            target_sdk_version: manifest.target_sdk_version,
            version_code: setting.version_code(),
            debuggable: setting.public_flags() & APPLICATION_FLAG_DEBUGGABLE != 0
                || manifest.debuggable,
        }))
    }
}

impl CompatPackageSource for NativeCompatPackageSource {
    fn application(
        &self,
        package_name: Option<&[u16]>,
        user_id: i32,
    ) -> binder::Result<Option<CompatApplication>> {
        let Some(query) = super::package_binder::lookup_application_info_utf16(
            &self.authority, &self.metadata, package_name, 0, unsafe { libc::getuid() } as i32, user_id)?
            else { return Ok(None); };
        let incomplete = || {
            binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some("Package ApplicationInfo selected state unavailable"),
            )
        };
        let setting = query
            .snapshot
            .state
            .settings
            .package(&query.name)
            .ok_or_else(incomplete)?;
        let manifest = query
            .snapshot
            .state
            .manifests
            .as_ref()
            .and_then(|manifests| manifests.package(&query.name))
            .ok_or_else(incomplete)?;
        // PackageInfoUtils.initForUser/UserHandle.getUid uses Java int arithmetic. The original
        // framework fallback returns its retained system ApplicationInfo, not a target-user copy.
        let uid = if query.framework_fallback {
            setting.app_id() as i32
        } else {
            user_id
                .wrapping_mul(PER_USER_RANGE as i32)
                .wrapping_add((setting.app_id() % PER_USER_RANGE) as i32)
        };
        Ok(Some(CompatApplication {
            uid,
            package_name: if manifest.static_shared_library {
                manifest.manifest_package_name.clone()
            } else {
                manifest.package_name.clone()
            },
            target_sdk_version: manifest.target_sdk_version,
            version_code: manifest.version_code,
            debuggable: manifest.debuggable,
        }))
    }

    fn application_any_user(
        &self,
        package_name: &str,
    ) -> Result<Option<CompatApplication>, String> {
        let snapshot = self
            .authority
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        for user_id in snapshot.user_states.user_ids() {
            if let Some(application) = PackageSnapshotAuthority::compat_application_locked(
                &snapshot,
                package_name,
                user_id,
            )? {
                return Ok(Some(application));
            }
        }
        Ok(None)
    }
}
