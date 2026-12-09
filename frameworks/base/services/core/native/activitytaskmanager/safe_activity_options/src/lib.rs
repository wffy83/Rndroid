// Copyright (C) 2017 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! SafeActivityOptions construction with the original, still-active caller identity.

#[cfg(not(native_services_image))]
extern crate self as native_safe_activity_options;

use native_framework::{native_activity_options::{self,ActivityOptionsReference},
    native_bundle::Bundle,native_handler_runtime::CallbackFailure};
use binder::binder_impl::Parcel;
use std::sync::Arc;

/// The same original WM object retained by PendingIntentRecord.Key.options.
pub struct SafeActivityOptions {
    original_options: ActivityOptionsReference,
    original_calling_pid: i32,
    original_calling_uid: u32,
}
impl std::fmt::Debug for SafeActivityOptions {
    fn fmt(&self, out:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        out.debug_struct("SafeActivityOptions").field("original_calling_pid",&self.original_calling_pid)
            .field("original_calling_uid",&self.original_calling_uid).finish_non_exhaustive()
    }
}
impl SafeActivityOptions {
    /// fromBundle constructs ActivityOptions first, then captures the still-active
    /// Binder identity in the SafeActivityOptions constructor. A null bundle is
    /// represented by the caller as no SafeActivityOptions, not a basic object.
    pub fn from_marshaled_bundle(bytes:&[u8],pid:i32,uid:u32)->Result<Arc<Self>,CallbackFailure> {
        let parcel=Parcel::unmarshal(bytes).map_err(|error|
            native_framework::native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let bundle=Bundle::read_nullable(parcel.borrowed_ref()).map_err(|error|
            native_framework::native_binder_failure_sdk::status_to_callback_failure(error.into()))?
            .ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "NativeBoundary: nonnull PendingIntent options transport contained a null Bundle")))?;
        Self::from_bundle(&bundle, pid, uid)
    }

    /// Uses the original lazy Bundle, including strong Binder values.
    pub fn from_bundle(bundle: &Bundle, pid: i32, uid: u32) -> Result<Arc<Self>, CallbackFailure> {
        bundle.set_defusable(true);
        let original_options = native_activity_options::from_launch_bundle(bundle)?;
        Ok(Arc::new(Self { original_options,original_calling_pid:pid,original_calling_uid:uid }))
    }
    /// Constructs the original options before clearing the Recents caller's identity.
    pub fn from_recents_bundle(bundle: &Bundle, pid: i32, uid: u32) -> Result<Arc<Self>, CallbackFailure> {
        bundle.set_defusable(true);
        let original_options = native_activity_options::from_recents_launch_bundle(bundle)?;
        Ok(Arc::new(Self { original_options, original_calling_pid: pid, original_calling_uid: uid }))
    }
    /// Original immutable constructor identity; no calling-identity clear occurs here.
    pub fn original_calling_identity(&self)->(i32,u32) {
        (self.original_calling_pid,self.original_calling_uid)
    }
    /// Same original ActivityOptions allocation, including creator mode. Callers
    /// cannot replace it with sender ComponentOptions' deprecated BAL boolean.
    pub fn original_options(&self)->&ActivityOptionsReference { &self.original_options }
}
