// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! PowerStatsLogger constructor, Handler sampling and incident-report paths. This object alone
//! is not PowerStatsService boot completion/publication.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::power_stats_service::{proto, storage::{DataStorage, StorageError}, Result};
use native_framework::native_atomic_file::{finish_atomic_write, is_io_error, start_atomic_write};
use file_stream::{FileInputStream, ScopedInput};
use native_file_path_client::FilePath;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use crate::native_power_stats_hal::PowerStatsHal;
use std::convert::Infallible;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use native_framework::native_file_rotator::CallbackError;

const TAG: &str = "PowerStatsLogger";
pub const BATTERY_DROP: i32 = 0;
pub const LOW_FREQUENCY: i32 = 1;
pub const HIGH_FREQUENCY: i32 = 2;

/// One Logger, with the original independent Handler and three separately locked stores.
pub struct PowerStatsLogger {
    state: Arc<LoggerState>,
    events: TypedHandler<i32>,
}
struct LoggerState {
    start_wall_time: i64,
    hal: Arc<PowerStatsHal>,
    meter: DataStorage,
    model: DataStorage,
    residency: DataStorage,
    delete_meter_on_boot: bool,
    delete_model_on_boot: bool,
    delete_residency_on_boot: bool,
}
impl PowerStatsLogger {
    pub(in crate::power_stats_service) fn new(handler: Handler, directory: &Path, meter_names: (&str, &str),
        model_names: (&str, &str), residency_names: (&str, &str), hal: Arc<PowerStatsHal>)
        -> Result<Self> {
        // Java long subtraction wraps. This baseline does not track later wall-clock changes.
        let start_wall_time = native_system_time::current_time_millis()
            .wrapping_sub(native_framework::native_system_clock_client::elapsed_realtime());
        let directory_string = directory.to_str().ok_or_else(|| io::Error::new(
            io::ErrorKind::InvalidInput, "PowerStats directory is not a Unicode pathname"))?;
        // Filenames remain Service/Injector inputs. All stores precede metadata queries.
        let meter = DataStorage::new(directory_string, meter_names.0)
            .map_err(StorageFailure::boxed)?;
        let model = DataStorage::new(directory_string, model_names.0)
            .map_err(StorageFailure::boxed)?;
        let residency = DataStorage::new(directory_string, residency_names.0)
            .map_err(StorageFailure::boxed)?;

        let delete_meter_on_boot = {
            let channels = hal.get_energy_meter_info()?;
            let bytes = proto::channels(channels.as_deref())?;
            let changed = data_changed(directory, meter_names.1, &bytes)?;
            if changed {
                meter.delete_logs().map_err(StorageFailure::boxed)?;
                update_cache(directory, meter_names.1, &bytes)?;
            }
            changed
        };
        let delete_model_on_boot = {
            let consumers = hal.get_energy_consumer_info()?;
            let bytes = proto::energy_consumers(consumers.as_deref())?;
            let changed = data_changed(directory, model_names.1, &bytes)?;
            if changed {
                model.delete_logs().map_err(StorageFailure::boxed)?;
                update_cache(directory, model_names.1, &bytes)?;
            }
            changed
        };
        let delete_residency_on_boot = {
            let entities = hal.get_power_entity_info()?;
            let bytes = proto::power_entities(entities.as_deref())?;
            let changed = data_changed(directory, residency_names.1, &bytes)?;
            if changed {
                residency.delete_logs().map_err(StorageFailure::boxed)?;
                update_cache(directory, residency_names.1, &bytes)?;
            }
            changed
        };
        let state = Arc::new(LoggerState { start_wall_time, hal, meter, model, residency,
            delete_meter_on_boot, delete_model_on_boot, delete_residency_on_boot });
        let events = handler.typed(Arc::new(Dispatcher(state.clone())));
        Ok(Self { state, events })
    }
    pub fn start_wall_time(&self) -> i64 { self.state.start_wall_time }
    pub fn delete_meter_data_on_boot(&self) -> bool { self.state.delete_meter_on_boot }
    pub fn delete_model_data_on_boot(&self) -> bool { self.state.delete_model_on_boot }
    pub fn delete_residency_data_on_boot(&self) -> bool { self.state.delete_residency_on_boot }

