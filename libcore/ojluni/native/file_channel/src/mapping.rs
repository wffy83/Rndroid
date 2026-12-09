/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 2000, 2013, Oracle and/or its affiliates. All rights reserved.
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

//! FileChannelImpl.map READ_ONLY and its original Unmapper, not MemoryMappedFile.
use super::{discard, io_failure, mapping_oom_failure, Core, OperationReference};
use native_direct_buffer_abi as buffer;
use crate::native_file_channel_abi::{Failure, MapResult};
use crate::native_file_channel_threads::{file_dispatcher, mapping_native as raw, EndError};
use native_monitor_client::Monitor;
use native_thread_client::{self as thread, Thread};
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicI32, AtomicI64, Ordering},
        Arc, Mutex,
    },
};

static COUNT: AtomicI32 = AtomicI32::new(0);
static TOTAL_SIZE: AtomicI64 = AtomicI64::new(0);
static TOTAL_CAPACITY: AtomicI64 = AtomicI64::new(0);
static UNMAPPER_MONITOR: Mutex<Option<Arc<Monitor>>> = Mutex::new(None);
fn monitor() -> Arc<Monitor> {
    UNMAPPER_MONITOR.lock().unwrap().get_or_insert_with(|| Arc::new(Monitor::new())).clone()
}
struct Unmapper {
    address: i64,
    size: i64,
    capacity: i32,
}
impl Unmapper {
    fn new(address: i64, size: i64, capacity: i32) -> Self {
        let monitor = monitor();
        let _lock = monitor.enter();
        COUNT.fetch_add(1, Ordering::SeqCst);
        TOTAL_SIZE.fetch_add(size, Ordering::SeqCst);
        TOTAL_CAPACITY.fetch_add(capacity as i64, Ordering::SeqCst);
        Self {
            address,
            size,
            capacity,
        }
    }
    unsafe fn run(&mut self) -> Failure {
        if self.address == 0 { return Failure::success(); }
        if let Err(errno) = raw::unmap(self.address, self.size) { return io_failure("Unmap failed", errno); }
        self.address = 0;
        // Android duplicateForMapping returns an invalid descriptor: no dup/close syscall.
        let monitor = monitor();
        let _lock = monitor.enter();
        COUNT.fetch_sub(1, Ordering::SeqCst);
        TOTAL_SIZE.fetch_sub(self.size, Ordering::SeqCst);
        TOTAL_CAPACITY.fetch_sub(self.capacity as i64, Ordering::SeqCst);
        Failure::success()
    }
}
unsafe extern "C" fn unmap(context: *mut c_void) -> Failure {
    Box::from_raw(context.cast::<Unmapper>()).run()
}
fn failed(code: i32, failure: Failure) -> MapResult {
    let failure = if failure.payload.is_null() && matches!(code, 2..=4) {
        super::exceptions::closed(code)
    } else {
        failure
    };
    MapResult {
        buffer: std::ptr::null(),
        code,
        failure,
    }
}
fn policy(error: file_dispatcher::PolicyFailure) -> MapResult {
    failed(6, super::exceptions::policy(error.into_raw()))
}
fn map_error(error: raw::MapError) -> MapResult {
    match error {
        raw::MapError::Io(errno) => failed(1, io_failure("Map failed", errno)),
        raw::MapError::OutOfMemory(errno) => failed(1, mapping_oom_failure(errno)),
    }
}

/// # Safety
/// channel is borrowed from a live external reference for the entire call. Success transfers
/// the mapped DirectByteBuffer view. Failures transfer their original owner payload. Code 12
/// belongs to the fatal Cleaner boundary, not consumer IOException recovery.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_channel_map_buffer_readonly(
    channel: *const c_void,
    position: i64,
    size: i64,
) -> MapResult {
    map_readonly(channel, position, size)
}

