// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BiometricUserState: same per-user monitor, file, async write Runnable,
//! typed XML and AtomicFile rollback. It does not create an executor or state registry.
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
use native_framework::{native_atomic_file as atomic, native_async_task_executor as executor,
    native_context_impl::NativeApplicationContext, native_environment_root as environment,
    native_handler_runtime::CallbackFailure, native_log_output as log,
    native_throwable_sdk as throwable, native_xml as xml};
use native_framework::native_biometric_interfaces::fingerprint::Identifier;
use file_stream::FileInputStream;
use native_file_path_client::{FilePath, OperationError};
use native_throwable_print_abi::Cause;
use std::{io, sync::{Arc, Mutex}};
use std::sync::atomic::{AtomicBool, Ordering};

const TAG: &str = "UserState";
const INVALIDATION_TAG: &str = "authenticatorIdInvalidation_tag";
const INVALIDATION_ATTR: &str = "authenticatorIdInvalidation_attr";

/// Original abstract subclass methods, not another persistence owner/cache.
pub trait StateCodec<I: Identifier>: Send + Sync {
    /// Original getBiometricsTag.
    fn biometrics_tag(&self) -> &'static str;
    /// Original defensive getCopy; concrete identifiers keep their own class/fields.
    fn copied(&self, values: &[Arc<I>]) -> Vec<Arc<I>>;
    /// Original parseBiometricsLocked, with this same monitor and parser depth.
    fn parse(&self, reader: &mut xml::ResolvedReader, outer_depth: usize,
        values: &mut Vec<Arc<I>>) -> io::Result<()>;
    /// Original doWriteState, called after the invalidation element was serialized.
    fn write(&self, serializer: &mut xml::serializer::ResolvedSerializer<'_>,
        values: &[Arc<I>]) -> Result<(), CallbackFailure>;
}

