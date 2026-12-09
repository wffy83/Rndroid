// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IAndroidFuture completion for the IME's Void, text and integer commands.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY,
    TransactionCode};
use binder::{declare_binder_interface, BinderFeatures, Interface, SpIBinder, StatusCode, Strong};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use crate::native_editor_info::extracted_text::ExtractedText;
use crate::native_editor_info::surrounding_text::SurroundingText;
use crate::native_parcel_owner::value::{read_typed_parcelable_value, write_typed_parcelable_value,
    ParcelableCreatorMatch, TypedParcelableCreator};
use crate::native_spannable::{PlainText, TextLease};
use std::{sync::{Arc, Condvar, Mutex, PoisonError}, time::Duration};

/// Original generated Binder descriptor.
pub const DESCRIPTOR: &str = "com.android.internal.infra.IAndroidFuture";
const COMPLETE: TransactionCode = FIRST_CALL_TRANSACTION;
/// Parcel.VAL_NULL written by writeValue(null).
const VAL_NULL: i32 = -1;
const VAL_STRING: i32 = 0;
const VAL_INTEGER: i32 = 1;
const VAL_PARCELABLE: i32 = 4;
const VAL_CHARSEQUENCE: i32 = 10;

/// Values passed by the reached input-method AndroidFuture overloads.
#[derive(Clone)]
pub enum FutureValue {
    /// The null value, including a successful Void completion.
    Null,
    /// The original Integer value.
    Integer(i32),
    /// The original CharSequence, with styles when requested.
    Text(TextLease),
    /// A copy of the editor's surrounding text, with Parcelable spans.
    Surrounding(Arc<SurroundingText>),
    /// The original editor text, selection, partial edit bounds and hint.
    Extracted(Arc<ExtractedText>),
}

const EDITOR_PARCELABLE: TypedParcelableCreator<FutureValue> = TypedParcelableCreator {
    required_class: "android.os.Parcelable",
    lookup: |name| {
        if name.iter().copied().eq(SurroundingText::CLASS.encode_utf16()) {
            ParcelableCreatorMatch::Creator(|parcel| SurroundingText::read_from_parcel(parcel)
                .map(|text| FutureValue::Surrounding(Arc::new(text))))
        } else if name.iter().copied().eq(ExtractedText::CLASS.encode_utf16()) {
            ParcelableCreatorMatch::Creator(|parcel| ExtractedText::read_from_parcel(parcel)
                .map(|text| FutureValue::Extracted(Arc::new(text))))
        } else { ParcelableCreatorMatch::Unimplemented }
    },
    object_to_string: |value| match value {
        FutureValue::Surrounding(value) => (SurroundingText::CREATOR.object_to_string)(value),
        FutureValue::Extracted(value) => value.default_to_string(),
        _ => Err(status(StatusCode::BAD_VALUE)),
    },
};

type Completion = Result<FutureValue, CallbackFailure>;

/// Receiver of a completed AndroidFuture result.
pub trait IAndroidFuture: Interface {
    /// Original complete(resultContainer), including exceptional completion.
    fn complete(&self, result: Completion) -> Result<(), CallbackFailure>;
}
declare_binder_interface! {
    IAndroidFuture[DESCRIPTOR] {
        native: BnAndroidFuture(on_transact), proxy: BpAndroidFuture {},
        stability: binder::binder_impl::Stability::default(),
        as_interface: java, framework_binder_dispatch: configure,
    }
}
impl IAndroidFuture for Binder<BnAndroidFuture> {
    fn complete(&self, result: Completion) -> Result<(), CallbackFailure> { self.0.complete(result) }
}
impl IAndroidFuture for BpAndroidFuture {
    fn complete(&self, result: Completion) -> Result<(), CallbackFailure> {
        native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(), COMPLETE, FLAG_ONEWAY, false, |mut parcel| {
                write_int(&mut parcel, 1)?; // writeTypedObject presence
                write_int(&mut parcel, 1)?; // isDone
                write_completion(&mut parcel, &result)
            }).map(|_| ()).map_err(|error| error.failure)
    }
}

