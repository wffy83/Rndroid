// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ApplicationPackageManager's original volatile mUserManager and its selected
//! unbadged-user branches. Profile lookup remains in the same UserManager; a
//! positive policy/compositor branch is not replaced by an unchanged Drawable.
use super::{NativeContextPackageManager, NativeContextUserManager};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

fn unpaired(message: &'static str) -> CallbackFailure {
    super::super::context_failure::boundary(message)
}
impl NativeContextPackageManager {
    fn original_user_manager(&self) -> Result<Option<Arc<NativeContextUserManager>>, CallbackFailure> {
        let cached = { super::lock_unpoisoned(&self.fields.user_manager).clone() };
        if cached.is_some() {
            return Ok(cached);
        }
        let manager = self.context.user_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let manager = manager.map(|manager| {
            // This is APM's member edge to the same cached UserManager fields.
            // APM already keeps its original Context; no outward fallback root
            // is stored back inside that Context's own cached manager graph.
            Arc::new(NativeContextUserManager {
                fields: manager.fields, _fallback_context: None,
            })
        });
        let retired = std::mem::replace(
            &mut *super::lock_unpoisoned(&self.fields.user_manager), manager.clone());
        drop(retired);
        Ok(manager)
    }
    /// Original getUserBadgedIcon first dereferences user, then asks its cached
    /// UserManager.hasBadge. A non-badged user returns the SAME nullable Drawable.
    pub fn original_user_badged_icon(&self, icon: Option<&Reference>, user: Option<i32>)
        -> Result<Option<Reference>, CallbackFailure> {
        let user = user.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = self.original_user_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !manager.has_badge(user).map_err(native_binder_failure_sdk::status_to_callback_failure)? {
            return Ok(icon.cloned());
        }
        Err(unpaired("ApplicationPackageManager positive policy icon badge/compositor is unpaired"))
    }
    /// Original APM -> UserManager.getBadgedLabelForUser, preserving its manager
    /// lookup before dereferencing UserHandle. No profile is treated as a full user.
    pub fn original_user_badged_label(&self, label: Option<&[u16]>, user: Option<i32>)
        -> Result<Option<Vec<u16>>, CallbackFailure> {
        let manager = self.original_user_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user = user.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !manager.has_badge(user).map_err(native_binder_failure_sdk::status_to_callback_failure)? {
            return Ok(label.map(<[u16]>::to_vec));
        }
        Err(unpaired("UserManager positive device-policy formatted user badge label is unpaired"))
    }
}
