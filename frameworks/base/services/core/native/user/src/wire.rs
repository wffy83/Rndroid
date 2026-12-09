// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Validated parcel conversion for the coarse Native User Binder surface.
//!
//! This module deliberately has no policy of its own.  It only rejects values that cannot be
//! represented by the User state owner; caller identity, permissions, cross-user checks and
//! lifecycle sequencing remain in `service`.

use super::{UserCreateRequest, UserRemovalRequest};
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserCreateRequest::NativeUserCreateRequest as AidlUserCreateRequest;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserLifecycleRequest::NativeUserLifecycleRequest as AidlUserLifecycleRequest;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserRecord::NativeUserRecord as AidlUserRecord;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserRemovalRequest::NativeUserRemovalRequest as AidlUserRemovalRequest;

/// Binder-neutral lifecycle handoff.  The stage remains an explicit closed set in the Binder
/// adapter so a newly added native stage cannot be accidentally accepted by an older host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserLifecycleRequest {
    pub stage: i32,
    pub user_id: i32,
}

pub fn create_request_from_aidl(
    value: &AidlUserCreateRequest,
) -> Result<UserCreateRequest, String> {
    if value.r#userType.is_empty() {
        return Err("userType must not be empty".to_owned());
    }
    let flags = u32::try_from(value.r#flags)
        .map_err(|_| format!("flags {} must be non-negative", value.r#flags))?;
    if value
        .r#disallowedPackages
        .iter()
        .any(|package| package.is_empty())
    {
        return Err("disallowedPackages must not contain an empty package name".to_owned());
    }
    Ok(UserCreateRequest {
        name: value.r#name.clone(),
        user_type: value.r#userType.clone(),
        flags,
        parent_id: value.r#parentId,
        pre_create: value.r#preCreate,
        disallowed_packages: value.r#disallowedPackages.clone(),
    })
}

pub fn removal_request_from_aidl(
    value: &AidlUserRemovalRequest,
) -> Result<UserRemovalRequest, String> {
    if value.r#userId < 0 {
        return Err(format!("userId {} must be non-negative", value.r#userId));
    }
    Ok(UserRemovalRequest {
        user_id: value.r#userId,
        current_user_id: value.r#currentUserId,
        target_user_id: value.r#targetUserId,
        remove_when_possible: value.r#removeWhenPossible,
        override_device_policy: value.r#overrideDevicePolicy,
    })
}

pub fn lifecycle_request_from_aidl(
    value: &AidlUserLifecycleRequest,
) -> Result<UserLifecycleRequest, String> {
    if value.r#userId < 0 {
        return Err(format!("userId {} must be non-negative", value.r#userId));
    }
    Ok(UserLifecycleRequest {
        stage: value.r#stage,
        user_id: value.r#userId,
    })
}

pub fn record_to_aidl(value: &crate::native_user_state::UserRecord) -> AidlUserRecord {
    // API-34 user flags occupy the low bits of an `int`; the state owner validates flags before
    // persisting them, so this transport conversion cannot lose information.
    AidlUserRecord {
        r#id: value.id,
        r#serialNumber: value.serial_number,
        r#name: value.name.clone(),
        r#flags: value.flags as i32,
        r#userType: value.user_type.clone(),
        r#creationTimeMillis: value.creation_time_millis,
        r#lastLoggedInTimeMillis: value.last_logged_in_time_millis,
        r#lastEnteredForegroundTimeMillis: value.last_entered_foreground_time_millis,
        r#profileGroupId: value.profile_group_id,
        r#profileBadge: value.profile_badge,
        r#restrictedProfileParentId: value.restricted_profile_parent_id,
        r#partial: value.partial,
        r#preCreated: value.pre_created,
        r#guestToRemove: value.guest_to_remove,
    }
}
