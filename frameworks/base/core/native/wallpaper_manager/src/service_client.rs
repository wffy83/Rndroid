// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/WallpaperManager.java
// Copyright (C) 2009 The Android Open Source Project

//! Stateless original IWallpaperManager proxy reached by SystemUI WakefulnessLifecycle.
//! No WallpaperManager.sGlobals, listener registry or WallpaperManagerService is embedded.
#![deny(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use binder::{binder_impl::FIRST_CALL_TRANSACTION, SpIBinder};
use native_binder_failure_sdk::{BinderTransactionFailure, write_int};
use native_bundle_object_client::Bundle;
use native_handler_runtime::CallbackFailure;

/// Original nullable IWallpaperManager.Stub.asInterface result supplied by ServicesModule.
#[derive(Clone)]
pub struct WallpaperService(SpIBinder);
impl WallpaperService {
    /// The original typed proxy around this actual service Binder; no lookup or fallback here.
    pub fn from_binder(binder: SpIBinder) -> Self { Self(binder) }
    /// Original oneway notifyWakingUp. Request construction failures are not RemoteException;
    /// the original Binder transport supplies the checked Remote-only catch fact.
    pub fn notify_waking_up(&self, x: i32, y: i32, extras: Option<&Bundle>)
        -> Result<(), BinderTransactionFailure> {
        self.notify(FIRST_CALL_TRANSACTION + 27, binder::binder_impl::FLAG_ONEWAY, false,
            x, y, extras)
    }
    /// Original synchronous notifyGoingToSleep, retaining its reply readException behavior.
    pub fn notify_going_to_sleep(&self, x: i32, y: i32, extras: Option<&Bundle>)
        -> Result<(), BinderTransactionFailure> {
        self.notify(FIRST_CALL_TRANSACTION + 28, 0, true, x, y, extras)
    }
    fn notify(&self, code: u32, flags: u32, reply: bool, x: i32, y: i32, extras: Option<&Bundle>)
        -> Result<(), BinderTransactionFailure> {
        let result = native_binder_failure_sdk::transact_with_descriptor(&self.0,
            &"android.app.IWallpaperManager".encode_utf16().collect::<Vec<_>>(),
            code, flags, reply, |mut parcel| {
                write_int(&mut parcel, x)?;
                write_int(&mut parcel, y)?;
                // Parcel.writeTypedObject(extras,0) presence word, then the SAME Bundle's
                // original writeToParcel body/ALLOW_FDS finally; no APP map or byte snapshot.
                write_int(&mut parcel, i32::from(extras.is_some()))?;
                if let Some(extras) = extras {
                    Bundle::write_nullable_typed(&mut parcel, Some(extras))?;
                }
                Ok(())
            })?;
        if !reply { return Ok(()); }
        let parcel = result.parcel.ok_or_else(|| BinderTransactionFailure {
            failure: CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IWallpaperManager synchronous native reply is absent")), remote_exception: false,
        })?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref())
    }
}
