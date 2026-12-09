// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WindowContainerTransactionCallback inner Stub and applySyncTransaction ingress.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, WpIBinder};
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_binder_constructor_abi::{Bytes, Implementation, Method, Result as ConstructorResult};
use native_framework_binder_client::LocalInterface;
use native_handler_runtime::CallbackFailure;
use crate::native_surface_control_client::{Transaction, sdk_transaction::TransactionObject};
use crate::native_transition_player_sdk::TransactionCallbackDeclaration;
use std::{ffi::c_void, sync::{Arc, Mutex}};
const DESCRIPTOR: &str = "android.window.IWindowContainerTransactionCallback";
struct CallbackObject {
    declaration: TransactionCallbackDeclaration,
    source: SourceBinding,
    peer: Mutex<Option<WpIBinder>>,
}
struct Root { _enclosing: Reference, _source: Reference }
fn rooted(enclosing: Reference, source: Reference) -> Reference {
    unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(Root { _enclosing: enclosing, _source: source })).cast(),
        retain_root, release_root ) }
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_root(data: *const c_void) { Arc::increment_strong_count(data.cast::<Root>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_root(data: *const c_void) { drop(Arc::from_raw(data.cast::<Root>())); }
impl CallbackObject {
    fn root(&self) -> Result<Reference, CallbackFailure> {
        let source = self.source.rooted().ok_or_else(|| boundary("WCT callback original source retired"))?;
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { (self.declaration.root)(self.declaration.object.as_ptr(), output.as_mut_ptr()) })?;
        Ok(rooted(unsafe { output.assume_init() }, source))
    }
    fn invoke(&self, id: i32, transaction: Option<&Arc<TransactionObject>>) -> Result<(), CallbackFailure> {
        let _root = self.root()?;
        let transaction = transaction.map(TransactionObject::as_reference);
        complete(unsafe { (self.declaration.ready)(self.declaration.object.as_ptr(), id,
            transaction.as_ref().map_or(std::ptr::null(), |value| value)) })
    }
    fn as_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        // Acquire before the same final inner Stub's carrier escapes.
        let root = self.root()?;
        let mut peer = self.peer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(peer) = peer.as_ref().and_then(WpIBinder::promote) { return Ok(peer); }
        let method = Method { code: FIRST_CALL_TRANSACTION, name: bytes("onTransactionReady"),
            trace: bytes("AIDL::java::IWindowContainerTransactionCallback::onTransactionReady::server") };
        let implementation = Implementation { context: Box::into_raw(Box::new(self.clone())).cast(),
            release: release_peer, on_transact };
        let result = unsafe { native_binder_sdk_new_attached_rooted(implementation, &root,
            bytes(DESCRIPTOR), bytes("android.window.WindowContainerTransactionCallback$1"),
            &method, 1, false,std::ptr::null(),std::ptr::null_mut()) };
        complete(result.failure)?;
        let mut binder = unsafe { binder::unstable_api::new_spibinder(result.binder.cast()) }
            .ok_or_else(|| boundary("WCT callback omitted its original Binder carrier"))?;
        let local = Box::new(LocalCallback { owner: self.clone(), _root: root });
        if !unsafe { native_framework_binder_client::attach_interface(&binder, DESCRIPTOR,
            Box::into_raw(local).cast(), (&LOCAL as *const LocalTable).cast(), release_local) } {
            return Err(boundary("WCT callback original attachInterface rejected"));
        }
        *peer = Some(binder.downgrade());
        Ok(binder)
    }
}
struct LocalCallback { owner: Arc<CallbackObject>, _root: Reference }
struct LocalTable { ready: unsafe fn(*mut c_void, i32, Option<&Arc<TransactionObject>>) -> Result<(), CallbackFailure> }
static LOCAL: LocalTable = LocalTable { ready: local_ready };
unsafe fn local_ready(data: *mut c_void, id: i32, transaction: Option<&Arc<TransactionObject>>)
    -> Result<(), CallbackFailure> { (*data.cast::<LocalCallback>()).owner.invoke(id, transaction) }
