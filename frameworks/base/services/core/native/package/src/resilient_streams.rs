// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ResilientAtomicFile's actual Android File/FIS/FOS fields and selected stream
//! lifecycle. The existing path-only/host helper and old Settings receipt gate
//! are not changed into another Android owner or a second persistent store.
#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_file_output_stream as file_output;
#[cfg(not(native_services_image))]
use native_file_output_stream_client as file_output;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_file_path_client::{FilePath, OperationError, QueryError};
use file_stream::FileInputStream;
use file_output::FileOutputStream;
use native_handler_runtime::CallbackFailure;
use native_framework::{native_log_output as log, native_throwable_sdk as throwable};
use std::{path::Path};
type Result<T> = std::result::Result<T, CallbackFailure>;

/// Original FileNotFoundException catch fact from the actual FIS constructor,
/// transported before its error is erased into the general Throwable carrier.
pub struct ReadOpenError {
    /// Same original constructor failure, including its owned Throwable.
    pub cause: CallbackFailure,
    /// Original FileNotFoundException classification from that constructor.
    pub file_not_found: bool,
}
impl From<CallbackFailure> for ReadOpenError {
    fn from(cause: CallbackFailure) -> Self { Self { cause, file_not_found: false } }
}
fn read_input(cause: file_stream::Error) -> ReadOpenError {
    let file_not_found = cause.is_file_not_found();
    ReadOpenError { cause: input(cause), file_not_found }
}

/// Original ResilientAtomicFile fields, including the same live stream objects.
pub struct ResilientAtomicFile {
    file: FilePath, temporary: FilePath, reserve: FilePath,
    mode: i32, debug_name: String,
    main_out: Option<FileOutputStream>, main_in: Option<FileInputStream>,
    reserve_out: Option<FileOutputStream>, reserve_in: Option<FileInputStream>,
    current_file: Option<FilePath>, current_in: Option<FileInputStream>,
}
fn operation(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn query(error: QueryError) -> CallbackFailure { operation(error.into()) }
fn input(error: file_stream::Error) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn output(error: file_output::Error) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn io(cause: &CallbackFailure) -> bool {
    throwable::has_catch_membership(cause, throwable::CatchMembership::IOException)
}
fn quiet(result: Result<()>) -> Result<()> {
    match result {
        Err(cause) => {
            let runtime = throwable::borrowed_readout(&cause)
                .map_or(false, |readout| readout.operations.runtime_exception);
            if !runtime && throwable::is_exception(&cause) { Ok(()) } else { Err(cause) }
        },
        Ok(()) => Ok(()),
    }
}
/// Original try-with-resources suppression, retaining unavailable Native facts
/// rather than changing an opaque failure into a Throwable/catch category.
pub fn finish_resource<T>(primary: Result<T>, close: Result<()>) -> Result<T> {
    match (primary, close) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(cause), Ok(())) | (Ok(_), Err(cause)) => Err(cause),
        (Err(primary), Err(close)) => {
            if let (Some(readout), Some(cause)) = (throwable::borrowed_readout(&primary), throwable::retained_cause(&close)) {
                match unsafe { throwable::add_suppressed(readout, cause) } {
                    Ok(()) => Err(primary),
                    Err(cause) => Err(cause),
                }
            } else { Err(primary) }
        },
    }
}
fn log_text(priority: i32, message: &[u16]) -> Result<()> {
    let method = if priority == 4 { log::info_nullable } else { log::warning_nullable };
    method(log::SYSTEM, Some(&"ResilientAtomicFile".to_utf16_vec()), Some(message)).map(|_| ())
}
fn log_error(message: &[u16], cause: &CallbackFailure) -> Result<()> {
    let readout = throwable::borrowed_readout(cause).ok_or_else(|| cause.clone())?;
    unsafe { log::write_exception_utf16(log::SYSTEM, 6,
        &"ResilientAtomicFile".to_utf16_vec(), message, readout) }
        .map(|_| ()).map_err(log::LogPrintFailure::into_callback_failure)
}
fn path_message(prefix: &str, path: &FilePath) -> Vec<u16> {
    let mut message = prefix.to_utf16_vec();
    message.extend_from_slice(path.as_utf16()); message
}