    /// PowerStatsLogTrigger's Message.obtain(logger, what).sendToTarget(), not inline sampling.
    pub fn log_power_stats_data(&self, what: i32) -> Result<()> {
        match self.events.send(what, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
    /// # Safety
    /// The descriptor is a live shared FileDescriptor borrowed during this call (not a raw fd).
    pub unsafe fn write_meter_data_to_file(&self, descriptor: *const std::ffi::c_void) -> Result<()> {
        self.write_data_to_file(descriptor, DumpKind::Meter)
    }
    /// # Safety
    /// Same borrowed shared FileDescriptor contract as write_meter_data_to_file.
    pub unsafe fn write_model_data_to_file(&self, descriptor: *const std::ffi::c_void) -> Result<()> {
        self.write_data_to_file(descriptor, DumpKind::Model)
    }
    /// # Safety
    /// Same borrowed shared FileDescriptor contract as write_meter_data_to_file.
    pub unsafe fn write_residency_data_to_file(&self, descriptor: *const std::ffi::c_void) -> Result<()> {
        self.write_data_to_file(descriptor, DumpKind::Residency)
    }

    /// Native Binder's dump callback owns a Unix file descriptor rather than a Java
    /// `FileDescriptor`.  Keep the same ProtoStream/DataStorage path and only adapt the final
    /// byte write at that boundary.
    pub(in crate::power_stats_service) fn write_meter_data_to_writer(&self, output: &mut dyn Write) -> Result<()> {
        self.write_data_to_writer(output, DumpKind::Meter)
    }

    /// See write_meter_data_to_writer.
    pub(in crate::power_stats_service) fn write_model_data_to_writer(&self, output: &mut dyn Write) -> Result<()> {
        self.write_data_to_writer(output, DumpKind::Model)
    }

    /// See write_meter_data_to_writer.
    pub(in crate::power_stats_service) fn write_residency_data_to_writer(&self, output: &mut dyn Write) -> Result<()> {
        self.write_data_to_writer(output, DumpKind::Residency)
    }

    unsafe fn write_data_to_file(&self, descriptor: *const std::ffi::c_void, kind: DumpKind) -> Result<()> {
        let mut output = native_framework::native_proto_output::FileOutput::new(descriptor)?;
        self.pack_data_into(output.output(), kind)?;
        // Original pos.flush is outside the IOException catch and preserves its runtime cause.
        output.flush()
    }

    fn write_data_to_writer(&self, writer: &mut dyn Write, kind: DumpKind) -> Result<()> {
        let mut output = native_framework::native_proto_output::Output::new()?;
        self.pack_data_into(&mut output, kind)?;
        writer.write_all(&output.bytes()?)?;
        writer.flush()?;
        Ok(())
    }

    fn pack_data_into(&self, output: &mut native_framework::native_proto_output::Output, kind: DumpKind) -> Result<()> {
        let (storage, failure_message) = match kind {
            DumpKind::Meter => {
                let values = self.state.hal.get_energy_meter_info()?;
                proto::pack_channels(values.as_deref(), output)?;
                (&self.state.meter, "Failed to write energy meter info to incident report.")
            }
            DumpKind::Model => {
                let values = self.state.hal.get_energy_consumer_info()?;
                proto::pack_energy_consumers(values.as_deref(), output)?;
                (&self.state.model, "Failed to write energy model info to incident report.")
            }
            DumpKind::Residency => {
                let values = self.state.hal.get_power_entity_info()?;
                proto::pack_power_entities(values.as_deref(), output)?;
                (&self.state.residency, "Failed to write residency data to incident report.")
            }
        };
        let result = storage.read(&mut |data| -> std::result::Result<(), DumpError> {
            // ByteArrayInputStream never produces IOException. Parser/runtime and encoder
            // failures escape; only WireTypeMismatch is caught inside ProtoStreamUtils.
            match kind {
                DumpKind::Meter => {
                    let values = proto::unpack_energy_measurements(&data).map_err(DumpError::Input)?;
                    proto::pack_energy_measurements(Some(&values), output).map_err(DumpError::Output)
                }
                DumpKind::Model => {
                    let values = proto::unpack_energy_results(&data).map_err(DumpError::Input)?;
                    proto::pack_energy_results(Some(&values), output, true).map_err(DumpError::Output)
                }
                DumpKind::Residency => {
                    let values = proto::unpack_state_residency(&data).map_err(DumpError::Input)?;
                    proto::pack_state_residency(Some(&values), output).map_err(DumpError::Output)
                }
            }
        });
        if let Err(error) = result {
            if !error.is_io() { return Err(StorageFailure::boxed(error)); }
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                &format!("{failure_message}\n{}", StorageFailure(error)));
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
enum DumpKind { Meter, Model, Residency }
#[derive(Debug)]
enum DumpError { Input(native_framework::native_proto_input::Error), Output(native_framework::native_proto_output::Error) }
impl std::fmt::Display for DumpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Input(e) => e.fmt(f), Self::Output(e) => e.fmt(f) }
    }
}
impl std::error::Error for DumpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(match self { Self::Input(e) => e, Self::Output(e) => e })
    }
}
impl CallbackError for DumpError {
    fn is_io(&self) -> bool { false }
    fn description(&self) -> native_throwable_text_abi::Description {
        // readMatching does not wrap the unchecked callback in IOException.
        native_throwable_text_abi::Description::failed(1)
    }
}
struct Dispatcher(Arc<LoggerState>);
impl TypedEventDispatcher<i32> for Dispatcher {
    fn dispatch(&self, _: i32) { unreachable!("PowerStats uses fallible Handler dispatch") }
    fn try_dispatch(&self, what: i32) -> std::result::Result<(), CallbackFailure> {
        self.0.handle_message(what).map_err(CallbackFailure::from_boxed)
    }
}
impl LoggerState {
    fn handle_message(&self, what: i32) -> Result<()> {
        match what {
            HIGH_FREQUENCY => {
                let mut values = self.hal.read_energy_meter(&[])?;
                proto::adjust_measurement_time(values.as_deref_mut(), self.start_wall_time);
                self.meter.write(Some(&proto::energy_measurements(values.as_deref())?))
                    .map_err(StorageFailure::boxed)?;
                // Original order: meter is written before requesting model data.
                let mut values = self.hal.get_energy_consumed(&[])?;
                proto::adjust_energy_time(values.as_deref_mut(), self.start_wall_time);
                self.model.write(Some(&proto::energy_results(values.as_deref(), false)?))
                    .map_err(StorageFailure::boxed)?;
            }
            LOW_FREQUENCY => {
                let mut values = self.hal.get_energy_consumed(&[])?;
                proto::adjust_energy_time(values.as_deref_mut(), self.start_wall_time);
                self.model.write(Some(&proto::energy_results(values.as_deref(), true)?))
                    .map_err(StorageFailure::boxed)?;
            }
            BATTERY_DROP => {
                let mut values = self.hal.get_state_residency(&[])?;
                proto::adjust_residency_time(values.as_deref_mut(), self.start_wall_time);
                self.residency.write(Some(&proto::state_residency(values.as_deref())?))
                    .map_err(StorageFailure::boxed)?;
            }
            _ => {} // The original switch has no default action.
        }
        Ok(())
    }
}

