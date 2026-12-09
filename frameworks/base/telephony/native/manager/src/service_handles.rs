// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TelephonyManager's process-shared phone/subscription caches, one sCacheLock and sServiceDeath.
//! SubscriptionManager query data remains in its own original owner, cleared on ISub reset.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
use binder::{SpIBinder, unstable_api::AsNative};
use native_binder_death::{BinderDeathRecipient, BinderFailure, DeathLinkError};
use parking_lot::ReentrantMutex;
use std::{ffi::c_void, sync::Mutex};
use once_cell::sync::Lazy;

struct Cache {
    gate: ReentrantMutex<()>,
    // Separate short field lock models the original volatile fast read outside sCacheLock.
    subscription: Mutex<Option<SpIBinder>>,
    phone: Mutex<Option<SpIBinder>>,
    subscriber_info: Mutex<Option<SpIBinder>>,
    death: BinderDeathRecipient,
}
impl Cache {
    fn field(&self, service: u8) -> &Mutex<Option<SpIBinder>> {
        match service { 0 => &self.subscription, 1 => &self.phone,
            2 => &self.subscriber_info, _ => unreachable!("TelephonyManager cache selector") }
    }
    fn read(&self, service: u8) -> Option<SpIBinder> {
        self.field(service).lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn write(&self, service: u8, value: Option<SpIBinder>) {
        *self.field(service).lock().unwrap_or_else(|e| e.into_inner()) = value;
    }
    // Both existing ABI projections and the ordinary Rust phone reader operate
    // on these same fields, monitor and recipient. A miss performs one lookup.
    fn get<E>(&self, service: u8,
        lookup: impl FnOnce(&str) -> Result<Option<SpIBinder>, E>,
        caught_link: impl FnOnce(DeathLinkError) -> Result<(), E>)
        -> Result<Option<SpIBinder>, E> {
        if self.read(service).is_none() {
            let temporary = lookup(
                match service { 0 => "isub", 1 => "phone", 2 => "iphonesubinfo",
                    _ => unreachable!("TelephonyManager service selector") })?;
            let _guard = self.gate.lock();
            if self.read(service).is_none() {
                if let Some(handle) = temporary {
                    // Original assignment precedes linkToDeath; all link exceptions clear it.
                    self.write(service, Some(handle.clone()));
                    if let Err(error) = self.death.link(&handle) {
                        caught_link(error)?;
                        self.write(service, None);
                    }
                }
            }
        }
        Ok(self.read(service))
    }
    fn reset(&self) -> native_binder_death::DeathCallbackResult {
        let _guard = self.gate.lock();
        // Original resetServiceCache order; a failed unlink escapes before clearing that
        // field or touching the later cache. Death of either service resets BOTH handles.
        for kind in [1, 0, 2] {
            if let Some(service) = self.read(kind) {
                self.death.unlink(&service).map_err(|e| e.unlink_exception_status())?;
                self.write(kind, None);
                if kind == 0 {
                    crate::native_subscription_manager_cache::clear_caches();
                }
            }
        }
        Ok(())
    }
}
fn cache() -> &'static Cache {
    static CACHE: Lazy<Cache> = Lazy::new(|| Cache {
        gate: ReentrantMutex::new(()), subscription: Mutex::new(None), phone: Mutex::new(None),
        subscriber_info: Mutex::new(None),
        death: BinderDeathRecipient::new(|_| cache().reset()),
    });
    &CACHE
}

/// Same TelephonyManager.sITelephony cache, preserving the original lookup failure.
/// Assignment precedes linkToDeath; catch(Exception) clears it, while an Error
/// escapes with the completed assignment intact. No new lookup/cache is created.
pub fn phone_service_original()
    -> Result<Option<SpIBinder>, native_handler_runtime::CallbackFailure> {
    cache().get(1, native_framework_service_manager::get_service_original, |error| {
        let failure = native_binder_death::failure::status_to_callback_failure(
            error.original_link_exception_status());
        if native_binder_death::is_remote_callback_failure(&failure)
            || native_throwable_sdk::is_exception(&failure) { Ok(()) } else { Err(failure) }
    })
}

type Lookup = unsafe extern "C" fn(*mut c_void, *mut binder::unstable_api::AIBinder,
    i32, i32, i32, *const u8, usize);

/// Synchronous borrowed Binder and error fields; no Rust value/vtable crosses the image edge.
/// # Safety
/// The receiving callback must consume borrowed fields synchronously without unwinding.
#[no_mangle]
pub unsafe extern "C" fn native_telephony_subscription_service(context: *mut c_void, receive: Lookup) {
    lookup(0, context, receive);
}

/// Same TelephonyManager singleton as getSubscriptionService, not a consumer-owned phone cache.
/// # Safety
/// The callback consumes borrowed Binder/error fields synchronously without unwinding.
#[no_mangle]
pub unsafe extern "C" fn native_telephony_phone_service(context: *mut c_void, receive: Lookup) {
    lookup(1, context, receive);
}

/// Original sIPhoneSubInfo field, sharing the same sCacheLock and death reset order.
/// # Safety
/// The receiving callback consumes borrowed Binder/error fields synchronously.
#[no_mangle]
pub unsafe extern "C" fn native_telephony_subscriber_info_service(context: *mut c_void, receive: Lookup) {
    lookup(2, context, receive);
}

unsafe fn lookup(service: u8, context: *mut c_void, receive: Lookup) {
    // Keep the pre-existing C projection and its consumers on the same cache
    // core; only its original status-field representation crosses this ABI.
    match cache().get(service, native_framework_service_manager::get_service,
        |_| Ok::<(), BinderFailure>(())) {
        Ok(service) => {
            let mut service = service;
            let raw = service.as_mut().map_or(std::ptr::null_mut(), |s| s.as_native_mut());
            receive(context, raw, 0, 0, 0, std::ptr::null(), 0);
        }
        Err(error) => receive(context, std::ptr::null_mut(), error.exception_code,
            error.transaction_error, error.service_specific_error,
            error.message.as_ptr(), error.message.len()),
    }
}