/// One original user's file and biometric list. Outward executor work retains this
/// object; there is no reverse task reference or permanent process keeper.
pub struct BiometricUserState<I: Identifier + 'static> {
    context: Arc<NativeApplicationContext>,
    file: FilePath,
    values: Mutex<Vec<Arc<I>>>,
    invalidation: AtomicBool,
    codec: Arc<dyn StateCodec<I>>,
}
impl<I: Identifier + 'static> BiometricUserState<I> {
    /// Original file construction precedes Context assignment and synchronous read.
    /// A failed construction/read does not publish a partially initialized user cache.
    pub fn new(context: Arc<NativeApplicationContext>, user: i32, file_name: &[u16],
        codec: Arc<dyn StateCodec<I>>) -> Result<Arc<Self>, CallbackFailure> {
        let system = environment::data_system_directory().map_err(|error| match error {
            environment::DirectoryError::Path(error) => path_error(OperationError::from(error)),
            error => CallbackFailure::new(error),
        })?;
        let users = system.child(Some(&units("users"))).map_err(|e| path_error(e.into()))?;
        let user = users.child(Some(&units(&user.to_string()))).map_err(|e| path_error(e.into()))?;
        let file = user.child(Some(file_name)).map_err(|e| path_error(e.into()))?;
        let owner = Arc::new(Self { context, file, values: Mutex::new(Vec::new()),
            invalidation: AtomicBool::new(false), codec });
        owner.read_state_sync()?;
        Ok(owner)
    }
    /// Original same Context, not an alternate package/user context.
    pub fn context(&self) -> &Arc<NativeApplicationContext> { &self.context }
    /// Original File.toString UTF-16 value, without lossy platform encoding.
    pub fn file_units(&self) -> &[u16] { self.file.as_utf16() }
    /// Original synchronized defensive copy.
    pub fn biometrics(&self) -> Vec<Arc<I>> {
        let values = self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.codec.copied(&values)
    }
    /// Original synchronized invalidation query.
    pub fn invalidation_in_progress(&self) -> bool {
        let _monitor = self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.invalidation.load(Ordering::Relaxed)
    }
    /// Original flag commit before scheduling the same Runnable, even for the same value.
    pub fn set_invalidation(self: &Arc<Self>, value: bool) -> Result<(), CallbackFailure> {
        let _monitor = self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.invalidation.store(value, Ordering::Relaxed);
        self.schedule_write()
    }
    /// Original add retains this identifier and commits before executor admission.
    pub fn add(self: &Arc<Self>, identifier: Arc<I>) -> Result<(), CallbackFailure> {
        let mut values = self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        values.push(identifier);
        self.schedule_write()
    }
    /// Original first matching ID only; no match does not enqueue a write.
    pub fn remove(self: &Arc<Self>, id: i32) -> Result<(), CallbackFailure> {
        let mut values = self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(index) = values.iter().position(|value| value.biometric_id() == id) {
            let previous = values.remove(index);
            self.schedule_write()?;
            drop(previous);
        }
        Ok(())
    }
    /// Original first matching identifier's name field, with commit before admission.
    pub fn rename(self: &Arc<Self>, id: i32, name: Option<Arc<[u16]>>)
        -> Result<(), CallbackFailure> {
        let values = self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(value) = values.iter().find(|value| value.biometric_id() == id) {
            value.set_name(name);
            self.schedule_write()?;
        }
        Ok(())
    }
    fn schedule_write(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let owner = Arc::clone(self);
        executor::AsyncTaskExecutor::process_shared().execute_fallible(move || {
            match owner.write_state() {
                Ok(()) => executor::BackgroundException::success(),
                Err(error) => error.into_future_completion().clone_failure(),
            }
        }).map_err(|error| executor::ExecutorError::from(error).into_callback_failure())
    }
    fn read_state_sync(&self) -> Result<(), CallbackFailure> {
        let mut values = self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !self.file.exists().map_err(|e| path_error(e.into()))? { return Ok(()); }
        let input = match FileInputStream::open(self.file.as_utf16()) {
            Ok(input) => input,
            Err(error) if error.is_file_not_found() => {
                log::info_nullable(log::SYSTEM, Some(&units(TAG)),
                    Some(&units("No fingerprint state")))?;
                return Ok(());
            }
            Err(error) => return Err(stream_input_error(error)),
        };
        let result = (|| {
            let mut reader = xml::ResolvedReader::resolve_pull_parser(&input)?.with_utf16_attributes();
            loop {
                match reader.next_event()? {
                    xml::Event::EndDocument | xml::Event::End { depth: 0, .. } => break,
                    xml::Event::Start(element) if element.name == self.codec.biometrics_tag() =>
                        self.codec.parse(&mut reader, element.depth, &mut values)?,
                    xml::Event::Start(element) if element.name == INVALIDATION_TAG =>
                        self.invalidation.store(element.strict_boolean_exception(INVALIDATION_ATTR)?,
                            Ordering::Relaxed),
                    _ => {},
                }
            }
            Ok::<_, io::Error>(())
        })();
        let result = match result {
            Ok(()) => Ok(()),
            Err(error) => {
                let caught = xml::file_exception(&error).is_some();
                let failure = xml_failure(error);
                if caught { Err(self.wrapped("Failed parsing settings file: ", failure)) }
                else { Err(failure) }
            }
        };
        // IoUtils.closeQuietly catches only IOException. A different close failure
        // supersedes the pending original parse exception; neither path leaks the stream.
        quiet_input(&input)?;
        result
    }
    fn write_state(&self) -> Result<(), CallbackFailure> {
        let mut destination = atomic::AtomicFile::with_logger(self.file.clone(), None)
            .map_err(atomic_failure)?;
        let mut output: Option<std::mem::ManuallyDrop<atomic::ScopedOutput>> = None;
        let result = (|| {
            output = Some(std::mem::ManuallyDrop::new(destination.start_write(0).map_err(atomic_failure)?));
            let mut serializer = xml::serializer::ResolvedSerializer::new(output.as_deref_mut().unwrap())
                .map_err(serializer_failure)?;
            serializer.start_document().map_err(serializer_failure)?;
            serializer.start_tag(INVALIDATION_TAG).map_err(serializer_failure)?;
            // Original unsynchronized primitive field read, not one snapshot with the list.
            serializer.attribute_boolean(INVALIDATION_ATTR, self.invalidation.load(Ordering::Relaxed))
                .map_err(serializer_failure)?;
            serializer.end_tag(INVALIDATION_TAG).map_err(serializer_failure)?;
            let values = self.biometrics();
            self.codec.write(&mut serializer, &values)?;
            serializer.end_document().map_err(serializer_failure)?;
            drop(serializer);
            destination.finish_write(output.as_deref()).map_err(atomic_failure)
        })();
        let result = match result {
            Ok(()) => Ok(()),
            Err(failure) => (|| {
                // Log and IllegalStateException each acquire their own lease to the
                // SAME cause. Formatter/report or failWrite failure supersedes it.
                let cause = retained_error_cause(&failure);
                unsafe { native_framework::native_log_wtf::wtf_exception(log::SYSTEM, TAG,
                    "Failed to write settings, restoring backup", cause) }
                    .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
                destination.fail_write(output.as_deref()).map_err(atomic_failure)?;
                Err(self.wrapped("Failed to write to file: ", failure))
            })(),
        };
        let close = output.as_deref().map_or(Ok(()), quiet_output);
        if let Some(output) = output {
            // finally already performed its one closeQuietly attempt, including a
            // thrown close. Retire only the FOS reference; do not run a second close.
            drop(unsafe { std::ptr::read(&output.0) });
        }
        close?;
        result
    }
    fn wrapped(&self, prefix: &str, failure: CallbackFailure) -> CallbackFailure {
        let Some(cause) = original_cause(&failure) else { return failure; };
        let mut message = units(prefix);
        message.extend_from_slice(self.file.as_utf16());
        throwable::illegal_state_message_cause(Some(&message), cause)
    }
}

