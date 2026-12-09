// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/telecomm/java/android/telecom/DefaultDialerManager.java
// Copyright (C) 2015 The Android Open Source Project

//! DefaultDialerManager's installed default query, consumed by TelecomLoaderService.
//! RoleManager retains selection authority; this owner applies the original identity and
//! first-or-null semantics, with no Package filtering or system-dialer fallback.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;
use crate::native_context_impl::NativeApplicationContext;

/// The no-user overload uses Context.getUserId(), not the requested permission-grant user.
pub fn default_dialer_application(context: &NativeApplicationContext)
    -> binder::Result<Option<String>> {
    default_dialer_application_as_user(context, context.user_id() as i32)
}

/// AOSP DefaultDialerManager.getDefaultDialerApplication(Context,int).
pub fn default_dialer_application_as_user(context: &NativeApplicationContext, user: i32)
    -> binder::Result<Option<String>> {
    let _identity = native_binder_process::BinderCallingIdentity::clear();
    let manager = context.role_manager()?.ok_or_else(|| binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, Some("RoleManager is null")))?;
    Ok(manager.role_holders_as_user("android.app.role.DIALER", user)?.into_iter().next())
}
