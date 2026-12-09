// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IFingerprint/ISession proxy fields and selected startup calls. Shared
//! Parcel/Binder owns transport, Throwable creation and parcel retirement. HAL
//! values and the real callback Stub use the frozen original Rust AIDL backend.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::hal_properties::SensorProps;
use binder::{binder_impl::{BorrowedParcel, Parcel, FIRST_CALL_TRANSACTION}, SpIBinder};
use native_framework::{native_binder_death::{proxy, remote_exception},
    native_binder_failure_sdk::status_to_callback_failure, native_handler_runtime::CallbackFailure};
use std::sync::{Arc, atomic::{AtomicI32, Ordering}};

const FINGERPRINT: &str = "android.hardware.biometrics.fingerprint.IFingerprint";
const SESSION: &str = "android.hardware.biometrics.fingerprint.ISession";

/// Original Java IFingerprint.Proxy. Exactly one proxy is kept in Provider's
/// mDaemon; its cloned Arc views share this sole version cache. The generated
/// Rust IFingerprint Bp is not independently instantiated or queried here.
pub struct FingerprintHal {
    binder: SpIBinder,
    cached_version: AtomicI32,
}
impl FingerprintHal {
    /// Issued for the real HAL Binder returned by the original ServiceManager
    /// lookup. No eager descriptor IPC or replacement HAL is created.
    pub fn new(binder: SpIBinder) -> Arc<Self> {
        Arc::new(Self { binder, cached_version: AtomicI32::new(-1) })
    }
    /// Same HAL Binder, used by Provider's real linkToDeath.
    pub fn binder(&self) -> &SpIBinder { &self.binder }
    /// Original version getter deliberately ignores transact(false), reads the
    /// real reply with Java Parcel's short-read semantics, then caches the result.
    /// Concurrent misses may both query, as in the original unsynchronized field.
    /// A thrown transport/reply error never commits mCachedVersion.
    pub fn interface_version(&self) -> Result<i32, CallbackFailure> {
        let version = self.cached_version.load(Ordering::Relaxed);
        if version != -1 { return Ok(version); }
        let reply = proxy::transact_with_descriptor_typed(&self.binder, &units(FINGERPRINT),
            0x00ff_ffff, 0, true, |_| Ok(())).map_err(status_to_callback_failure)?;
        let reply = reply.parcel.ok_or_else(missing_reply)?;
        proxy::read_native_aidl_exception(reply.borrowed_ref()).map_err(status_to_callback_failure)?;
        let version = proxy::read_int(reply.borrowed_ref());
        self.cached_version.store(version, Ordering::Relaxed);
        Ok(version)
    }
    /// Original typed array permits both a null array and null entries. Provider
    /// consumes those at its original loop/field dereferences, not as empty sensors.
    pub fn sensor_props(&self) -> Result<Option<Vec<Option<SensorProps>>>, CallbackFailure> {
        let reply = ordinary(&self.binder, FINGERPRINT, FIRST_CALL_TRANSACTION,
            "getSensorProps", |_| Ok(()))?;
        native_framework::native_parcel_owner::typed::create_typed_array(
            &mut reply.borrowed_ref(), Some(&super::hal_properties::SensorPropsCreator),
            &super::hal_properties::store)
    }
    /// Original readStrongBinder/Stub.asInterface result is nullable despite the
    /// HAL AIDL's nonnullable annotation. Preserve null until the StartUser caller's
    /// newSession.asBinder dereference; never infer it from UNEXPECTED_NULL.
    pub fn create_session(&self, sensor: i32, user: i32,
        callback: &SpIBinder) -> Result<Option<Arc<FingerprintSession>>, CallbackFailure> {
        let reply = ordinary(&self.binder, FINGERPRINT, FIRST_CALL_TRANSACTION + 1,
            "createSession", |mut data| {
                proxy::write_int(&mut data, sensor)?;
                proxy::write_int(&mut data, user)?;
                proxy::write_strong_binder(&mut data, Some(callback))
            })?;
        Ok(proxy::read_strong_binder(reply.borrowed_ref()).map(|binder|
            Arc::new(FingerprintSession { binder })))
    }
}

/// Original nullable ISession.Proxy representation. This retains the returned
/// Binder, without associating another class or introducing a session registry.
pub struct FingerprintSession { binder: SpIBinder }
impl FingerprintSession {
    /// Same object consumed by StartUserClient's original Binder.allowBlocking.
    pub fn binder(&self) -> &SpIBinder { &self.binder }
    /// Actual HAL enumeration request; success is delivered by ISessionCallback.
    pub fn enumerate_enrollments(&self) -> Result<(), CallbackFailure> {
        ordinary(&self.binder, SESSION, FIRST_CALL_TRANSACTION + 5,
            "enumerateEnrollments", |_| Ok(())).map(drop)
    }
    /// Same nullable int[] writer and ordinary-method error path as the original
    /// ISession.Proxy. Removal completion belongs to onEnrollmentsRemoved.
    pub fn remove_enrollments(&self, ids: Option<&[i32]>) -> Result<(), CallbackFailure> {
        ordinary(&self.binder, SESSION, FIRST_CALL_TRANSACTION + 6,
            "removeEnrollments", |mut data| proxy::write_int_array(&mut data, ids)
                .map_err(native_framework::native_binder_failure_sdk::callback_failure_to_status)).map(drop)
    }
    /// Actual HAL ID query, not a lookup in the Provider's cache.
    pub fn get_authenticator_id(&self) -> Result<(), CallbackFailure> {
        ordinary(&self.binder, SESSION, FIRST_CALL_TRANSACTION + 7,
            "getAuthenticatorId", |_| Ok(())).map(drop)
    }
    /// Actual invalidation request; the HAL callback commits the returned ID.
    pub fn invalidate_authenticator_id(&self) -> Result<(), CallbackFailure> {
        ordinary(&self.binder, SESSION, FIRST_CALL_TRANSACTION + 8,
            "invalidateAuthenticatorId", |_| Ok(())).map(drop)
    }
    /// Original close does not itself complete StopUser; onSessionClosed does.
    pub fn close(&self) -> Result<(), CallbackFailure> {
        ordinary(&self.binder, SESSION, FIRST_CALL_TRANSACTION + 10,
            "close", |_| Ok(())).map(drop)
    }
}

fn ordinary<F>(target: &SpIBinder, descriptor: &str, transaction: u32,
    method: &str, writer: F) -> Result<Parcel, CallbackFailure>
where F: FnOnce(BorrowedParcel<'_>) -> binder::Result<()> {
    let reply = proxy::transact_with_descriptor_typed(target, &units(descriptor),
        transaction, 0, true, writer).map_err(status_to_callback_failure)?;
    // Frozen V3 Java ordinary methods have no default implementation path: their
    // !_status branch throws this exact new checked RemoteException at this point.
    if !reply.handled {
        return Err(remote_exception::new_exception(&format!("Method {method} is unimplemented.")));
    }
    let parcel = reply.parcel.ok_or_else(missing_reply)?;
    proxy::read_native_aidl_exception(parcel.borrowed_ref()).map_err(status_to_callback_failure)?;
    Ok(parcel)
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn missing_reply() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        "Fingerprint HAL synchronous transport did not return its allocated reply"))
}
