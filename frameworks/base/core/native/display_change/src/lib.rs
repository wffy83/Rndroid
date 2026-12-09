// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IDisplayChangeWindowController/Callback proxy and class-object
//! holders. Local asInterface invokes the same object; only remote calls use IPC.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use binder::{SpIBinder, WpIBinder, binder_impl::BorrowedParcel};
use native_application_abi::{Reference, SourceBinding};
use native_binder_constructor_abi::{Bytes, Implementation, Method, Result as ConstructorResult};
use crate::native_display_area_info::DisplayAreaInfo;
use crate::native_display_change_sdk::ControllerCallbacks;
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
use crate::native_window_container_transaction::WindowContainerTransaction;
use std::{ffi::c_void, sync::Arc};

/// Original synchronous callback object/asInterface owner.
pub mod callback;
/// Original oneway controller Stub/class peer and asInterface owner.
pub mod controller;
mod sdk_owner;
pub use callback::Callback;
pub use controller::{Controller, ControllerObject};
/// Original checked catch fact travels with the same producer failure.
pub struct CallFailure {
    /// Original retained Throwable/native completion.
    pub original: CallbackFailure,
    /// True only for the actual original RemoteException producer.
    pub remote_exception: bool,
}
impl CallFailure {
    /// Local direct call does not synthesize a transaction status.
    pub fn local(original: CallbackFailure) -> Self {
        let remote_exception = native_binder_death::is_remote_callback_failure(&original);
        Self { original, remote_exception }
    }
}
impl From<native_binder_failure_sdk::BinderTransactionFailure> for CallFailure {
    fn from(failure: native_binder_failure_sdk::BinderTransactionFailure) -> Self {
        Self { original: failure.failure, remote_exception: failure.remote_exception }
    }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    native_binder_failure_sdk::write_int(parcel, value)
}
fn write_info(parcel: &mut BorrowedParcel<'_>, info: Option<&Arc<DisplayAreaInfo>>) -> Result<(), CallbackFailure> {
    write_int(parcel, i32::from(info.is_some()))?;
    if let Some(info) = info { info.write_to_parcel(parcel, 0)?; }
    Ok(())
}
fn read_info(parcel: &BorrowedParcel<'_>) -> Result<Option<Arc<DisplayAreaInfo>>, CallbackFailure> {
    if native_binder_death::proxy::read_int(parcel) == 0 { Ok(None) }
    else { DisplayAreaInfo::read_from_parcel(parcel).map(Some) }
}
fn write_transaction(parcel: &mut BorrowedParcel<'_>, value: Option<&Arc<WindowContainerTransaction>>) -> Result<(), CallbackFailure> {
    write_int(parcel, i32::from(value.is_some()))?;
    if let Some(value) = value { value.write_to_parcel(parcel)?; }
    Ok(())
}
extern "C" {
    fn native_binder_sdk_new_attached_rooted(implementation: Implementation, source: *const Reference,
        descriptor: Bytes, class: Bytes, methods: *const Method, count: usize, sid: bool,declaration:*const native_binder_constructor_abi::Declaration,logical_out:*mut Reference) -> ConstructorResult;
}
fn bytes(value: &str) -> Bytes { Bytes { data: value.as_ptr(), length: value.len() } }
