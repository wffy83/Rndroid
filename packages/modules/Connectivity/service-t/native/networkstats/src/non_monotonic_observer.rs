// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsService.DropBoxNonMonotonicObserver, shared by its three recorders.
//! The retained Context supplies the original cached DropBoxManager on each callback.
// Callback errors retain their original Context, DropBox and data-sized OOME leases by value;
// boxing each Result solely for Clippy would allocate on the exception path.
#![allow(clippy::result_large_err)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(target_os = "android")]
use native_framework::native_long;
#[cfg(not(target_os = "android"))]
use native_long_client as native_long;
use native_utf16::EncodeUtf16 as _;
use crate::recorder::NonMonotonicObserver;
use native_context_sdk::{Error as DropBoxAddError, Context as NativeApplicationContext};
use native_handler_runtime::CallbackFailure;
use native_framework::native_network_stats::value::{DumpError, NetworkStats};
use native_throwable_print_abi::{BorrowedException, Cause};
use std::{collections::TryReserveError, error::Error as StdError, fmt};

const LOG_TAG: &str = "NetworkStats";
const DROPBOX_TAG: &str = "netstats_error";
const WARNING: &str = "Found non-monotonic values; saving to dropbox";



/// Original null receiver exception when getSystemService returned no DropBoxManager.
pub struct NullDropBoxManager(CallbackFailure);
impl NullDropBoxManager {
    fn new() -> Self {
        Self(native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to invoke virtual method 'void android.os.DropBoxManager.addText(java.lang.String, java.lang.String)' on a null object reference"
                .to_utf16_vec())))
    }
    /// Borrows the original creation-site exception while this lease remains live.
    pub fn readout(&self) -> BorrowedException {
        native_throwable_sdk::borrowed_readout(&self.0).unwrap_or(BorrowedException::UNAVAILABLE)
    }
    /// Transfers a retained original cause before dropping this local reference.
    pub fn into_cause(self) -> Cause {
        native_throwable_sdk::retained_cause(&self.0)
            .expect("specific constructor retains its original Throwable")
    }
}
impl fmt::Display for NullDropBoxManager {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("java.lang.NullPointerException: DropBoxManager.addText on null receiver")
    }
}
impl fmt::Debug for NullDropBoxManager {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl StdError for NullDropBoxManager {}

/// Original StringBuilder/CharArrayWriter data-sized OutOfMemoryError at this callback site.
pub struct ObserverAllocation {
    _allocation: TryReserveError,
    failure: CallbackFailure,
}
impl ObserverAllocation {
    fn new(allocation: TryReserveError) -> Self {
        Self { _allocation: allocation, failure: native_throwable_sdk::out_of_memory_failure() }
    }
    /// Borrows the original data-sized allocation failure at its original creation site.
    pub fn readout(&self) -> BorrowedException {
        native_throwable_sdk::borrowed_readout(&self.failure).unwrap_or(BorrowedException::UNAVAILABLE)
    }
    /// Transfers the same Throwable while releasing this wrapper's allocation diagnostics.
    pub fn into_cause(self) -> Cause {
        native_throwable_sdk::retained_cause(&self.failure)
            .expect("specific constructor retains its original Throwable")
    }
}
impl fmt::Display for ObserverAllocation {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("java.lang.OutOfMemoryError")
    }
}
impl fmt::Debug for ObserverAllocation {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl StdError for ObserverAllocation {}

/// Retained original producer failure from one non-monotonic callback.
#[derive(Debug)]
pub enum ObserverError {
    /// StringBuilder's data-sized allocation could not finish.
    Allocation(ObserverAllocation),
    /// NetworkStats value owner's dump/toString failed.
    Dump(DumpError),
    /// Context's original cached service lookup failed.
    Context(CallbackFailure),
    /// Context returned a null service and the following addText dereferenced it.
    NullManager(NullDropBoxManager),
    /// DropBoxManager.addText failed at its original call site.
    DropBox(DropBoxAddError),
}
impl ObserverError {
    /// Original local Throwable when this callback produced one. Other variants retain
    /// their independent Context/Binder producer leases, not a reconstructed local leaf.
    pub fn exception_readout(&self) -> Option<BorrowedException> {
        match self {
            Self::Allocation(error) => Some(error.readout()),
            Self::Dump(error) => error.exception_readout(),
            Self::NullManager(error) => Some(error.readout()),
            Self::Context(_) | Self::DropBox(_) => None,
        }
    }
}
impl fmt::Display for ObserverError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Allocation(error) => error.fmt(out),
            Self::Dump(error) => error.fmt(out),
            Self::Context(error) => error.fmt(out),
            Self::NullManager(error) => error.fmt(out),
            Self::DropBox(error) => error.fmt(out),
        }
    }
}
impl StdError for ObserverError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            Self::Allocation(error) => Some(error),
            Self::Dump(error) => Some(error),
            Self::Context(error) => Some(error),
            Self::NullManager(error) => Some(error),
            Self::DropBox(error) => Some(error),
        }
    }
}

