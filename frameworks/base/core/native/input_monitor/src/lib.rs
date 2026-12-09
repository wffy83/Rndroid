// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputMonitor.java
// Copyright (C) 2019 The Android Open Source Project

//! Original Framework InputMonitor value, its InputChannel/SurfaceControl fields,
//! and IInputMonitorHost local/proxy invocation. No InputService state is copied.
#![deny(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::BorrowedParcel, SpIBinder};
use native_binder_death::{failure::status_to_callback_failure, proxy};
use crate::native_framework_input_channel::InputChannel;
use native_handler_runtime::CallbackFailure;
use crate::native_surface_control_client::SurfaceControl;
use std::sync::Arc;

pub mod sdk_owner;

/// Original same-process IInputMonitorHost implementation. The service provides
/// this exact Stub alongside its Binder; it is not a second monitor authority.
pub trait InputMonitorHost: Send + Sync {
    /// Original InputMonitorHost.pilferPointers delegates to NativeInputManager.
    fn pilfer_pointers(&self) -> Result<(), CallbackFailure>;
    /// Original InputMonitorHost.dispose removes the same spy window/channel.
    fn dispose(&self) -> Result<(), CallbackFailure>;
}
/// Original Stub.asInterface outcome. Remote transport retains its real Binder;
/// a local constructor stores this same Stub's direct virtual methods.
pub struct Host {
    binder: SpIBinder,
    local: Option<Arc<dyn InputMonitorHost>>,
}
impl Host {
    /// Same locally constructed Stub and Binder identity, not a registry lookup.
    pub fn from_local(binder: SpIBinder, implementation: Arc<dyn InputMonitorHost>) -> Self {
        Self { binder, local: Some(implementation) }
    }
    /// Original nonnull remote Stub.asInterface result after Parcel reading.
    pub fn from_binder(binder: SpIBinder) -> Self { Self { binder, local: None } }
    fn call(&self, code: u32) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local {
            return match code { 1 => local.pilfer_pointers(), 2 => local.dispose(), _ => unreachable!() };
        }
        // Original generated IInputMonitorHost is oneway, with no reply/readException.
        proxy::transact_with_descriptor(&self.binder,
            &"android.view.IInputMonitorHost".to_utf16_vec(),
            code, binder::binder_impl::FLAG_ONEWAY, false, |_| Ok(()))
            .map(drop).map_err(status_to_callback_failure)
    }
}
/// Original immutable three fields. There is no implicit dispose on value Drop:
/// field owners release their own native resources, and explicit dispose keeps
/// its original channel -> surface -> host order and failure boundary.
pub struct InputMonitor {
    channel: Arc<InputChannel>,
    host: Host,
    surface: Arc<SurfaceControl>,
}
impl InputMonitor {
    /// Original generated constructor assigns/validates each field in order.
    pub fn new(channel: Option<Arc<InputChannel>>, host: Option<Host>,
        surface: Option<Arc<SurfaceControl>>) -> Result<Arc<Self>, CallbackFailure> {
        let channel = channel.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let host = host.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let surface = surface.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Arc::new(Self { channel, host, surface }))
    }
    /// Returns the same original final InputChannel object, not a duplicated fd.
    pub fn input_channel(&self) -> Arc<InputChannel> { self.channel.clone() }
    /// Original host invocation; rethrowFromSystemServer itself throws at the catch site.
    pub fn pilfer_pointers(&self) -> Result<(), CallbackFailure> {
        self.host.call(1).map_err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
    }
    /// Failure before host invocation leaves the original earlier releases committed.
    pub fn dispose(&self) -> Result<(), CallbackFailure> {
        self.channel.dispose();
        self.surface.release()?;
        self.host.call(2).map_err(native_binder_death::remote_exception::rethrow_callback_failure_from_system_server)
    }
    /// Original Parcelable fields/flags. The InputChannel return-value bit is
    /// passed through, so its post-write disposal remains at this exact point.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        proxy::write_int(parcel, 1).map_err(status_to_callback_failure)?;
        self.channel.write_to_parcel(parcel, flags & 1 != 0);
        proxy::write_strong_binder(parcel, Some(&self.host.binder)).map_err(status_to_callback_failure)?;
        proxy::write_int(parcel, 1).map_err(status_to_callback_failure)?;
        self.surface.write_to_parcel(parcel, flags)
    }
    /// Original CREATOR reads all three nullable wire fields, THEN the generated
    /// NonNull validations run. Reading failures are not turned into absence.
    pub fn read_from_parcel(parcel: &mut BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let channel = if proxy::read_int(parcel) != 0 {
            Some(Arc::new(InputChannel::read_from_parcel(parcel)))
        } else { None };
        let host = proxy::read_strong_binder(parcel).map(Host::from_binder);
        let surface = if proxy::read_int(parcel) != 0 {
            let surface = SurfaceControl::new_uninitialized();
            surface.read_from_parcel(Some(parcel))?;
            Some(surface)
        } else { None };
        Self::new(channel, host, surface)
    }
}