pub(super) unsafe fn map_readonly(channel: *const c_void, position: i64, size: i64) -> MapResult {
    let core = &*channel.cast::<Core>();
    if !core.channel.is_open() {
        return failed(2, Failure::success());
    }
    if position < 0 {
        return failed(7, Failure::success());
    }
    if size < 0 {
        return failed(8, Failure::success());
    }
    let end = match position.checked_add(size) {
        Some(end) => end,
        None => return failed(9, Failure::success()),
    };
    if size > i32::MAX as i64 {
        return failed(10, Failure::success());
    }
    // No positionLock in the original map, unlike size(). The original mode and readable
    // gates are invariant for this FileInputStream READ_ONLY call, not omitted generic APIs.
    let mut address = -1;
    let outcome = (|| -> Result<*const c_void, MapResult> {
        super::acquire(channel);
        core.channel
            .begin_with_keep_alive(Some(Box::new(OperationReference(channel))))
            .map_err(|e| failed(1, e.into_raw()))?;
        core.owner.threads.with_registration(|| {
            if !core.channel.is_open() { return Ok(std::ptr::null()); }
            let filesize = loop {
                let value = match file_dispatcher::size(core.owner.descriptor_number()) {
                    Ok(value) => value,
                    Err(file_dispatcher::SizeError::Io(errno)) => return Err(failed(1, io_failure("Size failed", errno))),
                    Err(file_dispatcher::SizeError::Policy(error)) => return Err(policy(error)),
                };
                if value != -3 || !core.channel.is_open() { break value; }
            };
            if !core.channel.is_open() { return Ok(std::ptr::null()); }
            if filesize < end {
                // Original IOException message, created here before the common finally.
                // ICUBinary must not reconstruct this diagnostic from a private error code.
                return Err(failed(11, super::owned_io_error(super::IoError {
                    message: b"Channel not open for writing - cannot extend file to required size".to_vec(),
                    mmap_oom_errno: None,
                    exception: super::exceptions::Exception::new("java.io.IOException",
                        Some("Channel not open for writing - cannot extend file to required size"), None, false),
                })));
            }
            if size == 0 {
                address = 0;
                return Ok(buffer::native_direct_buffer_mapped(0, 0, std::ptr::null()));
            }
            let page_position = position % raw::page_size();
            let map_position = position - page_position;
            let map_size = size + page_position;
            file_dispatcher::on_read_from_disk().map_err(policy)?;
            address = match raw::map_readonly(core.owner.descriptor_number(), map_position, map_size) {
                Ok(address) => address,
                Err(raw::MapError::OutOfMemory(_)) => {
                    // Only the VM System.gc mechanism is removed. Original sleep is interruptible;
                    // catch restores self-interruption, with no second read policy/open gate.
                    if thread::sleep(100, 0) == Err(thread::SleepError::Interrupted) {
                        let failure = Thread::current().interrupt();
                        if !failure.payload.is_null() { return Err(failed(6, failure)); }
                    }
                    raw::map_readonly(core.owner.descriptor_number(), map_position, map_size)
                        .map_err(map_error)?
                },
                Err(error) => return Err(map_error(error)),
            };
            let cleanup = buffer::Cleanup { context: Box::into_raw(Box::new(
                Unmapper::new(address, map_size, size as i32))).cast(), run: unmap };
            // No &[u8] from raw mmap or IOStatus.INTERRUPTED. The original unchecked address
            // remains raw until the buffer owner performs an actual checked byte access.
            Ok(buffer::native_direct_buffer_mapped(address.wrapping_add(page_position), size as i32, &cleanup))
        }).map_err(|_| failed(5, Failure::success()))?
    })();
    // Finally removes the original NativeThreadSet registration BEFORE end. end's failure
    // overrides an operation failure; a successfully constructed but unreturned view releases
    // its MemoryRef. An abnormal Cleaner outcome retains the original fatal disposition.
    if let Err(error) = core.channel.end(!(-6..=-1).contains(&address)) {
        match outcome {
            Ok(view) if !view.is_null() => {
                let failure = buffer::native_direct_buffer_release(view);
                if !failure.payload.is_null() {
                    return failed(12, failure);
                }
            }
            Err(previous) => discard(previous.failure),
            _ => {}
        }
        return failed(
            match error {
                EndError::ClosedByInterrupt => 3,
                EndError::AsynchronousClose => 4,
            },
            Failure::success(),
        );
    }
    match outcome {
        Ok(buffer) => MapResult {
            buffer,
            code: 0,
            failure: Failure::success(),
        },
        Err(error) => error,
    }
}
