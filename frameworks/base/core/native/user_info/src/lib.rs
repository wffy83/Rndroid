// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/UserInfo.java
// Copyright (C) 2011 The Android Open Source Project

//! The three UserInfo value predicates consumed by SettingsInitialize.
//!
//! Values come from the original UserManager.getUserInfo snapshot. These operations neither
//! query UserManager again nor hold user-service state, permissions or a profile cache.

const FLAG_ADMIN: i32 = 0x0000_0002;
const FLAG_PROFILE: i32 = 0x0000_1000;
const FLAG_DISABLED: i32 = 0x0000_0040;
const MANAGED_PROFILE: &str = "android.os.usertype.profile.MANAGED";
const CLONE_PROFILE: &str = "android.os.usertype.profile.CLONE";

fn type_equals(units: &[u16], expected: &str) -> bool {
    units.iter().copied().eq(expected.encode_utf16())
}

/// Same-platform original UserInfo.isProfile value operation. The actual public UserInfo
/// record supplies flags; this does not query UserManager or infer a managed profile type.
pub fn is_profile_flags(flags: i32) -> bool { flags & FLAG_PROFILE != 0 }

/// Same-platform original UserInfo.isEnabled on the same returned UserInfo value.
pub fn is_enabled_flags(flags: i32) -> bool { flags & FLAG_DISABLED == 0 }

/// Original UserInfo.isAdmin on the snapshot's flags, not an inferred system-user property.
// API: M:android.content.pm.UserInfo#isAdmin()
#[no_mangle]
pub extern "C" fn native_user_info_is_admin(flags: i32) -> bool {
    flags & FLAG_ADMIN == FLAG_ADMIN
}

/// Original UserInfo.isManagedProfile / UserManager.isUserTypeManagedProfile value check.
/// Null userType is distinct from a null UserInfo and, like every other type, returns false.
///
/// # Safety
/// A non-null pointer borrows exactly `length` initialized UTF-16 units for this call. Null
/// denotes the original nullable userType; a present empty string may have length zero.
// API: M:android.content.pm.UserInfo#isManagedProfile()
#[no_mangle]
pub unsafe extern "C" fn native_user_info_is_managed_profile(
    user_type: *const u16,
    length: usize,
) -> bool {
    if user_type.is_null() {
        return false;
    }
    type_equals(std::slice::from_raw_parts(user_type, length), MANAGED_PROFILE)
}

/// Original UserInfo.isCloneProfile / UserManager.isUserTypeCloneProfile value check.
///
/// # Safety
/// A non-null pointer borrows exactly `length` initialized UTF-16 units for this call. Null
/// denotes the original nullable userType, which is not the clone-profile type.
// API: M:android.content.pm.UserInfo#isCloneProfile()
#[no_mangle]
pub unsafe extern "C" fn native_user_info_is_clone_profile(
    user_type: *const u16,
    length: usize,
) -> bool {
    if user_type.is_null() {
        return false;
    }
    type_equals(std::slice::from_raw_parts(user_type, length), CLONE_PROFILE)
}