fn data_changed(directory: &Path, name: &str, current: &[u8]) -> Result<bool> {
    let parent = FilePath::from_native_path(directory)?;
    if !parent.exists().map_err(io::Error::from)? && !parent.mkdirs().map_err(|e| e.into_io())? {
        return Ok(false);
    }
    let cached_file = parent.child(Some(&name.to_utf16_vec()))
        .map_err(io::Error::from)?;
    if !cached_file.exists().map_err(io::Error::from)? { return Ok(true); }
    // Preserve the original narrowing cast, negative-array failure and zero-filled unread tail.
    let length = cached_file.length().map_err(io::Error::from)? as i32;
    if length < 0 { return Err(Box::new(NegativeArraySize(length))); }
    let mut cached = Vec::new();
    cached.try_reserve_exact(length as usize)?;
    cached.resize(length as usize, 0);
    let result = (|| -> io::Result<()> {
        let input = ScopedInput(FileInputStream::open(cached_file.as_utf16()).map_err(|e| e.into_io())?);
        let _ = input.0.read(&mut cached).map_err(|e| e.into_io())?;
        // Native owns release formerly supplied by FIS finalization; no retained fd/cache.
        Ok(())
    })();
    if let Err(error) = result {
        if !is_io_error(&error) { return Err(error.into()); }
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
            &format!("Failed to read cached data from file\n{error}"));
    }
    Ok(cached != current)
}