fn status(failure: StatusCode) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(failure.into())
}

fn read_int(parcel: &BorrowedParcel<'_>) -> Result<i32, CallbackFailure> {
    parcel.read::<i32>().map_err(status)
}

fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    native_binder_death::proxy::write_int(parcel, value)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
}

fn write_string(parcel: &mut BorrowedParcel<'_>, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
    native_binder_death::proxy::write_string16(parcel, value)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
}

fn write_completion(parcel: &mut BorrowedParcel<'_>, result: &Completion) -> Result<(), CallbackFailure> {
    let value = match result {
        Ok(value) => value,
        Err(error) => {
            write_int(parcel, 1)?; // exceptional
            return write_failure(parcel, error);
        }
    };
    write_int(parcel, 0)?;
    match value {
        FutureValue::Null => write_int(parcel, VAL_NULL),
        FutureValue::Integer(value) => {
            write_int(parcel, VAL_INTEGER)?;
            write_int(parcel, *value)
        }
        FutureValue::Text(text) if text.text().as_any().is::<PlainText>() => {
            write_int(parcel, VAL_STRING)?;
            let units = text.text().string_value()?;
            write_string(parcel, Some(units.as_slice()))
        }
        FutureValue::Text(text) => {
            write_int(parcel, VAL_CHARSEQUENCE)?;
            crate::native_text_utils::parcel::write_char_sequence(Some(&text.resident()), parcel, 0)
        }
        FutureValue::Surrounding(text) => write_typed_parcelable_value(parcel, Some(text.as_ref()),
            SurroundingText::CLASS, SurroundingText::write_to_parcel),
        FutureValue::Extracted(text) => write_typed_parcelable_value(parcel, Some(text.as_ref()),
            ExtractedText::CLASS, ExtractedText::write_to_parcel),
    }
}

fn write_failure(parcel: &mut BorrowedParcel<'_>, error: &CallbackFailure) -> Result<(), CallbackFailure> {
    let mut next = native_throwable_sdk::borrowed_readout(error);
    if next.is_none() {
        write_int(parcel, 1)?;
        write_int(parcel, 0)?;
        write_string(parcel, Some(&"java.lang.RuntimeException".to_utf16_vec()))?;
        write_string(parcel, Some(&error.to_string().to_utf16_vec()))?;
        write_string(parcel, Some(&[]))?;
    }
    let mut visited = Vec::new();
    while let Some(exception) = next {
        if visited.contains(&exception.context) { break; }
        visited.push(exception.context);
        let root = unsafe { exception.root() };
        let description = root.as_ref().and_then(|root| unsafe { root.description.as_ref() });
        let class = description.and_then(|description| description.resolved_class_name())
            .unwrap_or("java.lang.RuntimeException");
        let cause = unsafe { exception.cause() }.ok().flatten();
        write_int(parcel, 1)?;
        if class == "android.os.ParcelableException" {
            let cause = cause.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let root = unsafe { cause.root() }.ok_or_else(|| status(StatusCode::BAD_VALUE))?;
            let description = unsafe { root.description.as_ref() }.ok_or_else(|| status(StatusCode::BAD_VALUE))?;
            let cause_class = description.resolved_class_name().unwrap_or("java.lang.RuntimeException");
            write_int(parcel, 1)?;
            write_string(parcel, Some(&class.to_utf16_vec()))?;
            write_string(parcel, Some(&cause_class.to_utf16_vec()))?;
            return write_string(parcel, description.message());
        }
        write_int(parcel, 0)?;
        write_string(parcel, Some(&class.to_utf16_vec()))?;
        let fallback;
        let message = match description {
            Some(description) => description.message(),
            None => {
                fallback = error.to_string().to_utf16_vec();
                Some(fallback.as_slice())
            }
        };
        write_string(parcel, message)?;
        let mut trace = Vec::new();
        if let Some(root) = root.filter(|root| !root.stack_trace_empty) {
            for index in 0..5 {
                let Some(frame) = (unsafe { native_thread_client::StackTrace::format_borrowed_frame(root.trace, index) })
                else { break; };
                if index != 0 { trace.push(u16::from(b'\n')); }
                trace.extend("\tat ".encode_utf16());
                trace.extend(String::from_utf8_lossy(&frame).encode_utf16());
            }
        }
        write_string(parcel, Some(&trace))?;
        next = cause;
    }
    write_int(parcel, 0)
}

