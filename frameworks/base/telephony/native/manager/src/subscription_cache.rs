// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SubscriptionManager query caches, separate from TelephonyManager's service-handle state.
//! Query callbacks remain in the original stateless client; the cache and its lifetime are shared.
use binder::{Status, StatusCode};
use native_context_abi::StatusRef;
#[cfg(native_framework_libcore)]
use crate::native_property_invalidated_cache::{PropertyInvalidatedCache, QueryError};
#[cfg(not(native_framework_libcore))]
use native_property_invalidated_cache_client::{PropertyInvalidatedCache, QueryError};
use once_cell::sync::Lazy;
use std::ffi::c_void;
const KEY: &str = "cache_key.telephony.subscription_manager_service";
static DEFAULT_SUB: Lazy<PropertyInvalidatedCache> = Lazy::new(||
    PropertyInvalidatedCache::new(KEY, KEY, 4).expect("literal SubscriptionManager cache name"));
static SUB_FOR_SLOT: Lazy<PropertyInvalidatedCache> = Lazy::new(||
    PropertyInvalidatedCache::new(KEY, KEY, 4).expect("literal SubscriptionManager cache name"));
type Complete = unsafe extern "C" fn(*mut c_void, i32, StatusRef);
type Compute = unsafe extern "C" fn(*mut c_void, Complete, *mut c_void);
/// # Safety
/// All callbacks/contexts are borrowed synchronously and must not unwind.
#[no_mangle]
pub unsafe extern "C" fn native_subscription_default_cache_query(context: *mut c_void,
    compute: Compute, complete: Complete, output: *mut c_void) {
    query(&DEFAULT_SUB, &[], context, compute, complete, output);
}
/// # Safety
/// All callbacks/contexts are borrowed synchronously and must not unwind.
#[no_mangle]
pub unsafe extern "C" fn native_subscription_slot_cache_query(slot: i32, context: *mut c_void,
    compute: Compute, complete: Complete, output: *mut c_void) {
    query(&SUB_FOR_SLOT, &slot.to_le_bytes(), context, compute, complete, output);
}
unsafe fn query(cache: &PropertyInvalidatedCache, key: &[u8], context: *mut c_void,
    compute: Compute, complete: Complete, output: *mut c_void) {
    unsafe extern "C" fn receive(output: *mut c_void, value: i32, status: StatusRef) {
        *output.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| value));
    }
    let result = cache.query(key, false, || {
        let mut result: Option<binder::Result<i32>> = None;
        compute(context, receive, (&mut result as *mut Option<binder::Result<i32>>).cast());
        result.expect("synchronous default-subscription recompute")
            .map(|value| Some(value.to_le_bytes().to_vec()))
    });
    let result = match result {
        Ok(Some(bytes)) => <[u8; 4]>::try_from(bytes.as_slice()).map(i32::from_le_bytes)
            .map_err(|_| Status::from(StatusCode::UNKNOWN_ERROR)),
        Err(QueryError::Recompute(error)) => Err(error),
        // Invalid ABI/cache payloads are Native defects, not an Android missing subscription.
        Ok(None) | Err(QueryError::Protocol(_)) => Err(StatusCode::UNKNOWN_ERROR.into()),
    };
    match result { Ok(value) => complete(output, value, StatusRef::OK),
        Err(error) => complete(output, 0, StatusRef::borrow(&error)) }
}
/// Clears this owner's existing query families in their original order.
/// Telephony's reset consumer calls after clearing the same ISub cache field.
pub fn clear_caches() {
    DEFAULT_SUB.clear();
    SUB_FOR_SLOT.clear();
}