/// Same original failure ownership, without another error capsule or class inference.
fn original_cause(failure: &CallbackFailure) -> Option<Cause> {
    let original = failure.uncaught()?;
    Some(Cause { context: original.error.payload, release: original.error.destroy,
        describe: original.error.describe, print_stack: original.print_stack, readout: original.readout })
}
// Even an unprojected Native failure retains its actual Runtime-owned payload
// through Slog.wtf and rollback. Its unavailable Android readout does not become
// a guessed Throwable, and wrapped() still leaves that boundary unchanged.
fn retained_error_cause(failure: &CallbackFailure) -> Cause {
    if let Some(cause) = original_cause(failure) { return cause; }
    let original = failure.clone().into_future_completion().clone_failure();
    Cause { context: original.error.payload, release: original.error.destroy,
        describe: original.error.describe, print_stack: original.print_stack,
        readout: original.readout }
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn path_error(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn stream_input_error(error: file_stream::Error) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn stream_output_error(error: file_output::Error) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn atomic_failure(error: io::Error) -> CallbackFailure {
    match atomic::into_uncaught(error) {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn xml_failure(error: io::Error) -> CallbackFailure {
    match xml::into_uncaught(error) {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
/// Converts only the serializer's actual owned result, with no String/type guessing.
pub fn serializer_failure(error: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    match xml::serializer::original_failure(error) {
        xml::serializer::OriginalFailure::Io(error) => atomic_failure(error),
        xml::serializer::OriginalFailure::Throwable { failure, .. } => failure,
        xml::serializer::OriginalFailure::Native(error) => CallbackFailure::from_boxed(error),
    }
}
fn quiet_input(input: &FileInputStream) -> Result<(), CallbackFailure> {
    match input.close() {
        Ok(()) => Ok(()), Err(error) if error.is_io() => Ok(()),
        Err(error) => Err(stream_input_error(error)),
    }
}
fn quiet_output(output: &atomic::ScopedOutput) -> Result<(), CallbackFailure> {
    match output.close() {
        Ok(()) => Ok(()), Err(error) if error.is_io() => Ok(()),
        Err(error) => Err(stream_output_error(error)),
    }
}
