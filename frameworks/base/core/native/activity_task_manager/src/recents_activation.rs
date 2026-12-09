// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IActivityTaskManager.startActivityFromRecents.

use super::ActivityTaskManager;
use binder::binder_impl::{FIRST_CALL_TRANSACTION, TransactionCode};
use native_binder_failure_sdk::{self as wire, BinderTransactionFailure};
use crate::native_bundle::Bundle;
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;

/// Order of startActivityFromRecents in the product's IActivityTaskManager.aidl.
pub const TRANSACTION_START_ACTIVITY_FROM_RECENTS: TransactionCode = FIRST_CALL_TRANSACTION + 13;

/// Stub.asInterface preserves a same-process Bundle and the caller's Binder identity.
pub type LocalStartActivityFromRecents =
    unsafe fn(*mut c_void, i32, Option<&Bundle>) -> Result<i32, CallbackFailure>;

impl ActivityTaskManager {
    /// Launches the selected existing Task through the original ATMS singleton.
    pub fn start_activity_from_recents(&self, task_id: i32, options: Option<&Bundle>)
        -> Result<i32, BinderTransactionFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.start_activity_from_recents)(local.context, task_id, options) }
                .map_err(|failure| BinderTransactionFailure {
                    remote_exception: native_binder_death::is_remote_callback_failure(&failure),
                    failure,
                });
        }
        let descriptor = "android.app.IActivityTaskManager".to_utf16_vec();
        let reply = wire::transact_with_descriptor(&self._binder, &descriptor,
            TRANSACTION_START_ACTIVITY_FROM_RECENTS, 0, true, |mut data| {
                wire::write_int(&mut data, task_id)?;
                wire::write_int(&mut data, i32::from(options.is_some()))?;
                if let Some(options) = options {
                    Bundle::write_nullable(&mut data, Some(options))
                        .map_err(|status| wire::status_to_callback_failure(status.into()))?;
                }
                Ok(())
            })?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            remote_exception: false,
            failure: CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IActivityTaskManager.startActivityFromRecents has no synchronous reply")),
        })?;
        let body = parcel.borrowed_ref();
        wire::read_exception(body)?;
        Ok(native_binder_death::proxy::read_int(body))
    }
}
