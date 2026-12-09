// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! EventLog's actual Native failures, not Java exception constructors or a type registry.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, fmt, sync::Arc};

/// Primitive record/encoding failure at its original operation.
#[derive(Clone, Copy, Debug)]
pub enum Fault {
    /// Required byte array or readEvents argument is absent.
    Null,
    /// Absolute ByteBuffer/array range failed.
    Bounds { /// Original index.
        index: i32, /// Requested count.
        count: i32, /// Current limit or fixed array length.
        limit: i32 },
    /// Relative read exhausted the current buffer limit.
    Underflow,
    /// The original encoded ByteBuffer cannot hold its next store.
    Overflow,
    /// ByteBuffer.limit rejected its argument.
    Limit { /// Requested limit.
        value: i32, /// Fixed capacity.
        capacity: i32 },
    /// ByteBuffer.position rejected its argument.
    Position { /// Requested position.
        value: i32, /// Current limit.
        limit: i32 },
    /// An event payload contains an unknown signed type byte.
    UnknownType(i8),
    /// withNewData's encoded bytes exceed the original 16-bit payload bound.
    PayloadTooLong,
    /// The encoded list has more than 255 entries.
    ArrayTooLong,
    /// Original fixed array allocation received a negative length.
    NegativeArray(i32),
    /// Original System.arraycopy failed on the actual source/destination range.
    Copy(crate::native_byte_array_storage::CopyError),
}
impl Fault {
    pub(in crate::native_event_log) fn caught_by_get_data(self) -> bool {
        matches!(self, Self::Underflow | Self::Limit {..} | Self::Position {..} | Self::UnknownType(_))
    }
}
impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null EventLog argument"),
            Self::Bounds { index, count, limit } => write!(f,"limit={limit} index={index} length={count}"),
            Self::Underflow => f.write_str("Truncated entry payload"),
            Self::Overflow => f.write_str("Event payload buffer overflow"),
            Self::Limit { value, capacity } => write!(f,"Bad limit {value}/{capacity}"),
            Self::Position { value, limit } => write!(f,"Bad position {value}/{limit}"),
            Self::UnknownType(value) => write!(f,"Unknown entry type: {value}"),
            Self::PayloadTooLong => f.write_str("Payload too long"),
            Self::ArrayTooLong => f.write_str("Object array too long"),
            Self::NegativeArray(value) => write!(f,"negative event array length: {value}"),
            Self::Copy(error) => write!(f,"EventLog arraycopy: {error:?}"),
        }
    }
}

/// One actual failure and its original Native capture. Event.lastError and an escaped WTF
/// handler retain this same Arc; no Java root/class flags or second capture are attached.
/// trace / owned native capture / original failure site / last failure/report holder drop.
pub struct Failure {
    kind: Fault,
    trace: *mut c_void,
}
unsafe impl Send for Failure {}
unsafe impl Sync for Failure {}
impl Failure {
    pub(in crate::native_event_log) fn capture(kind: Fault) -> Result<Arc<Self>, Error> {
        let trace = unsafe { native_thread_abi::native_stack_trace_capture() };
        if trace.is_null() { return Err(Error::Allocation); }
        Ok(Arc::new(Self { kind, trace }))
    }
    /// Actual primitive failure facts.
    pub fn kind(&self) -> Fault { self.kind }
    pub(in crate::native_event_log) fn diagnostic(self: &Arc<Self>) -> Result<crate::native_log_wtf::NativeDiagnosticCause, Error> {
        let owner: Arc<dyn std::error::Error + Send + Sync> = self.clone();
        // Original BufferUnderflowException has no message. Its Native kind
        // remains available without replacing CrashInfo's parent WTF message.
        let message=(!matches!(self.kind,Fault::Underflow)).then(||self.to_string());
        let description = native_throwable_text_abi::Description::utf8(
            "EventLog.PayloadFailure", message.as_deref());
        const RENDER: crate::native_log_wtf::NativePrinter = native_core_oj::native_throwable_text::print_native;
        // This same immutable error owns the trace; all code is in the original resident
        // Framework/Core products. Only this flat Native diagnostic enters the Native facet.
        unsafe { crate::native_log_wtf::NativeDiagnosticCause::new(owner, description, self.trace, RENDER) }
            .map_err(|failure| Error::Printing(failure.into()))
    }
}
impl Drop for Failure {
    fn drop(&mut self) { unsafe { native_thread_abi::native_stack_trace_release(self.trace); } }
}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.kind.fmt(f) }
}
impl fmt::Debug for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.kind.fmt(f) }
}
impl std::error::Error for Failure {}

/// Owned original completion. Foreign codec/collection/report failures are retained as-is,
/// never reclassified from text or dropped in favor of a successful empty payload.
#[derive(Debug)]
pub enum Error {
    /// Actual record/encoding failure with its own capture.
    Fault(Arc<Failure>),
    /// Native array/vector allocation failure.
    Allocation,
    /// Same actual Core codec, policy or receiving-collection failure.
    Core(CallbackFailure),
    /// Original liblog/Native IO failure.
    Io(std::io::Error),
    /// The original liblog read rejected a short event.
    EventTooShort,
    /// Original print/handler completion, including its owned primary/suppressed payload.
    Printing(crate::native_log_wtf::LogPrintFailure),
}
impl Error {
    pub(in crate::native_event_log) fn fault(kind: Fault) -> Self {
        Failure::capture(kind).map_or_else(|error| error, Self::Fault)
    }
    pub(in crate::native_event_log) fn array(error: crate::native_byte_array_storage::NewError) -> Self {
        match error {
            crate::native_byte_array_storage::NewError::Negative(length) => Self::fault(Fault::NegativeArray(length)),
            crate::native_byte_array_storage::NewError::Allocation => Self::Allocation,
        }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fault(error) => error.fmt(f), Self::Allocation => f.write_str("EventLog allocation failed"),
            Self::Core(error) => error.fmt(f), Self::Io(error) => error.fmt(f),
            Self::EventTooShort => f.write_str("Event too short"),
            Self::Printing(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Fault(value) => Some(value.as_ref()), Self::Core(value) => Some(value),
            Self::Io(value) => Some(value), Self::Printing(value)=>Some(value), _ => None }
    }
}
