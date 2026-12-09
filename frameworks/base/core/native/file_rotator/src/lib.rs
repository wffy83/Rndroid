// Copyright (C) 2012 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/com/android/internal/util/FileRotator.java.
//! No internal lock: serialization belongs to the original caller. Not an AtomicFile protocol.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_long as native_long_client;

#[cfg(not(native_framework_libcore))]
extern crate self as native_file_rotator;
#[cfg(native_framework_libcore)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_framework::native_core_oj;

mod streams;
mod zip;
use native_file_path_client::{FilePath, OperationError, PathError, QueryError};
use native_long_client::{append_decimal, parse_decimal};
use native_throwable_text_abi::Description;
use native_throwable_print_abi::{BorrowedException, Cause};
use std::ffi::c_void;
use native_file_path_client::Query;
use std::collections::TryReserveError;
pub use streams::{Input, InputFailure, Output, OutputFailure};
pub use zip::DumpOutput;

/// Original reader/writer callback decides whether its OWN failure is an IOException.
/// Callbacks return their original typed failures, never panic to model a Java exception.
pub trait CallbackError: Send + Sync + 'static {
    fn is_io(&self) -> bool;
    /// Original OutOfMemoryError catch membership, separate from an IOException.
    fn is_oom(&self) -> bool { false }
    /// Original getMessage result, not Throwable.toString or a formatted cause chain.
    fn description(&self) -> Description;
    /// Borrow the original callback producer's Throwable, if its owner exposes it.
    fn exception_readout(&self) -> Option<BorrowedException> { None }
}
impl CallbackError for std::convert::Infallible {
    fn is_io(&self) -> bool {
        match *self {}
    }
    fn description(&self) -> Description {
        match *self {}
    }
}
pub enum Error<E> {
    Path(PathError),
    /// Failure created at the actual native format/policy boundary.
    Native(native_handler_runtime::CallbackFailure),
    /// Original InternalError from the shared native zlib operation.
    Compression(Option<Vec<u16>>),
    File(QueryError),
    Input(InputFailure),
    Output(OutputFailure),
    Callback(E),
    Allocation(TryReserveError),
    /// Original null directory-array dereference, not an IOException or empty list.
    DirectoryListNull,
    /// FileInfo's String.substring failure is NOT caught by its NumberFormatException catch.
    NameBounds {
        begin: usize,
        end: usize,
        length: usize,
    },
    /// rethrowAsIoException preserves this original non-IO cause and its message.
    WrappedIo {
        wrapper: WrappedRoot,
    },
    /// Message projection failed; never swallow this as a successfully logged IOException.
    Diagnostic(i32),
}
/// One original IOException(message,cause) Throwable lease, created at the rethrow point.
/// - 0 / member / canonical IOException and its original owned cause / wrapper final release.
pub struct WrappedRoot(native_handler_runtime::CallbackFailure);
impl WrappedRoot {
    fn readout(&self) -> BorrowedException {
        native_throwable_sdk::borrowed_readout(&self.0).unwrap_or(BorrowedException::UNAVAILABLE)
    }
    fn description(&self) -> Description {
        unsafe { self.readout().root().map_or_else(|| Description::failed(1),
            |root| (*root.description).duplicate()) }
    }
}
impl<E: CallbackError> Error<E> {
    /// Preserve the original caller's OOME catch without guessing from a diagnostic string.
    pub fn is_oom(&self) -> bool {
        match self {
            Self::Native(error) => native_throwable_sdk::has_catch_membership(error,
                native_throwable_sdk::CatchMembership::OutOfMemory),
            Self::Path(PathError::Allocation(_)) | Self::File(QueryError::Allocation(_))
            | Self::Allocation(_) => true,
            Self::File(QueryError::FileSystem(result)) => result.status() == 3,
            Self::Input(error) => error.is_oom(),
            Self::Output(error) => error.is_oom(),
            Self::Callback(error) => error.is_oom(),
            Self::WrappedIo { .. } | Self::Path(_) | Self::DirectoryListNull
            | Self::NameBounds { .. } | Self::Diagnostic(_) | Self::Compression(_) => false,
        }
    }
    /// Borrow a producer Throwable without changing catch membership or owner lifetime.
    pub fn exception_readout(&self) -> Option<BorrowedException> {
        match self {
            Self::Native(error) => native_throwable_sdk::borrowed_readout(error),
            Self::File(error) => error.policy_readout(),
            Self::Input(error) => error.exception_readout(),
            Self::Output(error) => error.exception_readout(),
            Self::Callback(error) => error.exception_readout(),
            Self::WrappedIo { wrapper } => Some(wrapper.readout()),
            Self::Path(_) | Self::Allocation(_)
            | Self::DirectoryListNull | Self::NameBounds { .. } | Self::Diagnostic(_) | Self::Compression(_) => None,
        }
    }
    /// Transfer this original error as a log Throwable cause, keeping every producer lease
    /// alive until the shared Log/RuntimeInit reporter finishes. Missing readout is explicit.
    pub fn into_cause(self) -> Cause where E: 'static {
        self.into_local_cause()
    }
    fn into_local_cause(self) -> Cause {
        unsafe extern "C" fn release<E>(raw: *mut c_void) {
            drop(Box::from_raw(raw.cast::<Error<E>>()));
        }
        let error = Box::new(self);
        let readout = error.exception_readout();
        let context = Box::into_raw(error).cast();
        Cause { context, release: Some(release::<E>), describe: None, print_stack: None,
            readout: readout.unwrap_or(BorrowedException {
                context, ..BorrowedException::UNAVAILABLE
            }) }
    }
    pub fn is_io(&self) -> bool {
        match self {
            Self::Native(error) => native_throwable_sdk::has_catch_membership(error,
                native_throwable_sdk::CatchMembership::IOException),
            Self::File(QueryError::FileSystem(result)) => result.status() == 4,
            Self::Input(error) => error.is_io(),
            Self::Output(error) => error.is_io(),
            Self::Callback(error) => error.is_io(),
            Self::WrappedIo { .. } => true,
            _ => false,
        }
    }
    pub fn description(&self) -> Description {
        match self {
            Self::Native(error) => unsafe { native_throwable_sdk::borrowed_readout(error)
                .and_then(|view| view.root()).and_then(|root| root.description.as_ref())
                .map_or_else(|| Description::failed(1), |description| description.duplicate()) },
            Self::Compression(message) => Description::owned_utf16("java.lang.InternalError", message.as_deref()),
            Self::Input(e) => e.description(),
            Self::Output(e) => e.description(),
            Self::File(QueryError::FileSystem(e)) => e.description(),
            Self::Callback(e) => e.description(),
            Self::WrappedIo { wrapper } => wrapper.description(),
            Self::Allocation(_)
            | Self::File(QueryError::Allocation(_))
            | Self::Path(PathError::Allocation(_)) => {
                Description::owned_utf16("java.lang.OutOfMemoryError", None)
            }
            Self::Diagnostic(code) => Description::failed(*code),
            // These failures happen outside rewrite's try/catch on the selected path.
            _ => Description::failed(1),
        }
    }
    fn rethrow_as_io(self) -> Self {
        if self.is_io() {
            self
        } else {
            let description = self.description();
            if description.code() != 0 {
                return Self::Diagnostic(description.code());
            }
            // Original IOException(String,Throwable) captures after evaluating getMessage.
            // The actual API producer consumes the same original cause and owns all fields.
            let cause = self.into_local_cause();
            let wrapper = native_throwable_sdk::io_message_cause(description.message(), cause);
            Self::WrappedIo { wrapper: WrappedRoot(wrapper) }
        }
    }
}
impl<E> From<PathError> for Error<E> {
    fn from(e: PathError) -> Self {
        Self::Path(e)
    }
}
impl<E> From<QueryError> for Error<E> {
    fn from(e: QueryError) -> Self {
        Self::File(e)
    }
}
impl<E> From<OperationError> for Error<E> {
    fn from(e: OperationError) -> Self {
        match e {
            OperationError::Path(e) => Self::Path(e),
            OperationError::FileSystem(e) => Self::File(e),
        }
    }
}
impl<E> From<InputFailure> for Error<E> {
    fn from(e: InputFailure) -> Self {
        Self::Input(e)
    }
}
impl<E> From<OutputFailure> for Error<E> {
    fn from(e: OutputFailure) -> Self {
        Self::Output(e)
    }
}
impl<E> From<TryReserveError> for Error<E> {
    fn from(e: TryReserveError) -> Self {
        Self::Allocation(e)
    }
}
pub trait Reader<E: CallbackError> {
    fn read(&mut self, input: &Input) -> Result<(), Error<E>>;
}
/// Original independent Writer capability; no callback is retained beyond the call.
pub trait Writer<E: CallbackError> {
    fn write(&mut self, output: &Output) -> Result<(), Error<E>>;
}
pub trait Rewriter<E: CallbackError>: Reader<E> {
    fn reset(&mut self) -> Result<(), E>;
    fn should_write(&mut self) -> Result<bool, E>;
    fn write(&mut self, output: &Output) -> Result<(), Error<E>>;
}
impl<E: CallbackError, W: Rewriter<E>> Writer<E> for W {
    fn write(&mut self, output: &Output) -> Result<(), Error<E>> { Rewriter::write(self, output) }
}

