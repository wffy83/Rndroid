// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Runtime UID ownership needed by PackageManager identity queries.
//!
//! SDK sandbox UIDs and the active hotword isolated UID are not ordinary package appIds. Android
//! 14 rewrites them from Package/Activity/VoiceInteraction owner state before looking in Settings.

use std::collections::BTreeMap;
use std::fmt;

const PER_USER_RANGE: i32 = 100_000;
const FIRST_SDK_SANDBOX_UID: i32 = 20_000;
const LAST_SDK_SANDBOX_UID: i32 = 29_999;
const FIRST_APP_ZYGOTE_ISOLATED_UID: i32 = 90_000;
const LAST_APP_ZYGOTE_ISOLATED_UID: i32 = 98_999;
const FIRST_ISOLATED_UID: i32 = 99_000;
const LAST_ISOLATED_UID: i32 = 99_999;

/// Mutable-at-owner-boundaries UID mappings snapshotted for Package queries.
#[derive(Clone, Debug, Default)]
pub struct UidOwnerRegistry {
    sdk_sandbox_package_uid: Option<i32>,
    sdk_sandbox_package_name: Option<String>,
    isolated_owners: BTreeMap<i32, i32>,
    hotword_detection_uid: Option<i32>,
}

impl UidOwnerRegistry {
    /// Sets the UID of the unique system package implementing `SdkSandboxService`.
    pub fn set_sdk_sandbox_package_uid(&mut self, uid: i32) -> Result<(), UidOwnerError> {
        if uid < 0 || is_sdk_sandbox_uid(uid) || is_isolated_uid(uid) {
            return Err(UidOwnerError::InvalidOwnerUid(uid));
        }
        self.sdk_sandbox_package_uid = Some(uid);
        self.sdk_sandbox_package_name = None;
        Ok(())
    }

    /// Sets the exact package selected by PackageManager for `SdkSandboxService`.
    pub fn set_sdk_sandbox_package(
        &mut self,
        package_name: impl Into<String>,
        uid: i32,
    ) -> Result<(), UidOwnerError> {
        let package_name = package_name.into();
        if package_name.is_empty() {
            return Err(UidOwnerError::EmptySdkSandboxPackage);
        }
        self.set_sdk_sandbox_package_uid(uid)?;
        self.sdk_sandbox_package_name = Some(package_name);
        Ok(())
    }

    /// Exact SDK sandbox service package used by `ComputerEngine.isCallerSameApp`.
    pub fn sdk_sandbox_package_name(&self) -> Option<&str> {
        self.sdk_sandbox_package_name.as_deref()
    }

    /// Returns `ComputerEngine.getBaseSdkSandboxUid()`'s Package-selected appId.
    ///
    /// Callers which mirror `getPackagesForUid` must retain the input UID's user before using
    /// this value: AOSP replaces only the UID used to derive the appId, not the queried user.
    /// This deliberately does not apply the hotword isolated-UID rewrite used by
    /// `getNamesForUids`.
    pub fn base_sdk_sandbox_uid(&self) -> Result<i32, UidOwnerError> {
        self.sdk_sandbox_package_uid
            .ok_or(UidOwnerError::MissingSdkSandboxPackage)
    }

    /// Adds the owner assigned by ActivityManager when an isolated process is created.
    pub fn add_isolated_uid(
        &mut self,
        isolated_uid: i32,
        owner_uid: i32,
    ) -> Result<(), UidOwnerError> {
        if !is_isolated_uid(isolated_uid) {
            return Err(UidOwnerError::NotIsolated(isolated_uid));
        }
        if owner_uid < 0 || is_isolated_uid(owner_uid) {
            return Err(UidOwnerError::InvalidOwnerUid(owner_uid));
        }
        self.isolated_owners.insert(isolated_uid, owner_uid);
        Ok(())
    }

    /// Removes ActivityManager's ownership record when the isolated process dies.
    pub fn remove_isolated_uid(&mut self, isolated_uid: i32) -> bool {
        self.isolated_owners.remove(&isolated_uid).is_some()
    }

    /// Sets or clears the isolated UID currently used by HotwordDetectionService.
    pub fn set_hotword_detection_uid(&mut self, uid: Option<i32>) -> Result<(), UidOwnerError> {
        if let Some(uid) = uid {
            if !is_isolated_uid(uid) {
                return Err(UidOwnerError::NotIsolated(uid));
            }
        }
        self.hotword_detection_uid = uid;
        Ok(())
    }

    /// Maps only VoiceInteractionManager's active hotword isolated UID to its AMS owner.
    ///
    /// AOSP leaves the UID unchanged when VoiceInteraction has no active identity or AMS no
    /// longer has the corresponding isolated-owner record.
    pub fn resolve_hotword_uid(&self, uid: i32) -> i32 {
        if self.hotword_detection_uid == Some(uid) {
            self.isolated_owners.get(&uid).copied().unwrap_or(uid)
        } else {
            uid
        }
    }

    /// Rewrites a UID passed to `getNamesForUids` exactly as `ComputerEngine` does.
    ///
    /// Any SDK sandbox UID maps to the unique SDK sandbox service package UID. Only the active
    /// hotword provider maps through ActivityManager's isolated-owner table; other isolated UIDs
    /// remain unresolvable. A missing hotword owner is logged by AOSP and leaves the UID unchanged.
    pub fn normalize_name_query_uid(&self, uid: i32) -> Result<i32, UidOwnerError> {
        if is_sdk_sandbox_uid(uid) {
            return self
                .sdk_sandbox_package_uid
                .ok_or(UidOwnerError::MissingSdkSandboxPackage);
        }
        if is_isolated_uid(uid) {
            return Ok(self.resolve_hotword_uid(uid));
        }
        Ok(uid)
    }

