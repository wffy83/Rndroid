/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1996, 2013, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */
//! ZipFileInputStream and ZipFileInflaterInputStream, with InflaterInputStream's original
//! read/close control flow. No local decompressor; zsRef remains in the shared Inflater owner.
use super::{ZipFile, coder};
use crate::native_inflater_abi as inf;
use native_monitor_client::Monitor;
use crate::native_zip_file_abi::StreamResult as R;
use std::{cell::{Cell, RefCell, UnsafeCell}, collections::VecDeque, ffi::{c_char,c_void}, ptr,
    sync::{Arc, Weak, atomic::{AtomicBool, AtomicI64, Ordering}}};
#[repr(C)]
pub(super) struct Entry {
    pub entry: *mut c_void, pub size: i64, pub compressed_size: i64,
    pub method: i32, pub flags: i32,
}
#[repr(C)]
struct Read { code: i32, count: i32, error_number: i32, message: *const c_char }
extern "C" {
    fn native_zip_file_entry(file: *mut c_void, name: *mut c_char, length: i32, slash: u8) -> Entry;
    pub(super) fn native_zip_file_entry_free(file: *mut c_void, entry: *mut c_void);
    fn native_zip_file_read(file: *mut c_void, entry: *mut c_void, position: i64,
        bytes: *mut u8, capacity: i32, offset: i32, count: i32) -> Read;
}
fn error(code: i32, message: &'static [u8]) -> R { R::error(code, message.as_ptr().cast()) }
fn allocation() -> R { R::error(5, ptr::null()) }
fn inflater(result: inf::Result) -> R {
    if result.code == 0 { return R::value(result.value); }
    R { code: 12, inflater: result, ..R::value(0) }
}
struct Inflater(*mut c_void);
unsafe impl Send for Inflater {}
unsafe impl Sync for Inflater {}
impl Drop for Inflater {
    fn drop(&mut self) { unsafe { inf::native_inflater_destroy(self.0); } }
}
struct Row { identity: *const c_void, stream: Weak<Stream>, inflater: Option<Arc<Inflater>> }
pub(super) struct Streams {
    monitor: Monitor, entries: RefCell<Vec<Row>>,
    cache_monitor: Monitor, cache: RefCell<VecDeque<Arc<Inflater>>>,
}
impl Streams {
    pub(super) fn new() -> Self { Self { monitor: Monitor::new(), entries: RefCell::new(Vec::new()),
        cache_monitor: Monitor::new(), cache: RefCell::new(VecDeque::new()) } }
    fn insert(&self, stream: &Arc<Stream>) -> Result<(), ()> {
        let _lock = self.monitor.enter();
        let mut entries = self.entries.borrow_mut();
        // WeakHashMap expunges cleared keys while accessing its table. No strong key cycle.
        entries.retain(|row| row.stream.strong_count() != 0);
        entries.try_reserve(1).map_err(|_| ())?;
        entries.push(Row { identity: stream.identity(), stream: Arc::downgrade(stream),
            inflater: stream.compressed.as_ref().map(|c| c.inflater.clone()) });
        Ok(())
    }
    fn remove(&self, identity: *const c_void) -> Option<Arc<Inflater>> {
        let _lock = self.monitor.enter();
        let mut entries = self.entries.borrow_mut();
        entries.retain(|row| row.stream.strong_count() != 0);
        let index = entries.iter().position(|row| row.identity == identity)?;
        entries.remove(index).inflater
    }
    unsafe fn get_inflater(&self) -> Result<Arc<Inflater>, (Arc<Inflater>, inf::Result)> {
        {
            let _lock = self.cache_monitor.enter();
            loop {
                let item = self.cache.borrow_mut().pop_front();
                match item {
                    None => break,
                    Some(item) if inf::native_inflater_query(item.0, inf::Query::Ended).value == 0 => return Ok(item),
                    Some(_) => (),
                }
            }
        }
        let created = inf::native_inflater_create(true);
        let item = Arc::new(Inflater(created.owner));
        if created.result.code != 0 { Err((item, created.result)) } else { Ok(item) }
    }
    unsafe fn release_inflater(&self, item: Arc<Inflater>) -> R {
        if inf::native_inflater_query(item.0, inf::Query::Ended).value == 0 {
            let reset = inflater(inf::native_inflater_owner_reset(item.0));
            if reset.code != 0 { return reset; }
            let _lock = self.cache_monitor.enter();
            let mut cache = self.cache.borrow_mut();
            if cache.try_reserve(1).is_err() { return allocation(); }
            cache.push_back(item);
        }
        R::value(0)
    }
    pub(super) unsafe fn close(&self) -> R {
        {
            let _lock = self.monitor.enter();
            let mut copy = Vec::new();
            {
                let mut entries = self.entries.borrow_mut();
                entries.retain(|row| row.stream.strong_count() != 0);
                if copy.try_reserve_exact(entries.len()).is_err() { return allocation(); }
                for row in entries.iter() {
                    if let Some(stream) = row.stream.upgrade() { copy.push((stream, row.inflater.clone())); }
                }
                entries.clear();
            }
            // Original streams monitor remains held across close; no RefCell borrow does.
            for (stream, item) in copy {
                let closed = stream.close();
                if closed.code != 0 { return closed; }
                if let Some(item) = item {
                    let ended = inflater(inf::native_inflater_owner_end(item.0));
                    if ended.code != 0 { return ended; }
                }
            }
        }
        let _lock = self.cache_monitor.enter();
        loop {
            let item = self.cache.borrow_mut().pop_front();
            let item = match item { Some(item) => item, None => break };
            let ended = inflater(inf::native_inflater_owner_end(item.0));
            if ended.code != 0 { return ended; }
        }
        R::value(0)
    }
}
struct RawInput {
    zip: Arc<ZipFile>, entry: Cell<*mut c_void>, size: i64,
    // Relaxed atomics preserve safe field access across original unsynchronized close/available.
    position: AtomicI64, remaining: AtomicI64, close_requested: AtomicBool,
}
impl RawInput {
    unsafe fn read(&self, bytes: *mut u8, capacity: i32, offset: i32, mut count: i32) -> R {
        // Android gate precedes this monitor, remaining==0 and all native argument checks.
        if self.zip.close_requested.load(Ordering::SeqCst) { return error(7, b"ZipFile closed\0"); }
        {
            let _lock = self.zip.monitor.enter();
            let remaining = self.remaining.load(Ordering::Relaxed);
            let position = self.position.load(Ordering::Relaxed);
            if remaining == 0 { return R::value(-1); }
            if count <= 0 { return R::value(0); }
            if i64::from(count) > remaining { count = remaining as i32; }
            let read = native_zip_file_read(self.zip.jzfile.get(), self.entry.get(), position,
                bytes, capacity, offset, count);
            if read.code != 0 {
                return R { code: match read.code { 1 => 8, 2 => 9, 3 => 10, _ => 11 },
                    error_number: read.error_number, message: read.message, ..R::value(0) };
            }
            count = read.count;
            if count > 0 {
                self.position.store(position.wrapping_add(i64::from(count)), Ordering::Relaxed);
                self.remaining.store(remaining.wrapping_sub(i64::from(count)), Ordering::Relaxed);
            }
        }
        if self.remaining.load(Ordering::Relaxed) == 0 { self.close(); }
        R::value(i64::from(count))
    }
    unsafe fn close(&self) {
        if self.close_requested.load(Ordering::SeqCst) { return; }
        self.close_requested.store(true, Ordering::SeqCst);
        self.remaining.store(0, Ordering::Relaxed);
        {
            let _lock = self.zip.monitor.enter();
            let file = self.zip.jzfile.get();
            if !self.entry.get().is_null() && !file.is_null() {
                native_zip_file_entry_free(file, self.entry.get());
                self.entry.set(ptr::null_mut());
            }
        }
        self.zip.streams.remove((self as *const Self).cast());
    }
}
// Raw entry mutations remain under ZipFile.this; non-monitored fields are atomic.
unsafe impl Send for RawInput {}
unsafe impl Sync for RawInput {}
struct Buffer(UnsafeCell<Vec<u8>>);
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}
impl Buffer {
    fn new(size: usize) -> Result<Arc<Self>, ()> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).map_err(|_| ())?;
        bytes.resize(size, 0);
        Ok(Arc::new(Self(UnsafeCell::new(bytes))))
    }
    unsafe fn input(self: &Arc<Self>) -> inf::Input {
        inf::Input { context: Arc::as_ptr(self).cast(), bytes: (*self.0.get()).as_ptr(),
            length: (*self.0.get()).len() as i32, retain: retain_buffer, release: release_buffer }
    }
}
unsafe extern "C" fn retain_buffer(buffer: *const c_void) { Arc::increment_strong_count(buffer.cast::<Buffer>()); }
unsafe extern "C" fn release_buffer(buffer: *const c_void) { Arc::decrement_strong_count(buffer.cast::<Buffer>()); }
struct Compressed {
    inflater: Arc<Inflater>, buffer: Option<Arc<Buffer>>,
    close_requested: AtomicBool, closed: AtomicBool,
    eof: AtomicBool, reach_eof: AtomicBool,
}
struct Stream { raw: Arc<RawInput>, compressed: Option<Compressed> }
unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}
impl Stream {
    fn identity(&self) -> *const c_void {
        if self.compressed.is_some() { (self as *const Self).cast() } else { Arc::as_ptr(&self.raw).cast() }
    }
    unsafe fn read(&self, bytes: *mut u8, capacity: i32, offset: i32, count: i32) -> R {
        let c = match &self.compressed { Some(c) => c, None => return self.raw.read(bytes, capacity, offset, count) };
        if c.closed.load(Ordering::Relaxed) { return error(15, b"Stream closed\0"); }
        if bytes.is_null() { return R::error(8, ptr::null()); }
        if offset < 0 || count < 0 || count > capacity - offset { return R::error(9, ptr::null()); }
        if count == 0 { return R::value(0); }
        loop {
            let step = inf::native_inflater_inflate(c.inflater.0, bytes, capacity, offset, count);
            if step.code == 4 {
                // Original catch belongs to InflaterInputStream, not Inflater.c.
                let message = if step.message.is_null() { b"Invalid ZLIB data format\0".as_ptr().cast() } else { step.message };
                return R { code: 13, message, inflater: step, ..R::value(0) };
            }
            if step.code != 0 { return inflater(step); }
            if step.value != 0 { return R::value(step.value); }
            if inf::native_inflater_query(c.inflater.0, inf::Query::Finished).value != 0 ||
                inf::native_inflater_query(c.inflater.0, inf::Query::NeedsDictionary).value != 0 {
                c.reach_eof.store(true, Ordering::Relaxed);
                return R::value(-1);
            }
            if inf::native_inflater_query(c.inflater.0, inf::Query::NeedsInput).value != 0 {
                if c.eof.load(Ordering::Relaxed) { return error(14, b"Unexpected end of ZLIB input stream\0"); }
                let buffer = c.buffer.as_ref().expect("constructed InflaterInputStream buffer").input();
                let read = self.raw.read(buffer.bytes.cast_mut(), buffer.length, 0, buffer.length);
                if read.code != 0 { return read; }
                let mut length = read.value as i32;
                if length == -1 {
                    *buffer.bytes.cast_mut() = 0;
                    length = 1;
                    c.eof.store(true, Ordering::Relaxed);
                }
                let set = inflater(inf::native_inflater_set_input(c.inflater.0, &buffer, 0, length));
                if set.code != 0 { return set; }
            }
        }
    }
    unsafe fn close(&self) -> R {
        let c = match &self.compressed { Some(c) => c, None => { self.raw.close(); return R::value(0); } };
        if c.close_requested.load(Ordering::SeqCst) { return R::value(0); }
        c.close_requested.store(true, Ordering::SeqCst);
        if !c.closed.load(Ordering::Relaxed) {
            // Android unconditionally ends even externally supplied Inflaters.
            let ended = inflater(inf::native_inflater_owner_end(c.inflater.0));
            if ended.code != 0 { return ended; }
            self.raw.close();
            c.closed.store(true, Ordering::Relaxed);
        }
        if let Some(item) = self.raw.zip.streams.remove(self.identity()) {
            return self.raw.zip.streams.release_inflater(item);
        }
        R::value(0)
    }
    unsafe fn available(&self) -> R {
        match &self.compressed {
            None => R::value(self.raw.remaining.load(Ordering::Relaxed).min(i64::from(i32::MAX)) as i32 as i64),
            Some(c) => {
                if c.close_requested.load(Ordering::SeqCst) { return R::value(0); }
                let written = inf::native_inflater_query(c.inflater.0, inf::Query::BytesWritten);
                if written.code != 0 { return inflater(written); }
                let available = self.raw.size.wrapping_sub(written.value);
                R::value(available.min(i64::from(i32::MAX)) as i32 as i64)
            },
        }
    }
}
struct Pending { raw: Arc<RawInput>, inflater: Option<Arc<Inflater>> }
fn pending(mut error: R, raw: Arc<RawInput>, inflater: Option<Arc<Inflater>>) -> R {
    error.pending = Box::into_raw(Box::new(Pending { raw, inflater })).cast(); error
}
// Both getEntry and getInputStream call the same original native name lookup under this.
pub(super) unsafe fn lookup(zip: &ZipFile, name: *const u16, length: usize) -> Result<Entry, R> {
    if zip.close_requested.load(Ordering::SeqCst) { return Err(error(2, b"zip file closed\0")); }
    if zip.jzfile.get().is_null() { return Err(error(3, b"The object is not initialized.\0")); }
    let encoded = coder::native_zip_coder_get_bytes(zip.coder, name, length);
    let mut view = std::mem::MaybeUninit::uninit();
    coder::native_zip_coder_result_view(encoded, view.as_mut_ptr());
    let view = view.assume_init();
    if view.code != 0 { return Err(R { code: 4, coder: encoded, ..R::value(0) }); }
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(view.length + 2).is_err() {
        coder::native_zip_coder_result_destroy(encoded); return Err(allocation());
    }
    bytes.extend_from_slice(std::slice::from_raw_parts(view.bytes, view.length));
    bytes.extend_from_slice(&[0, 0]);
    coder::native_zip_coder_result_destroy(encoded);
    Ok(native_zip_file_entry(zip.jzfile.get(), bytes.as_mut_ptr().cast(), view.length as i32, 1))
}
// Called only with a live detached ZipEntry or null by entry.rs; the original entry.name is
// read before entering this monitor. No second metadata construction or getEntry call here.
pub(super) unsafe fn get_input_stream(owner: *const c_void,
    name: *const u16, length: usize, output: *mut *const c_void) -> R {
    *output = ptr::null();
    if name.is_null() { return error(1, b"entry\0"); }
    Arc::increment_strong_count(owner.cast::<ZipFile>());
    let zip = Arc::from_raw(owner.cast::<ZipFile>());
    let _lock = zip.monitor.enter();
    let entry = match lookup(&zip, name, length) { Ok(entry) => entry, Err(error) => return error };
    if entry.entry.is_null() { return R::value(0); }
    let raw = Arc::new(RawInput { zip: zip.clone(), entry: Cell::new(entry.entry), size: entry.size,
        position: AtomicI64::new(0), remaining: AtomicI64::new(entry.compressed_size), close_requested: AtomicBool::new(false) });
    let compressed = match entry.method {
        0 => None,
        8 => {
            let mut size = entry.size.wrapping_add(2);
            if size > 65536 { size = 65536; }
            if size <= 0 { size = 4096; }
            let item = match zip.streams.get_inflater() {
                Ok(item) => item,
                Err((item, failure)) => return pending(inflater(failure), raw, Some(item)),
            };
            let buffer = Buffer::new(size as usize).ok();
            let failed = buffer.is_none();
            let compressed = Compressed { inflater: item, buffer, close_requested: AtomicBool::new(false),
                closed: AtomicBool::new(false), eof: AtomicBool::new(false), reach_eof: AtomicBool::new(false) };
            if failed {
                // super(in, inf, size) assigned in/inf before allocating buf. The partially
                // constructed subclass's finalize calls close (end, then raw close), not warn.
                *output = Arc::into_raw(Arc::new(Stream { raw, compressed: Some(compressed) })).cast();
                return allocation();
            }
            Some(compressed)
        },
        _ => return pending(error(6, b"invalid compression method\0"), raw, None),
    };
    let stream = Arc::new(Stream { raw, compressed });
    if zip.streams.insert(&stream).is_err() {
        // The fully constructed stream can run its actual close/finalize even if map put fails.
        *output = Arc::into_raw(stream).cast(); return allocation();
    }
    *output = Arc::into_raw(stream).cast();
    R::value(0)
}
/// # Safety
/// stream is live for this retain.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_stream_retain(stream: *const c_void) { Arc::increment_strong_count(stream.cast::<Stream>()); }
/// # Safety
/// Consumes a retained reference after close/finalization. No operation may use a dead handle.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_stream_release(stream: *const c_void) { Arc::decrement_strong_count(stream.cast::<Stream>()); }
/// # Safety
/// Live stream, capacity >= 0, bytes nullable or writable for capacity. Only one read at a time
/// on the original unsynchronized compressed input; close/available may run concurrently.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_stream_read(stream: *const c_void, bytes: *mut u8,
    capacity: i32, offset: i32, count: i32) -> R { (*stream.cast::<Stream>()).read(bytes, capacity, offset, count) }
