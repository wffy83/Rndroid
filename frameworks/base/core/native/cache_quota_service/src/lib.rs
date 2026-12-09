// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `android.app.usage.ICacheQuotaService` original oneway Binder wire.

#[cfg(not(native_framework_libcore))]
extern crate self as native_cache_quota_service_client;
#[cfg(not(native_framework_libcore))]
extern crate native_cache_quota_hint_client;
#[cfg(not(native_framework_libcore))]
extern crate native_remote_callback_client;

use binder::binder_impl::{
    Binder, BorrowedParcel, IBinderInternal, TransactionCode, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
};
use binder::{declare_binder_interface, Interface, SpIBinder, Status, StatusCode};
use crate::native_cache_quota_hint_client::CacheQuotaHint;
use crate::native_remote_callback_client::RemoteCallback;

const DESCRIPTOR: &str = "android.app.usage.ICacheQuotaService";
const COMPUTE_CACHE_QUOTA_HINTS: TransactionCode = FIRST_CALL_TRANSACTION;

/// The single original owner-specific AIDL method. Nullable list/items retain their Parcel
/// distinction until the APP service's original Handler and algorithm consume them.
pub trait ICacheQuotaService: Interface {
    /// Queues the original RemoteCallback and request List; oneway means no reply or wait.
    fn compute_cache_quota_hints(
        &self,
        callback: Option<RemoteCallback>,
        requests: Option<Vec<Option<CacheQuotaHint>>>,
    ) -> binder::Result<()>;
}

declare_binder_interface! {
    ICacheQuotaService[DESCRIPTOR] {
        native: BnCacheQuotaService(on_transact),
        proxy: BpCacheQuotaService,
    }
}

impl ICacheQuotaService for Binder<BnCacheQuotaService> {
    fn compute_cache_quota_hints(
        &self,
        callback: Option<RemoteCallback>,
        requests: Option<Vec<Option<CacheQuotaHint>>>,
    ) -> binder::Result<()> {
        self.0.compute_cache_quota_hints(callback, requests)
    }
}

impl ICacheQuotaService for BpCacheQuotaService {
    fn compute_cache_quota_hints(
        &self,
        callback: Option<RemoteCallback>,
        requests: Option<Vec<Option<CacheQuotaHint>>>,
    ) -> binder::Result<()> {
        self.binder
            .transact(COMPUTE_CACHE_QUOTA_HINTS, FLAG_ONEWAY, |mut data| {
                write_arguments(&mut data, callback.as_ref(), requests.as_deref())
            })?;
        Ok(())
    }
}

fn write_arguments(
    parcel: &mut BorrowedParcel<'_>,
    callback: Option<&RemoteCallback>,
    requests: Option<&[Option<CacheQuotaHint>]>,
) -> Result<(), StatusCode> {
    parcel.write(&i32::from(callback.is_some()))?;
    if let Some(callback) = callback {
        callback.write_to_parcel(parcel)?;
    }
    let Some(requests) = requests else {
        return parcel.write(&-1i32);
    };
    parcel.write(&i32::try_from(requests.len()).map_err(|_| StatusCode::BAD_VALUE)?)?;
    for request in requests {
        parcel.write(&i32::from(request.is_some()))?;
        if let Some(request) = request {
            request.write_to_parcel(parcel)?;
        }
    }
    Ok(())
}

fn read_arguments(
    parcel: &BorrowedParcel<'_>,
) -> Result<(Option<RemoteCallback>, Option<Vec<Option<CacheQuotaHint>>>), StatusCode> {
    let callback = match parcel.read::<i32>()? {
        0 => None,
        1 => Some(RemoteCallback::read_from_parcel(parcel)?),
        _ => return Err(StatusCode::BAD_VALUE),
    };
    let count: i32 = parcel.read()?;
    let requests = if count == -1 {
        None
    } else {
        if count < 0 {
            return Err(StatusCode::BAD_VALUE);
        }
        let mut values =
            Vec::with_capacity(usize::try_from(count).map_err(|_| StatusCode::BAD_VALUE)?);
        for _ in 0..count {
            values.push(match parcel.read::<i32>()? {
                0 => None,
                1 => Some(CacheQuotaHint::read_from_parcel(parcel)?),
                _ => return Err(StatusCode::BAD_VALUE),
            });
        }
        Some(values)
    };
    if parcel.get_data_position() != parcel.get_data_size() {
        return Err(StatusCode::BAD_VALUE);
    }
    Ok((callback, requests))
}

fn on_transact(
    service: &dyn ICacheQuotaService,
    code: TransactionCode,
    data: &BorrowedParcel<'_>,
    _reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    if code != COMPUTE_CACHE_QUOTA_HINTS {
        return Err(StatusCode::UNKNOWN_TRANSACTION);
    }
    let (callback, requests) = read_arguments(data)?;
    service
        .compute_cache_quota_hints(callback, requests)
        .map_err(|error| error.transaction_error())
}

/// Verifies the original descriptor and returns the same Binder identity as a typed interface.
pub fn from_binder(binder: SpIBinder) -> binder::Result<binder::Strong<dyn ICacheQuotaService>> {
    binder::FromIBinder::try_from(binder).map_err(Status::from)
}