fn append_ascii(output: &mut Vec<u16>, value: &str) -> Result<(), ObserverError> {
    debug_assert!(value.is_ascii());
    output.try_reserve(value.len())
        .map_err(|error| ObserverError::Allocation(ObserverAllocation::new(error)))?;
    output.extend(value.bytes().map(u16::from));
    Ok(())
}
fn append_cookie(output: &mut Vec<u16>, cookie: &str) -> Result<(), ObserverError> {
    output.try_reserve(cookie.len())
        .map_err(|error| ObserverError::Allocation(ObserverAllocation::new(error)))?;
    output.extend(cookie.encode_utf16());
    Ok(())
}
fn append_index(output: &mut Vec<u16>, index: i32) -> Result<(), ObserverError> {
    output.try_reserve(20)
        .map_err(|error| ObserverError::Allocation(ObserverAllocation::new(error)))?;
    native_long::append_decimal(output, i64::from(index));
    Ok(())
}
fn append_stats(output: &mut Vec<u16>, stats: &NetworkStats) -> Result<(), ObserverError> {
    let value = stats.to_string_utf16().map_err(ObserverError::Dump)?;
    output.try_reserve(value.len())
        .map_err(|error| ObserverError::Allocation(ObserverAllocation::new(error)))?;
    output.extend_from_slice(&value);
    Ok(())
}

/// Same Context identity is shared among all three Recorder references, without caching a
/// second DropBox manager or moving the service lookup before the original Log/StringBuilder.
#[derive(Clone)]
pub struct DropBoxNonMonotonicObserver {
    context: NativeApplicationContext,
}
impl DropBoxNonMonotonicObserver {
    /// Retain the original NetworkStatsService.mContext for all callback invocations.
    pub fn new(context: NativeApplicationContext) -> Self { Self { context } }
    fn add_text(&self, text: &[u16]) -> Result<(), ObserverError> {
        let manager = self.context.dropbox_manager().map_err(|error|
            ObserverError::Context(error.into_callback_failure()))?
            .ok_or_else(|| ObserverError::NullManager(NullDropBoxManager::new()))?;
        manager.add_text_utf16(DROPBOX_TAG, text).map_err(ObserverError::DropBox)
    }
}
impl NonMonotonicObserver for DropBoxNonMonotonicObserver {
    type Error = ObserverError;

    fn found_non_monotonic(&self, left: &NetworkStats, left_index: i32,
        right: &NetworkStats, right_index: i32, cookie: &str) -> Result<(), Self::Error> {
        let _ = native_log_output::warning_record(native_log_output::MAIN, LOG_TAG, WARNING);
        let mut text = Vec::new();
        append_ascii(&mut text, "found non-monotonic ")?;
        append_cookie(&mut text, cookie)?;
        append_ascii(&mut text, " values at left[")?;
        append_index(&mut text, left_index)?;
        append_ascii(&mut text, "] - right[")?;
        append_index(&mut text, right_index)?;
        append_ascii(&mut text, "]\nleft=")?;
        append_stats(&mut text, left)?;
        append_ascii(&mut text, "\nright=")?;
        append_stats(&mut text, right)?;
        append_ascii(&mut text, "\n")?;
        self.add_text(&text)
    }

    fn found_non_monotonic_single(&self, stats: &NetworkStats, index: i32,
        cookie: &str) -> Result<(), Self::Error> {
        let _ = native_log_output::warning_record(native_log_output::MAIN, LOG_TAG, WARNING);
        let mut text = Vec::new();
        append_ascii(&mut text, "Found non-monotonic ")?;
        append_cookie(&mut text, cookie)?;
        append_ascii(&mut text, " values at [")?;
        append_index(&mut text, index)?;
        append_ascii(&mut text, "]\nstats=")?;
        append_stats(&mut text, stats)?;
        append_ascii(&mut text, "\n")?;
        self.add_text(&text)
    }
}