/// # Safety
/// stream remains live through this call.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_stream_available(stream: *const c_void) -> R { (*stream.cast::<Stream>()).available() }
/// # Safety
/// stream remains live through close, which is also its original finalization callback.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_stream_close(stream: *const c_void) -> R { (*stream.cast::<Stream>()).close() }
/// # Safety
/// result uniquely owns pending allocations; caller handles the separate finalizer error.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_open_error_finalize(result: *mut R) -> R {
    let pending = std::mem::replace(&mut (*result).pending, ptr::null_mut());
    if pending.is_null() { return R::value(0); }
    let pending = Box::from_raw(pending.cast::<Pending>());
    // These are separate original allocations, not a partially usable stream. Raw input's
    // finalizer cannot throw; Inflater's original warn/end result must reach its consumer.
    pending.raw.close();
    match &pending.inflater {
        Some(item) => inflater(inf::native_inflater_finalize(item.0)), None => R::value(0),
    }
}
/// # Safety
/// Uniquely consumes diagnostics; pending original allocations must have been finalized first.
#[no_mangle]
pub unsafe extern "C" fn native_zip_file_stream_result_dispose(result: *mut R) {
    let value = std::mem::replace(&mut *result, R::value(0));
    assert!(value.pending.is_null(), "unhandled ZipFile construction allocations");
    if !value.coder.is_null() { coder::native_zip_coder_result_destroy(value.coder); }
    if !value.inflater.failure.payload.is_null() {
        if let Some(destroy) = value.inflater.failure.destroy { destroy(value.inflater.failure.payload); }
    }
}
