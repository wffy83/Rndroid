// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/UserInfo.java
// Copyright (C) 2011 The Android Open Source Project

//! Stateless NativeSDK client for the UserInfo snapshot predicates used by SettingsInitialize.

#[cfg(not(native_framework_libcore))]
extern crate self as native_user_info_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserRecord::NativeUserRecord;

extern "C" {
    fn native_user_info_is_admin(flags: i32) -> bool;
    fn native_user_info_is_managed_profile(user_type: *const u16, length: usize) -> bool;
    fn native_user_info_is_clone_profile(user_type: *const u16, length: usize) -> bool;
}

/// The actual nullable getUserInfo result is handled by its caller; a present snapshot retains
/// its original fields. Predicate calls never query the service again or infer a user0 role.
#[derive(Debug)]
pub struct UserInfo {
    record: NativeUserRecord,
    user_type: Vec<u16>,
}

impl UserInfo {
    /// Adopt the original User owner snapshot returned by the existing typed Binder projection.
    /// This does not construct another user, cache or authority.
    pub fn from_record(record: NativeUserRecord) -> Self {
        let user_type = record.userType.to_utf16_vec();
        Self { record, user_type }
    }

    /// UserInfo.isAdmin reads the returned snapshot's flags through the original value owner.
    pub fn is_admin(&self) -> bool {
        unsafe { native_user_info_is_admin(self.record.flags) }
    }

    /// UserInfo.isManagedProfile uses userType, not the legacy FLAG_MANAGED_PROFILE bit.
    pub fn is_managed_profile(&self) -> bool {
        unsafe { native_user_info_is_managed_profile(self.user_type.as_ptr(), self.user_type.len()) }
    }

    /// UserInfo.isCloneProfile uses the same original snapshot, with exact type equality.
    pub fn is_clone_profile(&self) -> bool {
        unsafe { native_user_info_is_clone_profile(self.user_type.as_ptr(), self.user_type.len()) }
    }
}