    /// Resolves an isolated Binder caller to its owning app for Package visibility checks.
    pub fn normalize_calling_uid(&self, uid: i32) -> Result<i32, UidOwnerError> {
        if is_isolated_uid(uid) {
            return self
                .isolated_owners
                .get(&uid)
                .copied()
                .ok_or(UidOwnerError::MissingIsolatedOwner(uid));
        }
        Ok(uid)
    }
}

/// Returns the Android appId portion using Java's signed remainder behavior.
pub fn app_id(uid: i32) -> i32 {
    uid % PER_USER_RANGE
}

/// Whether a full UID falls in Android's per-user SDK sandbox range.
pub fn is_sdk_sandbox_uid(uid: i32) -> bool {
    matches!(app_id(uid), FIRST_SDK_SANDBOX_UID..=LAST_SDK_SANDBOX_UID)
}

/// Whether a full UID falls in either isolated-process range.
pub fn is_isolated_uid(uid: i32) -> bool {
    matches!(
        app_id(uid),
        FIRST_APP_ZYGOTE_ISOLATED_UID..=LAST_APP_ZYGOTE_ISOLATED_UID
            | FIRST_ISOLATED_UID..=LAST_ISOLATED_UID
    )
}

/// Invalid or incomplete cross-owner UID state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UidOwnerError {
    /// SDK sandbox service discovery has not completed.
    MissingSdkSandboxPackage,
    /// ActivityManager has no owner for an isolated Binder caller.
    MissingIsolatedOwner(i32),
    /// An operation requiring an isolated UID received an ordinary UID.
    NotIsolated(i32),
    /// An owner UID was negative, isolated, or in the SDK sandbox range.
    InvalidOwnerUid(i32),
    /// PackageManager's SDK sandbox service resolution returned an empty package name.
    EmptySdkSandboxPackage,
}

impl fmt::Display for UidOwnerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSdkSandboxPackage => {
                write!(formatter, "SDK sandbox package UID has not been discovered")
            }
            Self::MissingIsolatedOwner(uid) => {
                write!(formatter, "no owner UID found for isolated UID {uid}")
            }
            Self::NotIsolated(uid) => write!(formatter, "UID {uid} is not isolated"),
            Self::InvalidOwnerUid(uid) => write!(formatter, "UID {uid} cannot own a sandbox"),
            Self::EmptySdkSandboxPackage => write!(formatter, "SDK sandbox package name is empty"),
        }
    }
}

impl std::error::Error for UidOwnerError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdk_sandbox_query_maps_to_service_package_not_client_app() {
        let mut owners = UidOwnerRegistry::default();
        owners
            .set_sdk_sandbox_package("com.android.sdksandbox", 10_107)
            .unwrap();
        assert_eq!(
            owners.sdk_sandbox_package_name(),
            Some("com.android.sdksandbox")
        );
        assert_eq!(owners.normalize_name_query_uid(20_042).unwrap(), 10_107);
        assert_eq!(owners.normalize_name_query_uid(1_020_042).unwrap(), 10_107);
    }

    #[test]
    fn only_active_hotword_isolated_uid_maps_to_owner() {
        let mut owners = UidOwnerRegistry::default();
        owners.add_isolated_uid(99_123, 10_042).unwrap();
        owners.add_isolated_uid(1_099_124, 1_010_043).unwrap();
        owners.set_hotword_detection_uid(Some(99_123)).unwrap();

        assert_eq!(owners.normalize_name_query_uid(99_123).unwrap(), 10_042);
        assert_eq!(owners.resolve_hotword_uid(99_123), 10_042);
        assert_eq!(
            owners.normalize_name_query_uid(1_099_124).unwrap(),
            1_099_124
        );
        assert_eq!(owners.resolve_hotword_uid(1_099_124), 1_099_124);
        assert_eq!(owners.normalize_calling_uid(1_099_124).unwrap(), 1_010_043);
        owners.remove_isolated_uid(99_123);
        assert_eq!(owners.normalize_name_query_uid(99_123).unwrap(), 99_123);
        assert_eq!(owners.resolve_hotword_uid(99_123), 99_123);
        assert_eq!(
            owners.normalize_calling_uid(99_123),
            Err(UidOwnerError::MissingIsolatedOwner(99_123))
        );
    }

    #[test]
    fn validates_owner_boundaries_and_signed_uid_math() {
        let mut owners = UidOwnerRegistry::default();
        assert_eq!(app_id(-1), -1);
        assert!(!is_sdk_sandbox_uid(-1));
        assert_eq!(
            owners.add_isolated_uid(10_042, 10_043),
            Err(UidOwnerError::NotIsolated(10_042))
        );
        assert_eq!(
            owners.add_isolated_uid(99_123, 99_124),
            Err(UidOwnerError::InvalidOwnerUid(99_124))
        );
        assert_eq!(
            owners.normalize_name_query_uid(20_042),
            Err(UidOwnerError::MissingSdkSandboxPackage)
        );
    }
}
