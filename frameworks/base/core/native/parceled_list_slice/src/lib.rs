// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ParceledListSlice.java
// Copyright (C) 2011 The Android Open Source Project

//! Original BaseParceledListSlice/ParceledListSlice shared Framework owner.
//! Typed concrete Parcelable creators replace VM reflection, not list/chunk/Binder behavior.
#![deny(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use crate::native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

const MAX_IPC_SIZE: i32 = 64 * 1024; // IBinder.getSuggestedMaxIpcSizeBytes().
const FIRST_CALL_TRANSACTION: u32 = 1;

/// An actual concrete Parcelable's original creator and writer. Only a same
/// Framework owner instantiates this crate; no APP type/vtable crosses an ABI.
pub trait ParcelableElement: Send + Sync + 'static {
    /// Original Parcelable class name written once by Parcel.writeParcelableCreator.
    fn class_name() -> &'static str;
    /// Original writer on the same Parcel, with the original return-value flags.
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure>;
    /// Original nullable CREATOR result. A null is dereferenced by the list reader.
    fn read_from_parcel(parcel: &BorrowedParcel<'_>)
        -> Result<Option<Self>, CallbackFailure> where Self: Sized;
}

/// Same original slice, list reference and one-shot parceling flag. The
/// anonymous retriever owns this slice until Binder destruction; completion
/// clears only its mList reference, outside any element writer/callback.
pub struct ParceledListSlice<T: ParcelableElement> {
    list: Mutex<Option<Arc<Vec<Arc<T>>>>>,
    inline_count_limit: AtomicI32,
    has_been_parceled: AtomicBool,
}
impl<T: ParcelableElement> ParceledListSlice<T> {
    /// Original constructor retains this result list; Property Arc identity is unchanged.
    pub fn new(list: Vec<Arc<T>>) -> Arc<Self> {
        Arc::new(Self { list: Mutex::new(Some(Arc::new(list))),
            inline_count_limit: AtomicI32::new(i32::MAX),
            has_been_parceled: AtomicBool::new(false) })
    }
    /// Original setInlineCountLimit, including zero/negative values.
    pub fn set_inline_count_limit(&self, count: i32) {
        self.inline_count_limit.store(count, Ordering::Relaxed);
    }
    fn live_list(&self) -> Result<Arc<Vec<Arc<T>>>, CallbackFailure> {
        let list = { self.list.lock().unwrap_or_else(|e| e.into_inner()).clone() };
        list.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn clear_list(&self) {
        let old = self.list.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(old);
    }
    fn element(&self, index: i32) -> Result<Arc<T>, CallbackFailure> {
        let list = self.live_list()?;
        list.get(index as usize).cloned().ok_or_else(|| {
            let message = format!("Index {index} out of bounds for length {}", list.len());
            native_throwable_sdk::index_out_of_bounds_message(
                Some(&message.to_utf16_vec()))
        })
    }
    /// Original N/creator/inline entries/zero/retriever ordered protocol, with
    /// actual dest.dataSize() checked before each element. Failures retain the
    /// one-shot flag and all partial writes; no rollback or unbounded flat array.
    pub fn write_to_parcel(self: &Arc<Self>, dest: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        // Java uses a plain check followed by a store, not compare-and-exchange.
        if self.has_been_parceled.load(Ordering::Relaxed) {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Can't Parcel a ParceledListSlice more than once".to_utf16_vec())));
        }
        self.has_been_parceled.store(true, Ordering::Relaxed);
        let list = self.live_list()?;
        let count = list.len() as i32;
        proxy::write_int(dest, count).map_err(status_to_callback_failure)?;
        if count <= 0 { return Ok(()); }
        // T is one concrete class; its non-null first object supplies its same
        // class creator. No RTTI/class hierarchy emulation or second value copy.
        proxy::write_string16(dest, Some(
            &T::class_name().to_utf16_vec())).map_err(status_to_callback_failure)?;
        let mut index = 0;
        while index < count && index < self.inline_count_limit.load(Ordering::Relaxed)
            && dest.get_data_size() < MAX_IPC_SIZE {
            proxy::write_int(dest, 1).map_err(status_to_callback_failure)?;
            self.element(index)?.write_to_parcel(dest, flags)?;
            index += 1;
        }
        if index < count {
            proxy::write_int(dest, 0).map_err(status_to_callback_failure)?;
            let binder = self.retriever(count, 0, flags)?;
            proxy::write_strong_binder(dest, Some(&binder)).map_err(status_to_callback_failure)?;
        }
        Ok(())
    }

    fn retriever(self: &Arc<Self>, count: i32, first: i32, flags: i32) -> Result<binder::SpIBinder, CallbackFailure> {
        let context = Arc::into_raw(Arc::new(Retriever { slice: self.clone(), count, first, flags })).cast();
        let raw = unsafe { native_parceled_list_slice_new_retriever(context, retrieve::<T>, release::<T>) };
        // The C++ constructor consumes context even on allocation failure.
        unsafe { binder::unstable_api::new_spibinder(raw.cast()) }
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)
    }
}

