// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/KernelCpuProcStringReader.java
//   Copyright (C) 2018 The Android Open Source Project

//! KernelCpuProcStringReader.java, including its same-buffer line views and parser.
use super::gate::{Gate, Read};
use native_handler_runtime::CallbackFailure;
use crate::native_strictmode_runtime::NativeStrictMode;
use std::sync::{Arc, Mutex, OnceLock, atomic::{AtomicUsize, Ordering}};
const MAX_BUFFER_SIZE: usize = 1024 * 1024;
type Buffer = Arc<Mutex<Box<[u16]>>>;
type Clock = Arc<dyn Fn() -> Result<i64, CallbackFailure> + Send + Sync>;
struct Data { buffer: Option<Buffer>, size: usize, last_read: i64 }
/// file / member / original normalized UnixPath spelling / reader end.
/// clock / member / elapsedRealtime callable, no Clock class or VM state / reader end.
/// data.buffer / member and external loan / same mutable char[] / last view/reader holder.
/// gate / member / original read/write domain / reader end; data mutex is only a short borrow.
/// Local lifetime rule: the iterator borrows this owner and holds its read lease until close.
/// Omitted Java close could deadlock forever; Native Drop releases that same lease on its
/// original thread. All current CPU consumers close by scope. Escaped lines retain only their
/// actual buffer, including later overwrites; growth replaces the reader's buffer as Java did.
pub struct KernelCpuProcStringReader {
    file: Vec<u16>, clock: Clock, data: Mutex<Data>, gate: Gate, errors: AtomicUsize,
}
impl KernelCpuProcStringReader {
    /// Construct the reader with the actual shared elapsedRealtime clock.
    pub fn new(file: &str) -> Result<Self, CallbackFailure> { Self::with_clock(file, Arc::new(||
        Ok(native_handler_runtime::elapsed_realtime_millis() as i64))) }
    /// Original constructor clock injection, expressed as a native callable.
    pub fn with_clock(file: &str, clock: Clock) -> Result<Self, CallbackFailure> {
        let file = crate::native_nio_file_owner::normalized_path(&file.encode_utf16().collect::<Vec<_>>())?;
        Ok(Self { file, clock, data: Mutex::new(Data { buffer: None, size: 0, last_read: 0 }),
            gate: Gate::default(), errors: AtomicUsize::new(0) })
    }
    fn valid(&self) -> Result<bool, CallbackFailure> {
        if self.data.lock().unwrap_or_else(|e| e.into_inner()).size == 0 { return Ok(false); }
        let now = (self.clock)()?;
        // Original elapsedRealtime() is evaluated before the live mLastReadTime read.
        let time = self.data.lock().unwrap_or_else(|e| e.into_inner()).last_read;
        Ok(now.wrapping_sub(time) < 500)
    }
    fn iterator<'a>(&'a self, lease: Read<'a>, size: Option<usize>) -> ProcFileIterator<'a> {
        let data = self.data.lock().unwrap_or_else(|e| e.into_inner());
        ProcFileIterator { lease, buffer: data.buffer.clone(), size: size.unwrap_or(data.size), position: 0 }
    }
    /// Open a same-buffer iterator, refreshing only when required or explicitly forced.
    pub fn open(&self, ignore_cache: bool) -> Result<Option<ProcFileIterator<'_>>, CallbackFailure> {
        if self.errors.load(Ordering::Relaxed) >= 5 { return Ok(None); }
        if !ignore_cache {
            let read = self.gate.read();
            if self.valid()? { return Ok(Some(self.iterator(read, None))); }
            drop(read);
        }
        let write = self.gate.write();
        if !ignore_cache && self.valid()? { return Ok(Some(self.iterator(write.downgrade(), None))); }
        self.data.lock().unwrap_or_else(|e| e.into_inner()).size = 0;
        let policy = NativeStrictMode::allow_thread_disk_reads_mask();
        let mut total = 0;
        let mut too_large = false;
        let result = crate::native_nio_file_owner::with_utf8_reads(&self.file, &mut |read| {
            { let mut data = self.data.lock().unwrap_or_else(|e| e.into_inner());
                if data.buffer.is_none() { data.buffer = Some(zero_buffer(1024)?); } }
            loop {
                let buffer = self.data.lock().unwrap_or_else(|e| e.into_inner())
                    .buffer.as_ref().expect("buffer allocated above").clone();
                let mut units = buffer.lock().unwrap_or_else(|e| e.into_inner());
                // This is the real caller array. The Core owner either fills its private
                // 8192-char buffer atomically or performs the original direct read into it.
                // No reader state borrow spans IO; same-array alias access is serialized.
                let count = read(&mut units[total..])?;
                if count < 0 { break; }
                total += count as usize;
                if total == units.len() {
                    if units.len() == MAX_BUFFER_SIZE {
                        too_large = true; drop(units);
                        self.errors.fetch_add(1, Ordering::Relaxed);
                        super::record("KernelCpuProcStringReader", false,
                            &format!("Proc file too large: {}", String::from_utf16_lossy(&self.file)))?;
                        return Ok(());
                    }
                    let next = zero_buffer((units.len() * 2).min(MAX_BUFFER_SIZE))?;
                    next.lock().unwrap_or_else(|e| e.into_inner())[..total].copy_from_slice(&units[..total]);
                    drop(units);
                    self.data.lock().unwrap_or_else(|e| e.into_inner()).buffer = Some(next);
                }
            }
            self.data.lock().unwrap_or_else(|e| e.into_inner()).size = total;
            let time = (self.clock)()?;
            self.data.lock().unwrap_or_else(|e| e.into_inner()).last_read = time;
            Ok(())
        });
        let result = (|| {
            match result {
                Ok(()) if too_large => Ok(false),
                Ok(()) => {
                    Ok(true)
                }
                Err(error) if native_throwable_sdk::has_catch_membership(&error,
                    native_throwable_sdk::CatchMembership::IOException) => {
                    self.errors.fetch_add(1, Ordering::Relaxed);
                    let missing = class_is(&error, "java.nio.file.NoSuchFileException")
                        || class_is(&error, "java.io.FileNotFoundException");
                    if missing { super::record("KernelCpuProcStringReader", true,
                        &format!("File not found. It's normal if not implemented: {}", String::from_utf16_lossy(&self.file)))?; }
                    else {
                        let text: Vec<u16> = format!("Error reading {}", String::from_utf16_lossy(&self.file)).encode_utf16().collect();
                        let tag: Vec<u16> = "KernelCpuProcStringReader".encode_utf16().collect();
                        let view = native_throwable_sdk::borrowed_readout(&error).ok_or_else(|| error.clone())?;
                        unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::SYSTEM, 6, &tag, &text, view) }
                            .map_err(native_throwable_sdk::callback_failure_from_print_completion)?;
                    }
                    Ok(false)
                }
                Err(error) => Err(error),
            }
        })();
        policy.finish().map_err(|e| e.into_callback_failure())?;
        if result? { Ok(Some(self.iterator(write.downgrade(), Some(total)))) } else { Ok(None) }
    }
}
fn zero_buffer(size: usize) -> Result<Buffer, CallbackFailure> {
    let mut data = Vec::new(); data.try_reserve_exact(size).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    data.resize(size, 0); Ok(Arc::new(Mutex::new(data.into_boxed_slice())))
}
/// lease / external loan / original reader read lock / close or same-thread scope exit.
/// buffer / external loan / actual char[] at open / final line/iterator holder.
pub struct ProcFileIterator<'a> { lease: Read<'a>, buffer: Option<Buffer>, size: usize, position: usize }
impl ProcFileIterator<'_> {
    /// Whether a line remains in this iterator's original size boundary.
    pub fn has_next_line(&self) -> bool { self.position < self.size }
    /// Total UTF-16 size captured for this iterator.
    pub fn size(&self) -> usize { self.size }
    /// Return the next LF-delimited view of the original shared backing array.
    pub fn next_line(&mut self) -> Option<Line> {
        if !self.has_next_line() { return None; }
        let buffer = self.buffer.as_ref()?.clone();
        let chars = buffer.lock().unwrap_or_else(|e| e.into_inner());
        let start = self.position;
        let end = (start..self.size).find(|i| chars[*i] == 10).unwrap_or(self.size);
        self.position = end + 1; drop(chars);
        Some(Line { buffer, position: start, limit: end })
    }
    /// Release this iterator's read lease on the opening thread.
    pub fn close(self) { drop(self.lease); }
}
/// buffer / external loan / shared original char[] / last line holder.
/// Position/limit are native slice indices; parser leaves both unchanged, like CharBuffer.
#[derive(Clone)]
pub struct Line { buffer: Buffer, position: usize, limit: usize }
impl Line {
    /// Read the view's current characters, including writes through existing aliases.
    pub fn units(&self) -> Vec<u16> {
        self.buffer.lock().unwrap_or_else(|e| e.into_inner())[self.position..self.limit].to_vec()
    }
    /// Native character-view fixture with the original position and limit.
    pub fn from_units(units: &[u16], position: usize, limit: usize) -> Self {
        Self { buffer: Arc::new(Mutex::new(units.to_vec().into_boxed_slice())), position, limit }
    }
    /// Original nonnegative parser, prefix writes, signed overflow check and unchanged position.
    pub fn as_longs(line: Option<&Self>, array: &mut [i64]) -> i32 {
        let Some(line) = line else { return -1; };
        let units = line.buffer.lock().unwrap_or_else(|e| e.into_inner());
        let mut count = 0; let mut number = -1i64;
        for &unit in &units[line.position..line.limit] {
            if count >= array.len() { break; }
            let digit = (48..=57).contains(&unit);
            if !(digit || unit == 32 || unit == 58) { return -2; }
            if number < 0 { if digit { number = i64::from(unit - 48); } }
            else if digit {
                number = number.wrapping_mul(10).wrapping_add(i64::from(unit - 48));
                if number < 0 { return -3; }
            } else { array[count] = number; count += 1; number = -1; }
        }
        if number >= 0 { array[count] = number; count += 1; }
        count as i32
    }
}
macro_rules! singleton {
    ($name:ident, $path:literal) => {
        /// The original process-shared singleton, owned only by Framework.
        pub fn $name() -> &'static KernelCpuProcStringReader {
        static READER: OnceLock<KernelCpuProcStringReader> = OnceLock::new();
        READER.get_or_init(|| KernelCpuProcStringReader::new($path).expect("constant valid proc path"))
    } };
}
singleton!(freq_time_reader, "/proc/uid_time_in_state");
singleton!(active_time_reader, "/proc/uid_concurrent_active_time");
singleton!(cluster_time_reader, "/proc/uid_concurrent_policy_time");
singleton!(user_sys_time_reader, "/proc/uid_cputime/show_uid_stat");

fn class_is(error: &CallbackFailure, class: &str) -> bool {
    let Some(view) = native_throwable_sdk::borrowed_readout(error) else { return false; };
    let Some(root) = (unsafe { view.root() }) else { return false; };
    unsafe { (&*root.description).class_name() == Some(class) }
}