impl ResilientAtomicFile {
    /// Same constructor paths from the original getUserFile/getBaseStateFile.
    /// Creation performs no exists/open/recovery operation or stream allocation.
    pub fn new(file: &Path, temporary: &Path, reserve: &Path, mode: i32, name: &str) -> Result<Self> {
        fn path(path: &Path) -> Result<FilePath> {
            let path = path.to_str().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput, "Native ResilientAtomicFile path is not Unicode")))?;
            FilePath::new(Some(&path.to_utf16_vec())).map_err(|cause| operation(cause.into()))
        }
        Ok(Self { file: path(file)?, temporary: path(temporary)?, reserve: path(reserve)?, mode,
            debug_name: name.into(), main_out: None, main_in: None, reserve_out: None,
            reserve_in: None, current_file: None, current_in: None })
    }
    /// Returns the same original base File, without another path lookup.
    pub fn base_file(&self) -> &FilePath { &self.file }
    /// Starts the original backup/main/reserve write lifetime.
    pub fn start_write(&mut self) -> Result<FileOutputStream> {
        if self.main_out.is_some() { return Err(throwable::illegal_state_message(Some(
            &"Duplicate startWrite call?".to_utf16_vec()))); }
        let parent = self.file.parent_file().map_err(|cause| operation(cause.into()))?
            .ok_or_else(throwable::null_pointer_failure)?;
        let _ = parent.mkdirs().map_err(operation)?;
        if self.file.exists().map_err(query)? {
            if !self.temporary.exists().map_err(query)? {
                if !self.file.rename_to(&self.temporary).map_err(query)? {
                    return Err(throwable::io_message(Some(&format!(
                        "Unable to backup {} file, current changes will be lost at reboot", self.debug_name)
                        .to_utf16_vec())));
                }
            } else {
                let _ = self.file.delete().map_err(query)?;
                log_text(5, &format!("Preserving older {} backup", self.debug_name).to_utf16_vec())?;
            }
        }
        let _ = self.reserve.delete().map_err(query)?;
        // Preserve partial field assignment when a later constructor throws.
        self.main_out = Some(FileOutputStream::open(self.file.as_utf16(), false).map_err(output)?);
        self.main_in = Some(FileInputStream::open(self.file.as_utf16()).map_err(input)?);
        self.reserve_out = Some(FileOutputStream::open(self.reserve.as_utf16(), false).map_err(output)?);
        self.reserve_in = Some(FileInputStream::open(self.reserve.as_utf16()).map_err(input)?);
        Ok(self.main_out.as_ref().expect("assigned main stream").clone())
    }
    fn check_stream(&self, stream: Option<&FileOutputStream>) -> Result<()> {
        if self.main_out.as_ref().map(FileOutputStream::as_raw) != stream.map(FileOutputStream::as_raw) {
            Err(throwable::illegal_state_message(Some(&"Invalid incoming stream.".to_utf16_vec())))
        } else { Ok(()) }
    }
    fn finalize_output(&self, stream: &mut FileOutputStream) -> Result<()> {
        // FileOutputStream inherits OutputStream's no-op flush. Still call its
        // actual implementation before sync, rather than flush a copied FD.
        std::io::Write::flush(stream).map_err(CallbackFailure::new)?;
        let _ = stream.sync(); // Original FileUtils.sync Boolean ignored.
        let _ = unsafe { native_framework::native_file_utils::set_permissions_descriptor(stream.file_descriptor(), self.mode) }?;
        Ok(())
    }
    /// Finishes the same write stream and the original reserve/verity tail.
    pub fn finish_write(&mut self, stream: Option<&FileOutputStream>) -> Result<()> {
        self.check_stream(stream)?;
        let mut main = self.main_out.take().ok_or_else(throwable::null_pointer_failure)?;
        let result = self.finalize_output(&mut main);
        finish_resource(result, main.close().map_err(output))?;
        let _ = self.temporary.delete().map_err(query)?;
        let main = self.main_in.take().ok_or_else(throwable::null_pointer_failure)?;
        let reserve_input = self.reserve_in.take().ok_or_else(throwable::null_pointer_failure)?;
        let result = (|| {
            let mut reserve = self.reserve_out.take().ok_or_else(throwable::null_pointer_failure)?;
            let result = (|| {
                unsafe { native_framework::native_file_utils::copy_descriptors(
                    main.borrowed_descriptor(), reserve.file_descriptor())?; }
                self.finalize_output(&mut reserve)
            })();
            finish_resource(result, reserve.close().map_err(output))?;
            let result = (|| {
                let main_pfd = unsafe { native_framework::native_parcel_file_descriptor::ParcelFileDescriptor::dup(main.borrowed_descriptor()) }?;
                let result = (|| {
                    let copy_pfd = unsafe { native_framework::native_parcel_file_descriptor::ParcelFileDescriptor::dup(reserve_input.borrowed_descriptor()) }?;
                    let result = (|| {
                        crate::native_file_integrity::set_up_fs_verity_descriptor(&main_pfd)?;
                        crate::native_file_integrity::set_up_fs_verity_descriptor(&copy_pfd)
                    })();
                    finish_resource(result, copy_pfd.close())
                })();
                finish_resource(result, main_pfd.close())
            })();
            match result {
                Err(cause) if io(&cause) => log_error(&format!("Failed to verity-protect {}", self.debug_name)
                    .to_utf16_vec(), &cause),
                result => result,
            }
        })();
        let result = finish_resource(result, reserve_input.close().map_err(input));
        let result = finish_resource(result, main.close().map_err(input));
        match result {
            Err(cause) if io(&cause) => log_error(&path_message(
                &format!("Failed to write reserve copy {}: ", self.debug_name), &self.reserve), &cause),
            result => result,
        }
    }
    /// Aborts the same write lifetime before removing its mangled main file.
    pub fn fail_write(&mut self, stream: Option<&FileOutputStream>) -> Result<()> {
        self.check_stream(stream)?;
        self.close()?;
        if self.file.exists().map_err(query)? && !self.file.delete().map_err(query)? {
            log_text(4, &path_message("Failed to clean up mangled file: ", &self.file))?;
        }
        Ok(())
    }
    /// The selected Shortcut caller has the original null ReadEventLogger.
    /// All file/stream reads still go through their shared Android owners.
    pub fn open_read(&mut self) -> std::result::Result<Option<FileInputStream>, ReadOpenError> {
        if self.temporary.exists().map_err(query)? {
            let result = (|| -> std::result::Result<(), ReadOpenError> {
                self.current_file = Some(self.temporary.clone());
                self.current_in = Some(FileInputStream::open(self.temporary.as_utf16()).map_err(read_input)?);
                if self.file.exists().map_err(query)? {
                    log_text(5, &path_message(&format!("Cleaning up {} file ", self.debug_name), &self.file))?;
                    let _ = self.file.delete().map_err(query)?;
                }
                let _ = self.reserve.delete().map_err(query)?;
                Ok(())
            })();
            match result { Err(cause) if cause.file_not_found || io(&cause.cause) => {}, result => result? }
        }
        if self.current_in.is_some() { return Ok(self.current_in.clone()); }
        let candidate = if self.file.exists().map_err(query)? { Some(self.file.clone()) }
            else if self.reserve.exists().map_err(query)? { Some(self.reserve.clone()) } else { None };
        if let Some(file) = candidate {
            self.current_file = Some(file.clone());
            self.current_in = Some(FileInputStream::open(file.as_utf16()).map_err(read_input)?);
        }
        Ok(self.current_in.clone())
    }
    /// Rejects the same failed input and removes its selected candidate.
    pub fn fail_read(&mut self, stream: Option<&FileInputStream>) -> Result<()> {
        if self.current_in.as_ref().map(FileInputStream::as_raw) != stream.map(FileInputStream::as_raw) {
            return Err(throwable::illegal_state_message(Some(&"Invalid incoming stream.".to_utf16_vec())));
        }
        self.current_in = None;
        if let Some(stream) = stream { quiet(stream.close().map_err(input))?; }
        let file = self.current_file.as_ref().ok_or_else(throwable::null_pointer_failure)?;
        if !file.delete().map_err(query)? {
            return Err(throwable::illegal_state_message(Some(&path_message("Failed to remove ", file))));
        }
        self.current_file = None;
        Ok(())
    }
    /// Quietly closes the original retained streams in their original order.
    pub fn close(&mut self) -> Result<()> {
        if let Some(stream) = &self.main_out { quiet(stream.close().map_err(output))?; }
        if let Some(stream) = &self.main_in { quiet(stream.close().map_err(input))?; }
        if let Some(stream) = &self.reserve_out { quiet(stream.close().map_err(output))?; }
        if let Some(stream) = &self.reserve_in { quiet(stream.close().map_err(input))?; }
        if let Some(stream) = &self.current_in { quiet(stream.close().map_err(input))?; }
        self.main_out = None; self.main_in = None; self.reserve_out = None; self.reserve_in = None;
        self.current_in = None; self.current_file = None;
        Ok(())
    }
}