fn read_completion(parcel: &BorrowedParcel<'_>) -> Result<Completion, CallbackFailure> {
    if read_int(parcel)? != 0 {
        return read_failure_text(parcel).map(|message| Err(CallbackFailure::new(std::io::Error::other(message))));
    }
    let start = parcel.get_data_position();
    let value = match read_int(parcel)? {
        VAL_NULL => FutureValue::Null,
        VAL_INTEGER => FutureValue::Integer(read_int(parcel)?),
        VAL_PARCELABLE => {
            unsafe { parcel.set_data_position(start) }.map_err(status)?;
            read_typed_parcelable_value(parcel, &EDITOR_PARCELABLE)?.unwrap_or(FutureValue::Null)
        }
        VAL_STRING => native_binder_death::proxy::read_string16_original(parcel)?
            .map_or(FutureValue::Null, |value| FutureValue::Text(PlainText::from_owned(value).rooted())),
        VAL_CHARSEQUENCE => crate::native_text_utils::parcel::read_char_sequence(parcel)?
            .map_or(FutureValue::Null, |text| FutureValue::Text(text.rooted())),
        _ => return Err(status(StatusCode::BAD_VALUE)),
    };
    Ok(Ok(value))
}

fn read_failure_text(parcel: &BorrowedParcel<'_>) -> Result<String, CallbackFailure> {
    let mut message = String::new();
    while read_int(parcel)? != 0 {
        let parcelable = read_int(parcel)? != 0;
        let read = || native_binder_death::proxy::read_string16_original(parcel)
            .map(|value| value.as_ref().map_or_else(|| "null".into(), |text| String::from_utf16_lossy(text)));
        let class = read()?;
        if parcelable {
            if class != "android.os.ParcelableException" { return Err(status(StatusCode::BAD_VALUE)); }
            let cause = read()?;
            let detail = read()?;
            if !message.is_empty() { message.push_str("\nCaused by: "); }
            message.push_str(&format!("{class}: {cause}: {detail}"));
            return Ok(message);
        }
        let detail = read()?;
        let stack = read()?;
        use std::fmt::Write;
        if !message.is_empty() { message.push_str("\nCaused by: "); }
        let _ = write!(&mut message, "{class}: {detail}\n{stack}");
    }
    Ok(message)
}
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    (code == COMPLETE).then_some(Endpoint {
        binder_class: std::any::type_name::<BnAndroidFuture>(),
        method_name: "complete", transaction_code: code as i32,
        trace_name: Some("AIDL::java::IAndroidFuture::complete::server"),
    })
}
fn on_transact(future: &dyn IAndroidFuture, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(endpoint)?;
    let result = (|| {
        if read_int(data)? == 0 || read_int(data)? == 0 { return Err(status(StatusCode::BAD_VALUE)); }
        let result = read_completion(data)?;
        crate::native_parcel_owner::enforce_no_data_avail(data)?;
        future.complete(result)
    })();
    super::finish_dispatch(&mut dispatch, result, data, reply)
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
        _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
            native_framework_binder_dispatch_client::preopen(endpoint, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}

/// Caller side of a not-yet-done AndroidFuture<Void>: its Binder goes into the Parcel and
/// `wait` blocks like CompletableFutureUtil.getResult until the receiver completes it.
pub struct VoidFuture(PendingFuture);

pub(crate) struct PendingFuture { state: Arc<WaitState>, binder: Strong<dyn IAndroidFuture> }

enum State { Pending, Complete(Completion), Cancelled }
struct WaitState { done: Mutex<State>, condition: Condvar }
struct LocalCompletion(Arc<WaitState>);
impl Interface for LocalCompletion {}
impl IAndroidFuture for LocalCompletion {
    fn complete(&self, result: Completion) -> Result<(), CallbackFailure> {
        let mut state = self.0.done.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(*state, State::Pending) {
            *state = State::Complete(result);
            self.0.condition.notify_all();
        }
        Ok(())
    }
}
impl PendingFuture {
    pub(crate) fn new() -> Self {
        let state = Arc::new(WaitState { done: Mutex::new(State::Pending), condition: Condvar::new() });
        let binder = BnAndroidFuture::new_binder(LocalCompletion(state.clone()), BinderFeatures::default());
        Self { state, binder }
    }

    pub(crate) fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        write_int(parcel, 1)?; // writeTypedObject presence
        write_int(parcel, 0)?; // pending AndroidFuture
        native_binder_death::proxy::write_strong_binder(parcel, Some(&self.binder.as_binder()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    pub(crate) fn cancel(&self) -> bool {
        let mut state = self.state.done.lock().unwrap_or_else(PoisonError::into_inner);
        if !matches!(*state, State::Pending) { return false; }
        *state = State::Cancelled;
        self.state.condition.notify_all();
        true
    }

    pub(crate) fn wait(&self, timeout: Option<Duration>) -> Option<Completion> {
        let pending = |state: &mut State| matches!(*state, State::Pending);
        let state = self.state.done.lock().unwrap_or_else(PoisonError::into_inner);
        let state = match timeout {
            None => self.state.condition.wait_while(state, pending).unwrap_or_else(PoisonError::into_inner),
            Some(timeout) => self.state.condition.wait_timeout_while(state, timeout, pending)
                .unwrap_or_else(PoisonError::into_inner).0,
        };
        match &*state {
            State::Complete(result) => Some(result.clone()),
            State::Pending | State::Cancelled => None,
        }
    }
}
impl VoidFuture {
    /// New not-done future with its local IAndroidFuture Binder.
    pub fn new() -> Self {
        Self(PendingFuture::new())
    }
    /// The Binder written by writeToParcel for a not-done future.
    pub fn binder(&self) -> SpIBinder { self.0.binder.as_binder() }
    /// Waits for the remote completion.
    pub fn wait(&self) -> Result<(), CallbackFailure> {
        match self.0.wait(None) {
            Some(Ok(FutureValue::Null)) => Ok(()),
            Some(Err(error)) => Err(error),
            _ => Err(status(StatusCode::BAD_VALUE)),
        }
    }
}

/// Receiver side: completes the caller's remote future with a Void value, as
/// AndroidFuture.complete(null) does through mRemoteOrigin.
pub fn complete_remote_void(future: Option<SpIBinder>) -> Result<(), CallbackFailure> {
    complete_remote(future, Ok(FutureValue::Null))
}

pub(crate) fn complete_remote(future: Option<SpIBinder>, result: Completion) -> Result<(), CallbackFailure> {
    let Some(future) = future else { return Ok(()); };
    let remote: Strong<dyn IAndroidFuture> = future.into_interface()
        .map_err(|status| native_binder_failure_sdk::status_to_callback_failure(binder::Status::from(status)))?;
    match remote.complete(result) {
        Err(failure) if native_binder_death::is_remote_callback_failure(&failure) => Ok(()),
        result => result,
    }
}

pub(crate) struct ResultTarget(Option<SpIBinder>);

impl ResultTarget {
    pub(crate) fn read(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
        if read_int(parcel)? == 0 { return Ok(None); }
        if read_int(parcel)? != 0 {
            let _already_completed = read_completion(parcel)?;
            return Ok(Some(Self(None)));
        }
        match parcel.read::<Option<SpIBinder>>() {
            Ok(binder) => Ok(Some(Self(binder))),
            Err(error) => Err(status(error)),
        }
    }

    pub(crate) fn complete(&self, result: Completion) -> Result<(), CallbackFailure> {
        complete_remote(self.0.clone(), result)
    }
}
