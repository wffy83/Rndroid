// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ITextServicesManager cold Stub; session calls are not selected by startup.
use crate::textservices::service::TextServicesManagerService;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode};
use binder::{declare_binder_interface, Interface, SpIBinder};
use std::sync::Arc;

const DESCRIPTOR: &str = "com.android.internal.textservice.ITextServicesManager";
/// Original descriptor and cold Binder identity; no session/query wire is selected here.
pub trait ITextServicesManager: Interface {}
declare_binder_interface! {
    ITextServicesManager[DESCRIPTOR]{native:BnTextServicesManager(on_transact),proxy:BpTextServicesManager{},
        stability:binder::binder_impl::Stability::default(),}
}
// This allocation is the original Stub's actual strong authority reference,
// not a second service or a facade returning fake null/disabled responses.
struct Stub {
    _owner: Arc<TextServicesManagerService>,
}
impl Interface for Stub {}
impl ITextServicesManager for Stub {}
impl ITextServicesManager for Binder<BnTextServicesManager> {}
impl ITextServicesManager for BpTextServicesManager {}
pub(super) fn new(owner: Arc<TextServicesManagerService>) -> SpIBinder {
    BnTextServicesManager::new_binder(Stub { _owner: owner }, binder::BinderFeatures::default())
        .as_binder()
}
fn on_transact(
    _service: &dyn ITextServicesManager,
    _code: TransactionCode,
    _data: &BorrowedParcel<'_>,
    _reply: &mut BorrowedParcel<'_>,
) -> Result<(), binder::StatusCode> {
    // No current boot consumer invokes a text-service Binder method. This
    // unpaired session/query wire is explicit, not successful empty results.
    Err(binder::StatusCode::UNKNOWN_TRANSACTION)
}