fn update_cache(directory: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let path = directory.join(name);
    let result = (|| -> io::Result<()> {
        let (mut output, _) = start_atomic_write(&path)?;
        output.write_all(bytes)?;
        finish_atomic_write(&path, &output)
    })();
    if let Err(error) = result {
        if !is_io_error(&error) { return Err(error.into()); }
        // PowerStatsLogger.updateCacheFile has no failWrite call. Do not delete the new file.
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
            &format!("Failed to write current data to cached file\n{error}"));
    }
    Ok(())
}

#[derive(Debug)]
struct NegativeArraySize(i32);
impl std::fmt::Display for NegativeArraySize {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "java.lang.NegativeArraySizeException: {}", self.0)
    }
}
impl std::error::Error for NegativeArraySize {}

/// Retains the storage owner's entire original failure across the shared Handler C ABI.
/// No stateful error registry or conversion into Binder/IOException is introduced.
pub struct StorageFailure<E = Infallible>(pub StorageError<E>);
// This concrete error contains only completed immutable filesystem/stream results, owned
// Throwable text, allocation errors, integer state and owned Send/Sync callback errors. Query
// policy payloads permit concurrent readout/final-holder destruction (as in OperationError).
// It never contains a stream, live lock guard, mutable callback or thread-affine producer.
unsafe impl<E: Send> Send for StorageFailure<E> {}
unsafe impl<E: Sync> Sync for StorageFailure<E> {}
impl<E: CallbackError + std::error::Error + Send + Sync + 'static> StorageFailure<E> {
    fn boxed(error: StorageError<E>) -> Box<dyn std::error::Error + Send + Sync> {
        Box::new(Self(error))
    }
}
impl<E: CallbackError + std::error::Error> std::fmt::Display for StorageFailure<E> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let native_framework::native_file_rotator::Error::Callback(crate::power_stats_service::storage::RecordError::Callback(error)) = &self.0 {
            return std::fmt::Display::fmt(error, out);
        }
        let text = self.0.description().text();
        if text.code != 0 {
            return write!(out, "PowerStatsDataStorage failure (diagnostic {})", text.code);
        }
        let result = out.write_str(&String::from_utf16_lossy(unsafe {
            std::slice::from_raw_parts(text.units, text.length)
        }));
        unsafe { native_throwable_text_abi::native_throwable_text_release(text); }
        result
    }
}
impl<E: CallbackError + std::error::Error> std::fmt::Debug for StorageFailure<E> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, out)
    }
}
impl<E: CallbackError + std::error::Error + 'static> std::error::Error for StorageFailure<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.0 {
            native_framework::native_file_rotator::Error::Callback(crate::power_stats_service::storage::RecordError::Callback(e)) => Some(e),
            _ => None,
        }
    }
}