// API: M:android.os.Binder#attachInterface(android.os.IInterface,String)
unsafe extern "C" fn release_local(data: *mut c_void) { drop(Box::from_raw(data.cast::<LocalCallback>())); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_peer(data: *mut c_void) { drop(Box::from_raw(data.cast::<Arc<CallbackObject>>())); }
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
unsafe extern "C" fn on_transact(data: *mut c_void, code: u32, input: *const c_void,
    _: *mut c_void, status: *mut i32) -> *mut c_void {
    if code != FIRST_CALL_TRANSACTION { *status = binder::StatusCode::UNKNOWN_TRANSACTION as i32;
        return std::ptr::null_mut(); }
    finished((|| {
        let parcel = BorrowedParcel::from_raw(input.cast_mut().cast())
            .ok_or_else(|| boundary("WCT callback original request Parcel absent"))?;
        let id = native_binder_death::proxy::read_int(&parcel);
        let transaction = if native_binder_death::proxy::read_int(&parcel) != 0 {
            Some(TransactionObject::new(Transaction::from_parcel(&parcel)?))
        } else { None };
        native_binder_failure_sdk::enforce_no_data_avail(&parcel)?;
        (*data.cast::<Arc<CallbackObject>>()).invoke(id, transaction.as_ref())
    })())
}
/// Same incoming callback Binder and original Stub.asInterface local view.
pub struct TransactionCallbackReference { binder: SpIBinder, local: Option<LocalInterface> }
/// Original checked membership retained separately from the unchanged Throwable.
pub struct CallbackCallFailure {
    /// Same owned failure/source.
    pub original: CallbackFailure,
    /// True only from the actual Binder/local checked-error producer.
    pub remote_exception: bool,
}
impl TransactionCallbackReference {
    /// The same nonnull input Binder. No new callback identity or local wire clone.
    pub fn from_binder(binder: SpIBinder) -> Arc<Self> {
        let local = LocalInterface::query(&binder, DESCRIPTOR);
        Arc::new(Self { binder, local })
    }
    /// Original local call/oneway proxy; return is admission, not client apply completion.
    pub fn on_transaction_ready(&self, id: i32, transaction: Option<&Arc<TransactionObject>>)
        -> Result<(), CallbackCallFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalTable>().ready)(local.context(), id, transaction) }
                .map_err(|original| CallbackCallFailure {
                    remote_exception: native_binder_death::is_remote_callback_failure(&original), original });
        }
        native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), FIRST_CALL_TRANSACTION, FLAG_ONEWAY, false,
            |mut parcel| {
                native_binder_death::failure::write_int(&mut parcel, id)?;
                native_binder_death::failure::write_int(&mut parcel, i32::from(transaction.is_some()))?;
                if let Some(transaction) = transaction {
                    transaction.with_transaction(|transaction| transaction.write_to_parcel(&mut parcel, 0))?;
                }
                Ok(())
            }).map(|_| ()).map_err(|failure| CallbackCallFailure {
                original: failure.failure, remote_exception: failure.remote_exception })
    }
}
fn bytes(value: &str) -> Bytes { Bytes { data: value.as_ptr(), length: value.len() } }
extern "C" { fn native_binder_sdk_new_attached_rooted(implementation: Implementation, source: *const Reference,
    descriptor: Bytes, class: Bytes, methods: *const Method, method_count: usize, sid: bool,declaration:*const native_binder_constructor_abi::Declaration,logical_out:*mut Reference) -> ConstructorResult; }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain_object(data: *const c_void) { Arc::increment_strong_count(data.cast::<CallbackObject>()); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_object(data: *const c_void) { drop(Arc::from_raw(data.cast::<CallbackObject>())); }
unsafe fn object(reference: &Reference) -> Result<Arc<CallbackObject>, CallbackFailure> {
    if !reference.has_class(OBJECT_REFERENCE_CLASS.identity()) {
        return Err(boundary("WCT callback reference has another allocating issuer"));
    }
    retain_object(reference.as_ptr());
    Ok(Arc::from_raw(reference.as_ptr().cast()))
}
/// Original callback's inner Binder field construction, without eager native carrier allocation.
/// # Safety
/// declaration/source/output are live same-version typed constructor loans.
// API: C:android.os.Binder#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_callback_sdk_new(
    declaration: *const TransactionCallbackDeclaration, source: *const SourceBinding,
    output: *mut SharedReference) -> *mut c_void {
    finished((|| {
        let declaration = declaration.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        let source = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        let owner = Arc::new(CallbackObject { declaration, source, peer: Mutex::new(None) });
        let reference = Reference::from_class_parts(Arc::into_raw(owner).cast(), retain_object, release_object, OBJECT_REFERENCE_CLASS.identity());
        // The Stub's synchronized peer and shared callback declaration allow Binder retirement.
        output.write(SharedReference::from_owned(reference));
        Ok(())
    })())
}
/// Applies a nonempty WindowContainerTransaction through the original controller.
/// # Safety
/// The transaction is an allocating-owner reference borrowed for the call.
// API: M:android.window.WindowOrganizer#applyTransaction(android.window.WindowContainerTransaction)
#[no_mangle]
pub unsafe extern "C" fn native_window_organizer_sdk_apply_transaction(
    transaction: *const Reference,
) -> *mut c_void {
    finished((|| {
        let transaction = crate::native_window_container_transaction::WindowContainerTransaction::from_borrowed_reference(
            transaction.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        )?;
        if transaction.is_empty() {
            return Ok(());
        }
        let controller = crate::native_activity_task_manager_framework::window_organizer::window_controller()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        controller.apply_transaction(transaction)
    })())
}

