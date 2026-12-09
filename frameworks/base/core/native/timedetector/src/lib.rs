// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework client of the original `ITimeDetectorService` Binder identity.
//! Local and remote queries retain the same published Binder. The original PE body,
//! nullable typed result and transport failures remain distinct.

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
use binder::SpIBinder;
use native_framework_binder_client::LocalInterface;
use std::ffi::c_void;

/// Original ITimeDetectorService generated Stub descriptor.
pub const DESCRIPTOR: &str = "android.app.timedetector.ITimeDetectorService";
const DESCRIPTOR_UTF16: &[u16] = &[97,110,100,114,111,105,100,46,97,112,112,46,116,105,109,101,100,101,116,101,99,116,111,114,46,73,84,105,109,101,68,101,116,101,99,116,111,114,83,101,114,118,105,99,101];
/// Original Context.TIME_DETECTOR_SERVICE publication name.
pub const SERVICE_NAME: &str = "time_detector";

/// The two long fields written by `UnixEpochTime.writeToParcel`, in their original order.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnixEpochTime {
    /// Elapsed realtime when the fix was measured.
    pub elapsed_realtime_millis: i64,
    /// Corresponding Unix epoch time in milliseconds.
    pub unix_epoch_time_millis: i64,
}

/// Original ITimeDetectorService.latestNetworkTime, the eleventh AIDL method.
pub const LATEST_NETWORK_TIME_TRANSACTION: u32 = binder::binder_impl::FIRST_CALL_TRANSACTION + 10;

/// The existing nullable TimeDetectorInternal suggestion callback. It does not transport
/// a public-service exception and remains distinct from the public typed query below.
pub type LatestNetworkTimeComplete = unsafe extern "C" fn(*mut c_void, bool, UnixEpochTime);

/// Original Stub.asInterface's same-process query capability. The known declaring
/// provider owns context through this synchronous Rust call; there is no C exception slot,
/// callback registry, second service, or callback thread. Its failure owns the real PE.
#[repr(C)]
pub struct TimeDetectorLocal {
    /// Original latestNetworkTime, retaining its real producer failure on this caller.
    pub latest_network_time: unsafe fn(*mut c_void) -> Result<UnixEpochTime, native_handler_runtime::CallbackFailure>,
}

/// Same Binder returned by ServiceManager, retained across this method invocation.
pub struct TimeDetectorClient {
    binder: SpIBinder,
}

impl TimeDetectorClient {
    /// Does not probe, replace, or cache the original Binder service.
    pub fn from_binder(binder: SpIBinder) -> Self {
        Self { binder }
    }

    /// Original generated local shortcut, otherwise the same BinderProxy transaction.
    /// A nullable typed return is left to SystemClock's original post-call null check.
    pub fn latest_network_time(&self)
        -> Result<Option<UnixEpochTime>, native_handler_runtime::CallbackFailure> {
        if let Some(local) = LocalInterface::query(&self.binder, DESCRIPTOR) {
            return unsafe { (local.table::<TimeDetectorLocal>().latest_network_time)(local.context()) }.map(Some);
        }
        let reply = crate::native_binder_proxy_owner::transact(&self.binder, Some(DESCRIPTOR_UTF16), None,
            LATEST_NETWORK_TIME_TRANSACTION, 0, true, |_| Ok(()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        // This original unversioned Java AIDL Proxy does not turn transact=false into
        // a made-up RemoteException. It still reads the real, possibly empty reply.
        let reply = reply.parcel.ok_or_else(|| native_throwable_sdk::null_pointer_failure())?;
        crate::native_binder_proxy_owner::read_exception(reply.borrowed_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        use native_binder_death::proxy::{read_int, read_long};
        if read_int(reply.borrowed_ref()) == 0 { return Ok(None); }
        Ok(Some(UnixEpochTime {
            elapsed_realtime_millis: read_long(reply.borrowed_ref()),
            unix_epoch_time_millis: read_long(reply.borrowed_ref()),
        }))
    }
}