const BACKUP: &[u16] = &[46, 98, 97, 99, 107, 117, 112];
const NO_BACKUP: &[u16] = &[46, 110, 111, 95, 98, 97, 99, 107, 117, 112];

struct FileInfo {
    start: i64,
    end: i64,
}
impl FileInfo {
    fn parse<E>(prefix: &[u16], name: &[u16]) -> Result<Option<Self>, Error<E>> {
        let dot = match name.iter().rposition(|&c| c == 46) {
            Some(i) => i,
            None => return Ok(None),
        };
        let dash = match name.iter().rposition(|&c| c == 45) {
            Some(i) => i,
            None => return Ok(None),
        };
        if &name[..dot] != prefix {
            return Ok(None);
        }
        if dot + 1 > dash {
            return Err(Error::NameBounds {
                begin: dot + 1,
                end: dash,
                length: name.len(),
            });
        }
        let start = match parse_decimal(&name[dot + 1..dash]) {
            Some(v) => v,
            None => return Ok(None),
        };
        let end = if name.len() - dash == 1 {
            i64::MAX
        } else {
            match parse_decimal(&name[dash + 1..]) {
                Some(v) => v,
                None => return Ok(None),
            }
        };
        Ok(Some(Self { start, end }))
    }
    fn name(&self, prefix: &[u16]) -> Result<Vec<u16>, TryReserveError> {
        let mut result = Vec::new();
        result.try_reserve_exact(prefix.len().checked_add(42).unwrap_or(usize::MAX))?;
        result.extend_from_slice(prefix);
        result.push(46);
        append_decimal(&mut result, self.start);
        result.push(45);
        if self.end != i64::MAX {
            append_decimal(&mut result, self.end);
        }
        Ok(result)
    }
}
fn suffixed(name: &[u16], suffix: &[u16]) -> Result<Vec<u16>, TryReserveError> {
    let mut output = Vec::new();
    output.try_reserve_exact(name.len().checked_add(suffix.len()).unwrap_or(usize::MAX))?;
    output.extend_from_slice(name);
    output.extend_from_slice(suffix);
    Ok(output)
}
/// Original non-thread-safe per-owner utility. Holding table:
/// - base / owned immutable File value / directory and original filesystem-policy calls / drop.
/// - prefix / owned UTF-16 value / original parser and recovery selection / drop.
/// Reader/Writer/Rewriter and output streams are synchronous borrows, never registered or stored.
/// Temporary streams close in the original finally; their handles retire at call return.
/// No locks, threads, authority, default locale/zone, or process state are introduced.
pub struct FileRotator {
    base: FilePath,
    prefix: Vec<u16>,
    rotate_age: i64,
    delete_age: i64,
}
impl FileRotator {
    pub fn new<E: CallbackError>(
        base: FilePath,
        prefix: Vec<u16>,
        rotate_age: i64,
        delete_age: i64,
    ) -> Result<Self, Error<E>> {
        let this = Self {
            base,
            prefix,
            rotate_age,
            delete_age,
        };
        let _ = this.base.mkdirs()?;
        let files = this.names()?;
        for index in 0..files.view().count {
            let name = files.name(index).expect("retained File.list count");
            if !name.starts_with(&this.prefix) {
                continue;
            }
            if name.ends_with(BACKUP) {
                let backup = this.base.child(Some(name))?;
                let file = this.base.child(Some(&name[..name.len() - BACKUP.len()]))?;
                let _ = backup.rename_to(&file)?;
            } else if name.ends_with(NO_BACKUP) {
                let marker = this.base.child(Some(name))?;
                let file = this
                    .base
                    .child(Some(&name[..name.len() - NO_BACKUP.len()]))?;
                let _ = marker.delete()?;
                let _ = file.delete()?;
            }
        }
        Ok(this)
    }
    /// Original ZIP dump, preserving one directory snapshot and its original order.
    /// Only the dump's actual deflated/unknown-size entries are adapted; compression
    /// remains the existing shared Core native Deflater peer and libz.
    pub fn dump_all<E: CallbackError, O: DumpOutput<E>>(&self, output: &mut O)
        -> Result<(), Error<E>> {
        let mut archive = zip::Archive::new(output)?;
        let result = (|| {
            let files = self.names()?;
            for i in 0..files.view().count {
                let name = files.name(i).expect("retained File.list count");
                if FileInfo::parse(&self.prefix, name)?.is_none() { continue; }
                archive.start(name)?;
                let file = streams::open_file(
                    &self.base.child(Some(name))?).map_err(|error| Error::Input(InputFailure::File(error)))?;
                let copied = archive.copy_from(&file);
                // IoUtils.closeQuietly suppresses only IOException.
                let close = streams::close_file(&file).map_err(|error| Error::Input(InputFailure::File(error)));
                if let Err(error) = close { if !error.is_io() { return Err(error); } }
                copied?;
                archive.close_entry()?;
            }
            Ok(())
        })();
        // Original finally closes the ZIP on successful and partial input alike.
        // IOException on close is ignored; a non-IO failure replaces the body failure.
        if let Err(error) = archive.close() { if !error.is_io() { return Err(error); } }
        result
    }