/// Splits a typed Native parcelable list at the same IPC limit as a Java slice.
pub(crate) fn native_wire_parts<T: ParcelableElement>(mut entries: Vec<T>)
    -> Result<(Vec<T>, i32, Option<binder::SpIBinder>), CallbackFailure> {
    const TYPED_REPLY_HEADER: i32 = 128;
    if entries.is_empty() { return Ok((entries, 0, None)); }
    let count = i32::try_from(entries.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    let mut parcel = crate::native_parcel_owner::parcel::Parcel::obtain()?;
    let mut inline = 0;
    for entry in &entries {
        let fits = parcel.with_borrowed(|scratch| {
            entry.write_to_parcel(scratch, 1)?;
            Ok::<_, CallbackFailure>(scratch.get_data_size() < MAX_IPC_SIZE - TYPED_REPLY_HEADER)
        })?;
        if !fits { break; }
        inline += 1;
    }
    let tail = entries.split_off(inline);
    if tail.is_empty() { return Ok((entries, 0, None)); }
    let slice = ParceledListSlice::new(tail.into_iter().map(Arc::new).collect());
    let binder = slice.retriever(count, inline as i32, 1)?;
    Ok((entries, count - inline as i32, Some(binder)))
}

struct Retriever<T: ParcelableElement> {
    slice: Arc<ParceledListSlice<T>>,
    count: i32,
    first: i32,
    flags: i32,
}
impl<T: ParcelableElement> Retriever<T> {
    fn on_transact(&self, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        // Original null check is BEFORE reading i and outside the RuntimeException
        // catch. Each later mList.get reads the same live nullable field again.
        let list_is_null = { self.slice.list.lock().unwrap_or_else(|e| e.into_inner()).is_none() };
        if list_is_null {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Attempt to transfer null list, did transfer finish?".to_utf16_vec())));
        }
        let mut index = proxy::read_int(data);
        let result = (|| {
            proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
            while index < self.count && reply.get_data_size() < MAX_IPC_SIZE {
                proxy::write_int(reply, 1).map_err(status_to_callback_failure)?;
                self.slice.element(index.wrapping_sub(self.first))?.write_to_parcel(reply, self.flags)?;
                index += 1;
            }
            if index < self.count {
                proxy::write_int(reply, 0).map_err(status_to_callback_failure)?;
            } else {
                self.slice.clear_list();
            }
            Ok(())
        })();
        if let Err(failure) = &result {
            if native_throwable_sdk::borrowed_readout(failure)
                .map_or(false, |readout| readout.operations.runtime_exception) {
                self.slice.clear_list();
            }
        }
        result
    }
}

extern "C" {
    fn native_parceled_list_slice_new_retriever(context: *const c_void,
        retrieve: unsafe extern "C" fn(*const c_void, *const c_void, *mut c_void, *mut c_void) -> i32,
        release: unsafe extern "C" fn(*const c_void)) -> *mut c_void;
}
// Original JavaBBinder destructor releases its enclosing Java Binder root;
// this same C++ retriever destructor releases that original Rust slice lease.
// ABI-INTEROP: JavaBBinder
unsafe extern "C" fn release<T: ParcelableElement>(context: *const c_void) {
    drop(Arc::from_raw(context.cast::<Retriever<T>>()));
}
// Same original JavaBBinder::onTransact language boundary, called directly by
// the original BBinder subclass on its current transaction thread/Parcels.
// ABI-INTEROP: JavaBBinder, BBinder::onTransact
unsafe extern "C" fn retrieve<T: ParcelableElement>(context: *const c_void,
    data: *const c_void, reply: *mut c_void, session: *mut c_void) -> i32 {
    let original = &*context.cast::<Retriever<T>>();
    let data = BorrowedParcel::from_raw(data.cast_mut().cast()).expect("same borrowed request");
    let mut reply = BorrowedParcel::from_raw(reply.cast()).expect("same borrowed reply");
    let Err(failure) = original.on_transact(&data, &mut reply) else { return 0; };
    // Same Framework Runtime/JavaBBinder catch and actual transaction flags.
    // The C++ platform_end performs the original finally with these same Parcels.
    let local = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
    if recovery::native_framework_binder_dispatch_owner_mode(session) == 2 {
        let handled = recovery::native_framework_binder_dispatch_owner_report_oneway_exception(
            session, &local, false);
        // Defer uncaught fatal to platform_end; retain its original lease, including opaque.
        recovery::native_framework_binder_dispatch_owner_end(session);
        return if handled { 0 } else { binder::StatusCode::UNKNOWN_TRANSACTION as i32 };
    }
    let result = recovery::recover_original_sync_failure(session, failure, &mut reply);
    let result = match result { Ok(result) => Ok(result),
        Err(failure) => recovery::escape_original_sync_failure(session, failure) };
    recovery::native_framework_binder_dispatch_owner_end(session);
    match result {
        Ok(OriginalSyncReply::Written) => 0,
        Ok(OriginalSyncReply::Escaped(code)) => code as i32,
        Err(_) => binder::StatusCode::INVALID_OPERATION as i32,
    }
}

fn read_element<T: ParcelableElement>(parcel: &BorrowedParcel<'_>, creator_present: bool)
    -> Result<Arc<T>, CallbackFailure> {
    if !creator_present { return Err(native_throwable_sdk::null_pointer_failure()); }
    T::read_from_parcel(parcel)?.map(Arc::new)
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn retrieve_failure(failure: native_binder_failure_sdk::BinderTransactionFailure,
    index: i32, count: i32) -> CallbackFailure {
    if !failure.remote_exception { return failure.failure; }
    let Some(cause) = native_throwable_sdk::retained_cause(&failure.failure) else {
        return failure.failure; // Unavailable stays the actual failure, never a guessed cause.
    };
    let message = format!("Failure retrieving array; only received {index} of {count}");
    proxy::bad_parcelable_message_cause(Some(&message.to_utf16_vec()), cause)
}

/// Original CREATOR's ordered inline and plain Binder continuation reads.
/// The same actual concrete creator is used for every element. Reply/data
/// owners recycle on success and every error, and only a genuine RemoteException
/// is wrapped at the original retriever catch with its actual retained cause.
pub fn read_list_from_parcel<T: ParcelableElement>(parcel: &BorrowedParcel<'_>)
    -> Result<Vec<Arc<T>>, CallbackFailure> {
    let count = proxy::read_int(parcel);
    if count < 0 {
        let message = format!("Illegal Capacity: {count}");
        return Err(native_throwable_sdk::illegal_argument_message(
            Some(&message.to_utf16_vec())));
    }
    let mut result = Vec::new();
    result.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    if count <= 0 { return Ok(result); }
    let creator = proxy::read_string16(parcel);
    if let Some(class) = &creator {
        if class != &T::class_name().to_utf16_vec() {
            // VM class lookup is removed, not emulated. This selected platform
            // cohort supplies the concrete T creator; unknown creators are explicit.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ParceledListSlice concrete Parcelable creator is not paired")));
        }
    }
    let mut index = 0;
    while index < count {
        if proxy::read_int(parcel) == 0 { break; }
        result.push(read_element::<T>(parcel, creator.is_some())?);
        index += 1;
    }
    if index >= count { return Ok(result); }
    let retriever = proxy::read_strong_binder(parcel);
    read_remaining(index, count, creator.is_some(), retriever.as_ref(), |entry| result.push(entry))?;
    Ok(result)
}

/// Completes a typed Native list using the same original Binder continuation.
pub(crate) fn read_native_wire_tail<T: ParcelableElement>(mut values: Vec<T>, remaining: i32,
    retriever: Option<&binder::SpIBinder>)
    -> Result<Vec<T>, CallbackFailure> {
    let first = i32::try_from(values.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    let remaining_count = usize::try_from(remaining).map_err(|_| native_throwable_sdk::illegal_argument_message(None))?;
    let count = first.checked_add(remaining).ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    values.try_reserve_exact(remaining_count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    read_remaining::<T>(first, count, true, retriever, |entry| {
        // Each decoded row was wrapped by read_element and has no other owner.
        values.push(Arc::into_inner(entry).expect("new Parcelable row"));
    })?;
    Ok(values)
}

fn read_remaining<T: ParcelableElement>(mut index: i32, count: i32, creator_present: bool,
    retriever: Option<&binder::SpIBinder>, mut receive: impl FnMut(Arc<T>)) -> Result<(), CallbackFailure> {
    while index < count {
        let retriever = retriever.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let transaction = proxy::transact_plain_typed(retriever, FIRST_CALL_TRANSACTION, 0, true,
            |mut data| proxy::write_int(&mut data, index)).map_err(|status| {
                let remote_exception = native_binder_death::is_remote_aidl_exception_status(&status);
                retrieve_failure(native_binder_failure_sdk::BinderTransactionFailure {
                    failure: status_to_callback_failure(status), remote_exception }, index, count)
            })?;
        // Original transact boolean is deliberately ignored by BaseParceledListSlice.
        let reply = transaction.parcel.expect("requested original reply Parcel");
        crate::native_parcel_owner::read_original_sync_exception(reply.borrowed_ref())
            .map_err(|status| {
                let remote_exception = native_binder_death::is_remote_aidl_exception_status(&status);
                retrieve_failure(native_binder_failure_sdk::BinderTransactionFailure {
                    failure: status_to_callback_failure(status), remote_exception }, index, count)
            })?;
        while index < count && proxy::read_int(reply.borrowed_ref()) != 0 {
            receive(read_element::<T>(reply.borrowed_ref(), creator_present)?);
            index += 1;
        }
    }
    Ok(())
}
