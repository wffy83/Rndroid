// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original synchronous IDisplayChangeWindowCallback asInterface/proxy. Local
//! direct invocation retains the same WindowContainerTransaction object.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use binder::{Interface, StatusCode};
use binder::binder_impl::{Binder, InterfaceClass, Remotable, TransactionCode};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{self as dispatch, Endpoint, Transaction};
use std::{ffi::CStr, fs::File, sync::Once};

/// Original generated continuation interface descriptor.
pub const DESCRIPTOR: &str = "android.view.IDisplayChangeWindowCallback";
/// Frame owner's exact same-platform local table; only its original Stub issues it.
pub struct LocalTable {
    /// Same nullable transaction; no wire/identity boundary on a local call.
    pub continue_display_change: unsafe fn(*mut c_void,
        Option<Arc<WindowContainerTransaction>>) -> Result<(), CallbackFailure>,
}
type Continuation = dyn Fn(Option<Arc<WindowContainerTransaction>>) -> Result<(), CallbackFailure>
    + Send + Sync;

/// Retained original Binder plus its same-process `asInterface` view.
pub struct Callback {
    binder: SpIBinder,
    local: Option<LocalInterface>,
    original: Option<Arc<Continuation>>,
}

struct CallbackStub(Arc<Continuation>);
impl Interface for CallbackStub {}

const CONTINUE: TransactionCode = binder::binder_impl::FIRST_CALL_TRANSACTION;
const ENDPOINT: Endpoint = Endpoint {
    binder_class: "com.android.server.wm.RemoteDisplayChangeController$1",
    method_name: "continueDisplayChange",
    transaction_code: CONTINUE as i32,
    trace_name: Some("AIDL::java::IDisplayChangeWindowCallback::continueDisplayChange::server"),
};

// ABI-INTEROP: JavaBBinder::onTransact
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void,
    flags: u32, _: *mut c_void) -> *mut c_void {
    if code == CONTINUE { dispatch::preopen(ENDPOINT, flags) } else { std::ptr::null_mut() }
}

impl Remotable for CallbackStub {
    fn get_descriptor() -> &'static str { DESCRIPTOR }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            dispatch::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("original IDisplayChangeWindowCallback Binder class") }
    }

    fn on_dump(&self, _: &File, _: &[&CStr]) -> Result<(), StatusCode> { Ok(()) }

    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        if code != CONTINUE {
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        }
        let mut dispatch = Transaction::enter(ENDPOINT)?;
        let result = (|| {
            unsafe { crate::native_framework_binder_dispatch_owner::begin_original_body(dispatch.platform_session())?; }
            let transaction = if native_binder_death::proxy::read_int(data) == 0 { None }
                else { Some(WindowContainerTransaction::read_from_parcel(data)?) };
            native_binder_failure_sdk::enforce_no_data_avail(data)?;
            (self.0)(transaction)?;
            native_binder_failure_sdk::write_no_exception_status(reply)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        })();
        if let Err(failure) = result {
            unsafe { crate::native_framework_binder_dispatch_owner::complete_original_failure(
                dispatch.platform_session(), failure, reply)?; }
        }
        dispatch.finish(data, reply);
        Ok(())
    }
}

impl Callback {
    /// Constructs the actual WMS continuation's original synchronous Binder Stub.
    pub fn new(continuation: impl Fn(Option<Arc<WindowContainerTransaction>>)
        -> Result<(), CallbackFailure> + Send + Sync + 'static) -> Arc<Self> {
        let original: Arc<Continuation> = Arc::new(continuation);
        let binder = Binder::new(CallbackStub(original.clone())).as_binder();
        Arc::new(Self { binder, local: None, original: Some(original) })
    }

    /// Original nullable asInterface caller invokes this only for a non-null binder.
    pub fn from_binder(binder: SpIBinder) -> Arc<Self> {
        let local = LocalInterface::query(&binder, DESCRIPTOR);
        let original = if binder.is_remote() { None } else {
            Binder::<CallbackStub>::try_from(binder.clone()).ok().map(|stub| stub.0.clone())
        };
        Arc::new(Self { binder, local, original })
    }
    /// The same incoming callback Binder, not a replacement identity.
    pub fn as_binder(&self) -> SpIBinder { self.binder.clone() }
    /// Original sync transaction 1 reads the reply even when transact returns false.
    pub fn continue_display_change(&self, transaction: Option<Arc<WindowContainerTransaction>>)
        -> Result<(), CallFailure> {
        if let Some(original) = &self.original {
            return original(transaction).map_err(CallFailure::local);
        }
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalTable>().continue_display_change)(
                local.context(), transaction) }.map_err(CallFailure::local);
        }
        let reply = native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), CONTINUE,
            0, true, |mut data| write_transaction(&mut data, transaction.as_ref()))
            .map_err(CallFailure::from)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| CallFailure::local(boundary(
            "DisplayChange callback synchronous reply is absent")))?;
        native_binder_failure_sdk::read_exception(parcel.borrowed_ref()).map_err(CallFailure::from)
    }
    /// Issuing asInterface object lease for the actual subclass's queued call.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
    }
    /// # Safety
    /// Reference is live through retain and comes from this same allocating owner.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !value.has_class(REFERENCE_CLASS.identity()) {
            return Err(boundary("DisplayChange callback Reference has another allocating owner"));
        }
        retain(value.as_ptr());
        Ok(Arc::from_raw(value.as_ptr().cast()))
    }
}
// API: M:android.view.IDisplayChangeWindowCallback#continueDisplayChange(android.window.WindowContainerTransaction)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Callback>()); }
// API: M:android.view.IDisplayChangeWindowCallback#continueDisplayChange(android.window.WindowContainerTransaction)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Callback>())); }

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
