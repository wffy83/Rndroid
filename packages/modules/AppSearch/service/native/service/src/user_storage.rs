// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UserStorageInfo file/cache and InputStream/OutputStream TWR path.
//! File, streams, read/write lock and Throwable suppression retain their
//! original shared owners; no private filesystem or storage snapshot engine.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_appsearch_localstorage::AppSearchImpl;
use native_core_oj::native_file_path_client::{FilePath, OperationError};
use native_core_oj::native_file_input_stream::{self as input_stream, FileInputStream};
use native_core_oj::native_file_output_stream::{self as output_stream, FileOutputStream};
use native_file_path_client::Failure as StreamError;
use native_framework::{native_array_map::ArrayMap, ReentrantReadWriteLock};
use native_handler_runtime::CallbackFailure;
use native_icing_proto::storage::StorageInfoProto;
use protobuf::{Message, ProtobufError};
use std::sync::{Arc, Mutex, MutexGuard};

type Result<T> = std::result::Result<T, CallbackFailure>;
struct Cache {
    package_sizes: ArrayMap<String, i64>,
    total: i64,
}
/// Original UserStorageInfo owner/value for the selected AppSearch path.
pub struct UserStorageInfo {
    read_write_lock: ReentrantReadWriteLock,
    file: FilePath,
    cache: Mutex<Cache>,
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn path_error(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn stream_error(error: StreamError) -> CallbackFailure {
    match error.into_policy_uncaught() {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
struct Input(FileInputStream);
impl std::io::Read for Input {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        FileInputStream::read(&self.0, bytes)
            .map(|count| if count < 0 { 0 } else { count as usize })
            .map_err(|error| input_stream::file_failure(error).into_io())
    }
}
struct Output(FileOutputStream);
impl std::io::Write for Output {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .write(bytes)
            .map(|()| bytes.len())
            .map_err(|error| output_stream::api_failure(error).into_io())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn parser_error(error: ProtobufError, reading: bool) -> CallbackFailure {
    // GeneratedMessageLite.parsePartialFrom catches the actual IOException
    // and constructs InvalidProtocolBufferException(e), not e itself.
    match error {
        ProtobufError::IoError(error)
            if error
                .get_ref()
                .map_or(false, |source| source.is::<StreamError>()) =>
        {
            let source = error.into_inner().expect("known original FIS error");
            let error = *source
                .downcast::<StreamError>()
                .expect("same original stream error");
            let io = error.is_io();
            let error = stream_error(error);
            // Actual non-IOException (policy/Runtime/OOME) never enters the
            // Java parsePartialFrom IOException catch just because Rust Read
            // transported it through std::io::Error.
            if !reading || !io {
                return error;
            }
            match native_protobuf_lite_error::from_input_io(&error) {
                Ok(error) => original_parse_error(error),
                Err(error) => error,
            }
        }
        error if !reading => CallbackFailure::new(error),
        error => match native_protobuf_lite_error::invalid_protocol_buffer(&error) {
            Ok(error) => original_parse_error(error),
            Err(error) => error,
        },
    }
}
fn original_parse_error(error: native_throwable_reference_sdk::Throwable) -> CallbackFailure {
    let readout = error.readout();
    let cause = error.into_cause();
    unsafe {
        CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload: cause.context,
                destroy: cause.release,
                describe: cause.describe,
            },
            thread_death: readout.operations.thread_death,
            print_stack: None,
            readout,
        })
    }
}
fn try_with_close<T>(body: Result<T>, closed: Result<()>) -> Result<T> {
    match (body, closed) {
        (Ok(value), Ok(())) => Ok(value),
        (Ok(_), Err(error)) => Err(error),
        (Err(error), Ok(())) => Err(error),
        (Err(primary), Err(secondary)) => {
            let readout =
                native_throwable_sdk::borrowed_readout(&primary).ok_or_else(|| primary.clone())?;
            let cause = native_throwable_sdk::retained_cause(&secondary)
                .ok_or_else(|| secondary.clone())?;
            unsafe {
                native_throwable_sdk::add_suppressed(readout, cause)?;
            }
            Err(primary)
        }
    }
}
fn warn(message: &str, error: &CallbackFailure) -> Result<()> {
    let readout = native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
    unsafe {
        native_log_output::write_exception_utf16(
            0,
            5,
            &"AppSearchUserStorage".to_utf16_vec(),
            &message.to_utf16_vec(),
            readout,
        )
        .map(|_| ())
    }
}
impl UserStorageInfo {
    /// Original new operation on this owner's actual fields/objects.
    pub fn new(parent: &FilePath) -> Result<Arc<Self>> {
        let file = parent
            .child(Some(
                &"appsearch_storage".to_utf16_vec(),
            ))
            .map_err(|error| path_error(error.into()))?;
        let value = Arc::new(Self {
            read_write_lock: ReentrantReadWriteLock::new(),
            file,
            cache: Mutex::new(Cache {
                total: 0,
                package_sizes: ArrayMap::new(),
            }),
        });
        value.read_storage_info()?;
        Ok(value)
    }
    fn read_storage_info(&self) -> Result<()> {
        if self
            .file
            .exists()
            .map_err(|error| path_error(error.into()))?
        {
            let _read = self.read_write_lock.read()?;
            let read = (|| {
                let mut stream = Input(FileInputStream::open_file(&self.file).map_err(stream_error)?);
                let body = StorageInfoProto::parse_from_reader(&mut stream)
                    .map_err(|error| parser_error(error, true))
                    .map(|storage| {
                        // Original fields commit inside the TWR body, before
                        // close; a close failure later takes catch/default.
                        lock(&self.cache).total = storage.get_total_storage_size();
                        let package_sizes = package_sizes(&storage);
                        lock(&self.cache).package_sizes = package_sizes;
                    });
                try_with_close(body, stream.0.close().map_err(input_stream::file_failure).map_err(stream_error))
            })();
            match read {
                Ok(()) => return Ok(()),
                Err(error) => warn("Failed to read storage info from file", &error)?,
            }
            // Original finally unlocks before the zero/default assignments.
            drop(_read);
        }
        let mut cache = lock(&self.cache);
        cache.total = 0;
        cache.package_sizes.clear();
        Ok(())
    }
    /// Original update file operation on this owner's actual fields/objects.
    pub fn update_file(&self, backend: &AppSearchImpl) -> Result<()> {
        let _write = self.read_write_lock.write()?;
        let write = (|| {
            // Original open/truncation precedes backend storage-info lookup.
            let mut stream = Output(FileOutputStream::open_file(&self.file).map_err(stream_error)?);
            let body = backend
                .get_raw_storage_info()
                .map_err(|error| error.failure())
                .and_then(|storage| {
                    storage
                        .write_to_writer(&mut stream)
                        .map_err(|error| parser_error(error, false))
                });
            try_with_close(body, stream.0.close().map_err(output_stream::api_failure).map_err(stream_error))
        })();
        if let Err(error) = write {
            warn("Failed to dump storage info into file", &error)?;
        }
        // No cache refresh or fsync: the original snapshot remains stale.
        Ok(())
    }
    /// Original size for package operation on this owner's actual fields/objects.
    pub fn size_for_package(&self, package: &str) -> i64 {
        lock(&self.cache)
            .package_sizes
            .get(package)
            .copied()
            .unwrap_or(0)
    }
    /// Original total size operation on this owner's actual fields/objects.
    pub fn total_size(&self) -> i64 {
        lock(&self.cache).total
    }
}
fn package_sizes(storage: &StorageInfoProto) -> ArrayMap<String, i64> {
    let mut sizes = ArrayMap::new();
    if storage.has_document_storage_info() {
        let mut counts: ArrayMap<String, i32> = ArrayMap::new();
        let mut total_documents = 0i64;
        for namespace in storage
            .get_document_storage_info()
            .get_namespace_storage_info()
        {
            let package = native_appsearch_localstorage::prefix::package(namespace.get_namespace());
            let count = namespace
                .get_num_alive_documents()
                .wrapping_add(namespace.get_num_expired_documents());
            total_documents = total_documents.wrapping_add(i64::from(count));
            let sum = counts
                .get(package)
                .copied()
                .unwrap_or(0)
                .wrapping_add(count);
            counts.insert(package.to_owned(), sum);
        }
        for (package, count) in counts.iter() {
            // Java double division and narrowing conversion, including zero/
            // NaN/infinity and signed int count overflow, not integer division.
            let bytes = (f64::from(*count) / total_documents as f64
                * storage.get_total_storage_size() as f64) as i64;
            sizes.insert(package.clone(), bytes);
        }
    }
    sizes
}
