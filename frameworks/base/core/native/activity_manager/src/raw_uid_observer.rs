// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IActivityManager.registerUidObserver client for retained raw IUidObserver callbacks.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::get_service;
use binder::binder_impl::FIRST_CALL_TRANSACTION;
use binder::{BinderFeatures, Interface, Strong};
use native_activity_manager_compat_aidl::aidl::android::app::IUidObserver::{
    BnUidObserver, IUidObserver,
};
use native_binder_death::proxy;
use std::{fmt, sync::Arc};

/// Original UidObserver callbacks retained by Framework consumers.
pub trait RawUidObserverCallbacks: Send + Sync + 'static {
    /// Delivers the unmodified process state, sequence and capability on AMS's callback thread.
    fn on_uid_state_changed(
        &self,
        uid: i32,
        proc_state: i32,
        proc_state_seq: i64,
        capability: i32,
    ) -> binder::Result<()>;

    /// Delivers the original gone callback including its disabled argument.
    fn on_uid_gone(&self, uid: i32, disabled: bool) -> binder::Result<()>;
    /// Raw active callback; UidObserver's inherited implementation is empty.
    fn on_uid_active(&self, _uid: i32) -> binder::Result<()> { Ok(()) }
    /// Raw idle callback including the disabled bit.
    fn on_uid_idle(&self, _uid: i32, _disabled: bool) -> binder::Result<()> { Ok(()) }
    /// Raw cached-state callback.
    fn on_uid_cached_changed(&self, _uid: i32, _cached: bool) -> binder::Result<()> { Ok(()) }
}

struct Callback(Arc<dyn RawUidObserverCallbacks>);
impl Interface for Callback {}
impl IUidObserver for Callback {
    fn r#onUidGone(&self, uid: i32, disabled: bool) -> binder::Result<()> {
        self.0.on_uid_gone(uid, disabled)
    }

    fn r#onUidActive(&self, uid: i32) -> binder::Result<()> { self.0.on_uid_active(uid) }
    fn r#onUidIdle(&self, uid: i32, disabled: bool) -> binder::Result<()> { self.0.on_uid_idle(uid, disabled) }

    fn r#onUidStateChanged(
        &self,
        uid: i32,
        proc_state: i32,
        proc_state_seq: i64,
        capability: i32,
    ) -> binder::Result<()> {
        self.0.on_uid_state_changed(uid, proc_state, proc_state_seq, capability)
    }

    fn r#onUidProcAdjChanged(&self, _: i32, _: i32) -> binder::Result<()> { Ok(()) }
    fn r#onUidCachedChanged(&self, uid: i32, cached: bool) -> binder::Result<()> { self.0.on_uid_cached_changed(uid, cached) }
}

/// A retained, single-identity IUidObserver Stub; cloning keeps the same Binder identity.
#[derive(Clone)]
pub struct RawUidObserver {
    observer: Strong<dyn IUidObserver>,
}

/// Registration failures retain the distinction between lookup, absent service, and Binder call.
#[derive(Debug)]
pub enum RawUidObserverRegistrationError {
    /// ActivityManager's original service Singleton lookup failed.
    Lookup(binder::Status),
    /// ActivityManager.getService returned null; the Java call would throw NullPointerException.
    ServiceUnavailable,
    /// The synchronous registerUidObserver transaction or its returned exception failed.
    Transaction(binder::Status),
    /// A known API-34 transaction was absent; never interpret this as successful registration.
    UnsupportedTransaction,
    /// A synchronous transaction returned without a reply Parcel.
    MissingReply,
}
impl fmt::Display for RawUidObserverRegistrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lookup(error) => write!(f, "ActivityManager service lookup failed: {error}"),
            Self::ServiceUnavailable => write!(f, "ActivityManager service is null"),
            Self::Transaction(error) => write!(f, "registerUidObserver failed: {error}"),
            Self::UnsupportedTransaction => write!(f, "registerUidObserver transaction is absent"),
            Self::MissingReply => write!(f, "registerUidObserver returned no reply"),
        }
    }
}
impl std::error::Error for RawUidObserverRegistrationError {}

impl RawUidObserver {
    /// Constructs the original field's local Stub without looking up AMS or starting a thread.
    pub fn new(callbacks: Arc<dyn RawUidObserverCallbacks>) -> Self {
        Self { observer: BnUidObserver::new_binder(Callback(callbacks), BinderFeatures::default()) }
    }

    /// Borrows the same IUidObserver Binder for ActivityManagerInternal's local registration.
    /// The caller retains this RawUidObserver as its original field after registration.
    pub fn as_binder(&self) -> binder::SpIBinder { self.observer.as_binder() }

    /// Calls the raw synchronous IActivityManager transaction on its static service Singleton.
    /// The caller supplies the original flags, cutpoint and nullable callingPackage at its
    /// original boot-phase slot; this does not use Context's importance-listener translation.
    pub fn register(
        &self,
        which: i32,
        cutpoint: i32,
        calling_package: Option<&str>,
    ) -> Result<(), RawUidObserverRegistrationError> {
        let service = get_service()
            .map_err(RawUidObserverRegistrationError::Lookup)?
            .ok_or(RawUidObserverRegistrationError::ServiceUnavailable)?;
        self.register_with_service(&service, which, cutpoint, calling_package)
    }

    /// Uses the identical Binder obtained by the caller's original getService invocation.
    pub fn register_with_service(&self, service: &binder::SpIBinder, which: i32,
        cutpoint: i32, calling_package: Option<&str>)
        -> Result<(), RawUidObserverRegistrationError> {
        let descriptor: Vec<u16> = "android.app.IActivityManager".to_utf16_vec();
        let reply = proxy::transact_with_descriptor(
            service,
            &descriptor,
            FIRST_CALL_TRANSACTION + 1,
            0,
            true,
            |mut data| {
                data.write(&self.observer)?;
                data.write(&which)?;
                data.write(&cutpoint)?;
                data.write(&calling_package.map(str::to_owned))
            },
        ).map_err(RawUidObserverRegistrationError::Transaction)?;
        if !reply.handled {
            return Err(RawUidObserverRegistrationError::UnsupportedTransaction);
        }
        let parcel = reply.parcel.ok_or(RawUidObserverRegistrationError::MissingReply)?;
        proxy::read_exception(parcel.borrowed_ref())
            .map_err(RawUidObserverRegistrationError::Transaction)
    }
}
