// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The constructor-created UsageEventListener, registered after the AppHibernation LocalService.
//! UsageStats retains this same object identity and calls it after its own mLock is released.

use crate::native_app_hibernation_service::service::AppHibernationAuthority;
use native_framework::native_context_abi::StatusRef;
use crate::native_usage_stats_internal_client::{UsageEvent, UsageEventReference, UsageEventListener, UsageEventReply,
    UsageStatsInternal};
use std::{ffi::c_void, sync::{Arc, Mutex}};

const ACTIVITY_RESUMED: i32 = 1;
const USER_INTERACTION: i32 = 7;
const APP_COMPONENT_USED: i32 = 31;

/// The original lambda field is allocated before the constructor body and retains its outer
/// service after UsageStats registration. Authority does not retain this target, avoiding a
/// Rust-only strong cycle; UsageStats retains/releases it through the narrow C ABI.
pub(in crate::native_app_hibernation_service) struct UsageListenerTarget {
    owner: Mutex<Option<Arc<AppHibernationAuthority>>>,
}

impl UsageListenerTarget {
    pub(in crate::native_app_hibernation_service) fn allocate() -> Arc<Self> {
        Arc::new(Self { owner: Mutex::new(None) })
    }

    pub(in crate::native_app_hibernation_service) fn bind(&self, owner: &Arc<AppHibernationAuthority>) {
        let mut slot = self.owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(slot.is_none(), "AppHibernation Usage listener bound twice");
        *slot = Some(Arc::clone(owner));
    }

    fn owner(&self) -> Arc<AppHibernationAuthority> {
        self.owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("AppHibernation Usage listener registered before owner construction")
            .clone()
    }

    pub(in crate::native_app_hibernation_service) fn register(self: &Arc<Self>) -> Result<(), MissingUsageStatsInternal> {
        let usage = UsageStatsInternal::get().ok_or(MissingUsageStatsInternal)?;
        let listener = UsageEventListener {
            identity: Arc::as_ptr(self) as usize,
            identity_hash: ((Arc::as_ptr(self) as usize >> 3) & 0x7fff_ffff) as i32,
            context: Arc::as_ptr(self).cast_mut().cast(),
            invoke, retain, release,
        };
        usage.register_listener(&listener);
        Ok(())
    }
}

#[derive(Debug)]
pub(in crate::native_app_hibernation_service) struct MissingUsageStatsInternal;

unsafe extern "C" fn retain(context: *mut c_void) {
    Arc::increment_strong_count(context.cast::<UsageListenerTarget>());
}

unsafe extern "C" fn release(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<UsageListenerTarget>()));
}

unsafe extern "C" fn invoke(context: *mut c_void, user_id: i32, reference: *const UsageEventReference,
    callback: UsageEventReply, output: *mut c_void) {
    let event = UsageEvent::retain_borrowed(&*reference);
    let result = if !crate::native_app_hibernation_service::phase500::is_service_enabled()
        || !matches!(event.event_type(), ACTIVITY_RESUMED | USER_INTERACTION | APP_COMPONENT_USED) {
        Ok(())
    } else {
        let owner = (*context.cast::<UsageListenerTarget>()).owner();
        let package = event.package();
        owner.set_hibernating_for_user(&package, user_id, false)
            .and_then(|()| owner.set_hibernating_globally(&package, false))
    };
    match result {
        Ok(()) => callback(output, StatusRef::OK),
        Err(error) => callback(output, StatusRef::borrow(&error)),
    }
}