/// Original Singleton evaluation before nullable callback's same mInterface.asBinder.
/// # Safety
/// Nullable transaction/callback are live allocating-owner references; output is writable.
// API: M:android.window.WindowOrganizer#applySyncTransaction(android.window.WindowContainerTransaction,android.window.WindowContainerTransactionCallback)
#[no_mangle]
pub unsafe extern "C" fn native_window_organizer_sdk_apply_sync_transaction(
    transaction: *const Reference, callback: *const Reference, output: *mut i32) -> *mut c_void {
    finished((|| {
        let controller = crate::native_activity_task_manager_framework::window_organizer::window_controller()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let transaction = transaction.as_ref().map(|reference|
            crate::native_window_container_transaction::WindowContainerTransaction::from_borrowed_reference(reference)).transpose()?;
        let callback = callback.as_ref().map(|reference| object(reference)).transpose()?;
        let binder = callback.as_ref().map(CallbackObject::as_binder).transpose()?;
        output.write(controller.apply_sync_transaction(transaction, binder.as_ref())?);
        Ok(())
    })())
}
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
fn finished(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

/// Original WindowOrganizer.startNewTransition, returning WMCore's actual nullable token.
/// # Safety
/// A supplied WCT is a live allocating-owner reference and output is writable.
// API: M:android.window.WindowOrganizer#startNewTransition(int,android.window.WindowContainerTransaction)
#[no_mangle]
pub unsafe extern "C" fn native_window_organizer_sdk_start_new_transition(
    transition_type: i32, transaction: *const Reference,
    output: *mut *mut binder::unstable_api::AIBinder,
) -> *mut c_void {
    finished((|| {
        let controller = crate::native_activity_task_manager_framework::window_organizer::window_controller()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let transaction = transaction.as_ref().map(|reference|
            crate::native_window_container_transaction::WindowContainerTransaction::from_borrowed_reference(reference)).transpose()?;
        let token = controller.start_new_transition(transition_type, transaction.as_deref())?;
        let token = token.as_ref().map_or(std::ptr::null_mut(), |token| {
            let raw = token.as_raw();
            AIBinder_incStrong(raw);
            raw
        });
        output.write(token);
        Ok(())
    })())
}

/// Original WindowOrganizer.startTransition on an already allocated WMCore transition.
/// # Safety
/// The nullable token and WCT are live synchronous loans.
// API: M:android.window.WindowOrganizer#startTransition(android.os.IBinder,android.window.WindowContainerTransaction)
#[no_mangle]
pub unsafe extern "C" fn native_window_organizer_sdk_start_transition(
    token: *mut binder::unstable_api::AIBinder, transaction: *const Reference,
) -> *mut c_void {
    finished((|| {
        let controller = crate::native_activity_task_manager_framework::window_organizer::window_controller()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let transaction = transaction.as_ref().map(|reference|
            crate::native_window_container_transaction::WindowContainerTransaction::from_borrowed_reference(reference)).transpose()?;
        let token = borrow_binder(token);
        controller.start_transition(token.as_ref(), transaction.as_deref())
    })())
}

/// Original WindowOrganizer.finishTransition and its real sync ID.
/// # Safety
/// Binder, WCT and callback are nullable original issuer loans; output is writable.
// API: M:android.window.WindowOrganizer#finishTransition(android.os.IBinder,android.window.WindowContainerTransaction,android.window.WindowContainerTransactionCallback)
#[no_mangle]
pub unsafe extern "C" fn native_window_organizer_sdk_finish_transition(
    token: *mut binder::unstable_api::AIBinder, transaction: *const Reference,
    callback: *const Reference, output: *mut i32,
) -> *mut c_void {
    finished((|| {
        let controller = crate::native_activity_task_manager_framework::window_organizer::window_controller()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let transaction = transaction.as_ref().map(|reference|
            crate::native_window_container_transaction::WindowContainerTransaction::from_borrowed_reference(reference)).transpose()?;
        let callback = callback.as_ref().map(|reference| object(reference)).transpose()?;
        let binder = callback.as_ref().map(CallbackObject::as_binder).transpose()?;
        let token = borrow_binder(token);
        output.write(controller.finish_transition(token.as_ref(), transaction.as_deref(), binder.as_ref())?);
        Ok(())
    })())
}

extern "C" {
    fn AIBinder_incStrong(token: *mut binder::unstable_api::AIBinder);
}

unsafe fn borrow_binder(token: *mut binder::unstable_api::AIBinder) -> Option<binder::SpIBinder> {
    if token.is_null() {
        return None;
    }
    AIBinder_incStrong(token);
    binder::unstable_api::new_spibinder(token)
}

static OBJECT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