    /// Deprecated Reader + Writer overload, with reset ignored and shouldWrite=true.
    pub fn combine_active<E: CallbackError, R: Reader<E>, W: Writer<E>>(
        &self, reader: &mut R, writer: &mut W, now: i64) -> Result<(), Error<E>> {
        struct Combined<'a, R, W> { reader: &'a mut R, writer: &'a mut W }
        impl<E: CallbackError, R: Reader<E>, W: Writer<E>> Reader<E> for Combined<'_, R, W> {
            fn read(&mut self, input: &Input) -> Result<(), Error<E>> { self.reader.read(input) }
        }
        impl<E: CallbackError, R: Reader<E>, W: Writer<E>> Rewriter<E> for Combined<'_, R, W> {
            fn reset(&mut self) -> Result<(), E> { Ok(()) }
            fn should_write(&mut self) -> Result<bool, E> { Ok(true) }
            fn write(&mut self, output: &Output) -> Result<(), Error<E>> { self.writer.write(output) }
        }
        self.rewrite_active(&mut Combined { reader, writer }, now)
    }
    fn names<E>(&self) -> Result<Query, Error<E>> {
        self.base.list()?.ok_or(Error::DirectoryListNull)
    }
    /// Original deleteAll: list at call time, parse only this rotator's complete file names,
    /// and ignore each File.delete boolean without removing backup/no-backup markers.
    pub fn delete_all<E: CallbackError>(&self) -> Result<(), Error<E>> {
        let names = self.names()?;
        for index in 0..names.view().count {
            let name = names.name(index).expect("retained File.list count");
            if FileInfo::parse(&self.prefix, name)?.is_some() {
                let _ = self.base.child(Some(name))?.delete()?;
            }
        }
        Ok(())
    }
    fn active_name<E>(&self, now: i64) -> Result<Vec<u16>, Error<E>> {
        let names = self.names()?;
        let mut oldest: Option<&[u16]> = None;
        let mut oldest_start = i64::MAX;
        for i in 0..names.view().count {
            let name = names.name(i).expect("File.list count");
            if let Some(info) = FileInfo::parse(&self.prefix, name)? {
                if info.end == i64::MAX && info.start < now && info.start < oldest_start {
                    oldest = Some(name);
                    oldest_start = info.start;
                }
            }
        }
        match oldest {
            Some(name) => Ok(suffixed(name, &[])?),
            None => Ok(FileInfo {
                start: now,
                end: i64::MAX,
            }
            .name(&self.prefix)?),
        }
    }
    pub fn rewrite_active<E: CallbackError, W: Rewriter<E>>(
        &self,
        writer: &mut W,
        now: i64,
    ) -> Result<(), Error<E>> {
        let name = self.active_name(now)?;
        self.rewrite_named(writer, &name)
    }

    /// Original rewriteAll keeps one directory listing and rewrites matching names in its
    /// order. Earlier rewrites remain committed if a later file fails.
    pub fn rewrite_all<E: CallbackError, W: Rewriter<E>>(
        &self,
        writer: &mut W,
    ) -> Result<(), Error<E>> {
        let files = self.names()?;
        for i in 0..files.view().count {
            let name = files.name(i).expect("File.list count");
            if FileInfo::parse(&self.prefix, name)?.is_some() {
                self.rewrite_named(writer, name)?;
            }
        }
        Ok(())
    }

    /// Original timestamp-named rewriteSingle, including its existing-file merge and backup.
    pub fn rewrite_single<E: CallbackError, W: Rewriter<E>>(
        &self,
        writer: &mut W,
        start: i64,
        end: i64,
    ) -> Result<(), Error<E>> {
        let name = FileInfo { start, end }.name(&self.prefix)?;
        self.rewrite_named(writer, &name)
    }

    fn rewrite_named<E: CallbackError, W: Rewriter<E>>(
        &self,
        writer: &mut W,
        name: &[u16],
    ) -> Result<(), Error<E>> {
        let file = self.base.child(Some(name))?;
        writer.reset().map_err(Error::Callback)?;
        let existed = file.exists()?;
        let backup;
        if existed {
            Self::read_file(&file, writer)?;
            if !writer.should_write().map_err(Error::Callback)? {
                return Ok(());
            }
            backup = self.base.child(Some(&suffixed(name, BACKUP)?))?;
            let _ = file.rename_to(&backup)?;
        } else {
            backup = self.base.child(Some(&suffixed(name, NO_BACKUP)?))?;
            let _ = backup.create_new_file()?;
        }
        // The original try includes deleting the marker/backup after write success.
        let outcome = Self::write_file(&file, writer).and_then(|()| {
            backup.delete()?;
            Ok(())
        });
        match outcome {
            Ok(()) => Ok(()),
            Err(error) => {
                // Failures thrown during recovery REPLACE the original write failure.
                let _ = file.delete()?;
                if existed {
                    let _ = backup.rename_to(&file)?;
                } else {
                    let _ = backup.delete()?;
                }
                Err(error.rethrow_as_io())
            }
        }
    }
    pub fn read_matching<E: CallbackError, R: Reader<E>>(
        &self,
        reader: &mut R,
        start: i64,
        end: i64,
    ) -> Result<(), Error<E>> {
        let files = self.names()?;
        for i in 0..files.view().count {
            let name = files.name(i).expect("File.list count");
            if let Some(info) = FileInfo::parse(&self.prefix, name)? {
                if info.start <= end && start <= info.end {
                    Self::read_file(&self.base.child(Some(name))?, reader)?;
                }
            }
        }
        Ok(())
    }
    pub fn maybe_rotate<E: CallbackError>(&self, now: i64) -> Result<(), Error<E>> {
        let rotate_before = now.wrapping_sub(self.rotate_age);
        let delete_before = now.wrapping_sub(self.delete_age);
        let files = match self.base.list()? {
            Some(v) => v,
            None => return Ok(()),
        };
        for i in 0..files.view().count {
            let name = files.name(i).expect("File.list count");
            if let Some(mut info) = FileInfo::parse(&self.prefix, name)? {
                if info.end == i64::MAX {
                    if info.start <= rotate_before {
                        info.end = now;
                        let file = self.base.child(Some(name))?;
                        let target = self.base.child(Some(&info.name(&self.prefix)?))?;
                        let _ = file.rename_to(&target)?;
                    }
                } else if info.end <= delete_before {
                    let _ = self.base.child(Some(name))?.delete()?;
                }
            }
        }
        Ok(())
    }
    fn read_file<E: CallbackError, R: Reader<E>>(
        path: &FilePath,
        reader: &mut R,
    ) -> Result<(), Error<E>> {
        let input = Input::open(path)?;
        let result = reader.read(&input);
        input.close_quietly()?;
        result
    }
    fn write_file<E: CallbackError, W: Rewriter<E>>(
        path: &FilePath,
        writer: &mut W,
    ) -> Result<(), Error<E>> {
        let output = Output::open(path)?;
        let result = writer
            .write(&output)
            .and_then(|()| output.flush().map_err(Error::Output));
        // A non-IO finally failure overrides the earlier result; IO close failure is ignored.
        output.sync_and_close_quietly()?;
        result
    }
}
