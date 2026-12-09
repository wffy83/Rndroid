// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IWindowSessionCallback and WMG's anonymous animator-scale callback.
//! There is no new Handler, scale cache or WMS/ValueAnimator state in this interface.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION,
    FLAG_ONEWAY, Proxy, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};

const DESCRIPTOR: &str = "android.view.IWindowSessionCallback";

/// The original same-object callback, also used directly for a local Binder.
pub trait IWindowSessionCallback: Interface {
    /// The same ValueAnimator owner processes scale synchronously on the caller.
    fn on_animator_scale_changed(&self, scale: f32) -> binder::Result<()>;
}
declare_binder_interface! {
    IWindowSessionCallback[DESCRIPTOR] {
        native: BnWindowSessionCallback(on_transact), proxy: BpWindowSessionCallback {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IWindowSessionCallback for Binder<BnWindowSessionCallback> {
    fn on_animator_scale_changed(&self, scale: f32) -> binder::Result<()> {
        self.0.on_animator_scale_changed(scale)
    }
}
impl IWindowSessionCallback for BpWindowSessionCallback {
    fn on_animator_scale_changed(&self, scale: f32) -> binder::Result<()> {
        let reply = native_binder_death::proxy::transact_with_descriptor_typed(
            &self.binder, &DESCRIPTOR.to_utf16_vec(),
            FIRST_CALL_TRANSACTION, FLAG_ONEWAY, false, |mut data| {
                // Parcel.cpp writeFloat/writeInt32 both writeAligned one 32-bit
                // word; preserve all float bits, including NaN, and the original
                // shared unchecked Parcel failure boundary without a new C API.
                native_binder_death::proxy::write_int(&mut data, scale.to_bits() as i32)
            })?;
        // The unversioned Java proxy ignores transact(false), with no reply read.
        drop(reply);
        Ok(())
    }
}

struct GlobalAnimatorScaleCallback;
impl Interface for GlobalAnimatorScaleCallback {}
impl IWindowSessionCallback for GlobalAnimatorScaleCallback {
    fn on_animator_scale_changed(&self, scale: f32) -> binder::Result<()> {
        #[cfg(native_framework_libcore)]
        let result = crate::native_value_animator::set_duration_scale(scale);
        #[cfg(not(native_framework_libcore))]
        let result = native_value_animator_client::set_duration_scale(scale);
        result.map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}

/// One original callback Binder, retained by the actual Session constructor.
#[derive(Clone)]
pub struct WindowSessionCallback(CallbackInterface);
#[derive(Clone)]
enum CallbackInterface {
    Generated(Strong<dyn IWindowSessionCallback>),
    Declared { binder: SpIBinder, local: std::sync::Arc<native_framework_binder_client::LocalInterface> },
}
impl WindowSessionCallback {
    /// Creates WMG's original callback only when openSession's argument is evaluated.
    /// No callback registration, scale read or eager service query runs here.
    pub fn new_global_scale_callback() -> Self {
        Self(CallbackInterface::Generated(BnWindowSessionCallback::new_binder(GlobalAnimatorScaleCallback,
            binder::BinderFeatures::default())))
    }
    /// Original Stub.asInterface keeps the true local implementation when available.
    pub fn from_binder(binder: SpIBinder) -> binder::Result<Self> {
        if let Some(local) = super::callback_declared::local_interface(&binder) {
            return Ok(Self(CallbackInterface::Declared { binder, local }));
        }
        if !binder.is_remote() {
            if let Ok(local) = binder.clone().into_interface::<dyn IWindowSessionCallback>() {
                return Ok(Self(CallbackInterface::Generated(local)));
            }
        }
        Ok(Self(CallbackInterface::Generated(Strong::new(Box::new(BpWindowSessionCallback::from_binder(binder)?)))))
    }
    /// Borrows the exact original Binder for Session's death registration.
    pub fn as_binder(&self) -> SpIBinder { match &self.0 {
        CallbackInterface::Generated(interface) => interface.as_binder(),
        CallbackInterface::Declared { binder, .. } => binder.clone(),
    } }
    /// Direct local or original oneway remote callback; failures keep their Status.
    pub fn on_animator_scale_changed(&self, scale: f32) -> binder::Result<()> {
        match &self.0 {
            CallbackInterface::Generated(interface) => interface.on_animator_scale_changed(scale),
            CallbackInterface::Declared { local, .. } => super::callback_declared::invoke_local(local, scale)
                .map_err(native_binder_failure_sdk::callback_failure_to_status),
        }
    }
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    (code == FIRST_CALL_TRANSACTION).then_some(Endpoint {
        binder_class: "android.view.WindowManagerGlobal$1",
        method_name: "onAnimatorScaleChanged",
        transaction_code: FIRST_CALL_TRANSACTION as i32,
        trace_name: Some("AIDL::java::IWindowSessionCallback::onAnimatorScaleChanged::server"),
    })
}
fn on_transact(callback: &dyn IWindowSessionCallback, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let scale = native_binder_death::proxy::read_float(data);
    let result = crate::native_parcel_owner::enforce_no_data_avail(data)
        .map_err(native_binder_failure_sdk::callback_failure_to_status)
        .and_then(|()| callback.on_animator_scale_changed(scale));
    if let Err(error) = result {
        return super::recover_failure(&mut dispatch, error, data, reply);
    }
    dispatch.finish(data, reply);
    Ok(())
}
// Original Binder header hook, paired with the existing shared dispatch owner.
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
    _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework_binder_dispatch_client::preopen(entry, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
