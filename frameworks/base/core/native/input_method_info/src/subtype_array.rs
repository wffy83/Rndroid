// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InputMethodSubtypeArray: the original one array, lazy Parcel and GZIP caches.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{BorrowedParcel, Parcel};
use native_handler_runtime::CallbackFailure;
use crate::native_input_method_subtype::InputMethodSubtype;
use std::sync::{Arc, Mutex, MutexGuard};
fn compress(bytes: Arc<Vec<u8>>) -> Result<Vec<u8>, CallbackFailure> {
    let mut zipper = crate::native_gzip::GZIPOutputStream::new()?;
    let body = (|| {
        zipper.write(bytes)?;
        zipper.finish()?;
        zipper.to_byte_array()
    })();
    zipper.close_result(body)
}
fn decompress(bytes: Option<Arc<Vec<u8>>>, expected: i32)
    -> Result<Option<Vec<u8>>, CallbackFailure> {
    // Original ByteArrayInputStream null check precedes GZIP construction.
    let bytes = bytes.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
    let mut unzipper = crate::native_gzip::GZIPInputStream::new(bytes)?;
    let body = (|| {
        // The original GZIP constructor precedes new byte[expectedSize].
        if expected < 0 { return Err(native_throwable_sdk::negative_array_size_message(None)); }
        let mut output = Vec::new();
        output.try_reserve_exact(expected as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        output.resize(expected as usize, 0);
        let mut total = 0;
        while total < output.len() {
            let read = unzipper.read(&mut output[total..])?;
            if read < 0 { break; }
            total += read as usize;
        }
        Ok(if total == output.len() { Some(output) } else { None })
    })();
    unzipper.close_result(body)
}

type Instance = Arc<Vec<Option<Arc<InputMethodSubtype>>>>;
struct State { instance: Option<Instance>, compressed: Option<Arc<Vec<u8>>>, decompressed_size: i32 }
pub(super) struct SubtypeArray {
    count: i32,
    monitor: parking_lot::ReentrantMutex<()>,
    state: Mutex<State>,
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn parcel_failure(error: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(error)
}
fn report(level: i32, message: &str, failure: Option<&CallbackFailure>) -> Result<(), CallbackFailure> {
    let tag: Vec<_> = "InputMethodSubtypeArray".to_utf16_vec();
    let text: Vec<_> = message.to_utf16_vec();
    if let Some(failure) = failure {
        let readout = native_throwable_sdk::borrowed_readout(failure)
            .ok_or_else(|| super::boundary("SubtypeArray caught Throwable readout unavailable"))?;
        unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::SYSTEM,
            level, &tag, &text, readout) }
            .map_err(|error| crate::native_log_wtf::LogPrintFailure::from(error).into_callback_failure())?;
    } else { native_log_println::println_buffer(crate::native_log_output::SYSTEM, level, &tag, &text); }
    Ok(())
}
impl SubtypeArray {
    pub fn new(values: Vec<Option<Arc<InputMethodSubtype>>>) -> Self {
        Self { count: values.len() as i32, monitor: parking_lot::ReentrantMutex::new(()), state: Mutex::new(State {
            instance: Some(Arc::new(values)), compressed: None, decompressed_size: 0 }) }
    }
    pub fn count(&self) -> i32 { self.count }
    pub fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let count = native_binder_death::proxy::read_int(parcel);
        if count < 0 {
            return Err(native_binder_death::proxy::bad_parcelable_message(Some(
                &"mCount must be non-negative.".to_utf16_vec())));
        }
        let (decompressed_size, compressed) = if count > 0 {
            (native_binder_death::proxy::read_int(parcel),
                native_binder_death::proxy::create_byte_array(parcel)?)
        } else { (0, None) };
        Ok(Self { count, monitor: parking_lot::ReentrantMutex::new(()),
            state: Mutex::new(State { instance: None, compressed: compressed.map(Arc::new), decompressed_size }) })
    }
    pub fn get(&self, index: i32) -> Result<Option<Arc<InputMethodSubtype>>, CallbackFailure> {
        if index < 0 || index >= self.count {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(None));
        }
        let mut instance = lock(&self.state).instance.clone();
        if instance.is_none() {
            let _monitor = self.monitor.lock();
            instance = lock(&self.state).instance.clone();
            if instance.is_none() {
            let compressed = lock(&self.state).compressed.clone();
            let size = lock(&self.state).decompressed_size;
            let bytes = match decompress(compressed, size) {
                Ok(bytes) => bytes,
                Err(failure) => {
                    // decompress catches Exception, not Error. The actual allocation
                    // producer's OOME remains the same root and escapes before cache clear.
                    if !native_throwable_sdk::borrowed_readout(&failure)
                        .map_or(false, |readout| !readout.operations.java_error) {
                        return Err(failure);
                    }
                    report(6, "Failed to decompress the data.", Some(&failure))?;
                    None
                },
            };
            // Same original partial commit BEFORE unmarshalling, including its failure.
            let previous = lock(&self.state).compressed.take();
            drop(previous);
            lock(&self.state).decompressed_size = 0;
            instance = if let Some(bytes) = bytes {
                unmarshal(&bytes)?
            } else {
                report(6, "Failed to decompress data. Returns null as fallback.", None)?;
                let mut values = Vec::new();
                values.try_reserve_exact(self.count as usize)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                values.resize(self.count as usize, None);
                Some(Arc::new(values))
            };
            let previous = std::mem::replace(&mut lock(&self.state).instance, instance.clone());
            drop(previous);
            }
        }
        // createTypedArray may legally return null or a length different from mCount.
        let instance = instance.as_ref()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        instance.get(index as usize).cloned()
            .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))
    }
    pub fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        use native_binder_death::proxy::{write_int, write_byte_array};
        if self.count == 0 { return write_int(parcel, 0).map_err(parcel_failure); }
        // Original volatile reads occur before the monitor and are reread inside it.
        // Short Rust field guards never span Parcel, Throwable printing or reentrant callbacks.
        let mut compressed = lock(&self.state).compressed.clone();
        let mut size = lock(&self.state).decompressed_size;
        if compressed.is_none() && size == 0 {
            let _monitor = self.monitor.lock();
            compressed = lock(&self.state).compressed.clone();
            size = lock(&self.state).decompressed_size;
            if compressed.is_none() && size == 0 {
            let instance = lock(&self.state).instance.clone();
            let bytes = Arc::new(marshal(instance.as_deref())?);
            let encoded = match compress(Arc::clone(&bytes)) {
                Ok(bytes) => Some(Arc::new(bytes)),
                Err(failure) => {
                    if !native_throwable_sdk::borrowed_readout(&failure)
                        .map_or(false, |readout| !readout.operations.java_error) {
                        return Err(failure);
                    }
                    report(6, "Failed to compress the data.", Some(&failure))?;
                    None
                },
            };
            size = if encoded.is_some() { bytes.len() as i32 } else {
                report(4, "Failed to compress data.", None)?; -1
            };
            lock(&self.state).decompressed_size = size;
            let previous = std::mem::replace(&mut lock(&self.state).compressed, encoded.clone());
            drop(previous);
            compressed = encoded;
            }
        }
        if let Some(bytes) = compressed.as_deref().filter(|_| size > 0) {
            write_int(parcel, self.count).map_err(parcel_failure)?;
            write_int(parcel, size).map_err(parcel_failure)?;
            write_byte_array(parcel, Some(bytes)).map_err(parcel_failure)
        } else {
            report(4, "Unexpected state. Behaving as an empty array.", None)?;
            write_int(parcel, 0).map_err(parcel_failure)
        }
    }
}
fn marshal(instance: Option<&Vec<Option<Arc<InputMethodSubtype>>>>) -> Result<Vec<u8>, CallbackFailure> {
    let mut parcel = Parcel::new();
    let mut dest = parcel.borrowed();
    native_binder_death::proxy::write_int(&mut dest,
        instance.map_or(-1, |values| values.len() as i32)).map_err(parcel_failure)?;
    if let Some(values) = instance {
        for value in values {
            native_binder_death::proxy::write_int(&mut dest, i32::from(value.is_some()))
                .map_err(parcel_failure)?;
            if let Some(value) = value { value.write_to_parcel(&mut dest).map_err(parcel_failure)?; }
        }
    }
    parcel.marshal().map_err(|code| parcel_failure(code.into()))
}
fn unmarshal(bytes: &[u8]) -> Result<Option<Instance>, CallbackFailure> {
    let parcel = Parcel::unmarshal(bytes).map_err(|code| parcel_failure(code.into()))?;
    let source = parcel.borrowed_ref();
    let length = native_binder_death::proxy::read_int(source);
    if length < 0 { return Ok(None); }
    let mut values = Vec::new();
    values.try_reserve_exact(length as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..length {
        values.push(if native_binder_death::proxy::read_int(source) == 0 { None }
            else { Some(InputMethodSubtype::read_from_parcel(source)?) });
    }
    Ok(Some(Arc::new(values)))
}
