// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.app.IRequestFinishCallback: a oneway requestFinish (transaction 1).
//! Activity creates the stub for ActivityClientController.onBackPressed; the ATMS
//! controller holds the proxy only for the duration of that call.
use binder::binder_impl::{Binder, BorrowedParcel, IBinderInternal, TransactionCode,
    FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::{declare_binder_interface, FromIBinder, Interface, SpIBinder, StatusCode, Strong};

/// The original one-method callback interface.
pub trait IRequestFinishCallback: Interface {
    /// Original oneway requestFinish.
    fn request_finish(&self) -> binder::Result<()>;
}

declare_binder_interface! {
    IRequestFinishCallback["android.app.IRequestFinishCallback"] {
        native: BnRequestFinishCallback(on_transact),
        proxy: BpRequestFinishCallback,
    }
}

impl IRequestFinishCallback for Binder<BnRequestFinishCallback> {
    fn request_finish(&self) -> binder::Result<()> { self.0.request_finish() }
}

impl IRequestFinishCallback for BpRequestFinishCallback {
    fn request_finish(&self) -> binder::Result<()> {
        self.binder.clone().transact(FIRST_CALL_TRANSACTION, FLAG_ONEWAY, |_| Ok(()))?;
        Ok(())
    }
}

fn on_transact(callback: &dyn IRequestFinishCallback, code: TransactionCode,
    _data: &BorrowedParcel<'_>, _reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if code != FIRST_CALL_TRANSACTION { return Err(StatusCode::UNKNOWN_TRANSACTION); }
    // A oneway method has no reply; the generated Stub drops a thrown RemoteException.
    let _ = callback.request_finish();
    Ok(())
}

/// Original Stub.asInterface for the nullable Binder read by the ATMS Stub.
pub fn from_binder(binder: Option<SpIBinder>)
    -> Result<Option<Strong<dyn IRequestFinishCallback>>, StatusCode> {
    binder.map(<dyn IRequestFinishCallback as FromIBinder>::try_from).transpose()
}
