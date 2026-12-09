/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 1994, 2013, Oracle and/or its affiliates. All rights reserved.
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

//! FileInputStream.getChannel on the original stream, used by Rust and existing SDK consumers.
#[cfg(not(native_framework_libcore))]
use super::{
    native_file_input_stream_close, native_file_input_stream_release,
    native_file_input_stream_retain, ChannelOperations,
};
use super::Stream;
#[cfg(not(native_framework_libcore))]
use crate::native_file_channel_abi as channel;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_file_channel as channel;
use std::{ffi::c_void, sync::atomic::Ordering};

/// Acquires the original cached channel and its separate external parent lease.
/// The Stream must be a live allocation of the original FileInputStream Arc.
#[cfg(native_framework_libcore)]
pub(super) unsafe fn get_channel(owner: *const Stream) -> Result<*const c_void, i32> {
    let stream = unsafe { &*owner };
    let _lock = stream._this_monitor.enter();
    let mut cached = stream.channel.load(Ordering::Acquire);
    if cached.is_null() {
        cached = unsafe { channel::create_cache(&stream.fd, owner)? }.cast_mut();
        stream.channel.store(cached, Ordering::Release);
    }
    unsafe { channel::acquire(cached) };
    Ok(cached)
}

/// Original getChannel in reference builds, with one lease of the cached channel.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_input_stream_channel(
    stream: *const c_void,
    allocation_error: *mut i32,
) -> *const c_void {
    let owner = &*stream.cast::<Stream>();
    let _lock = owner._this_monitor.enter();
    *allocation_error = 0;
    let mut cached = owner.channel.load(Ordering::Acquire);
    if cached.is_null() {
        let parent = channel::Parent {
            object: stream,
            retain: native_file_input_stream_retain,
            release: native_file_input_stream_release,
            close: native_file_input_stream_close,
            close_readout: super::native_file_input_stream_close_exception_readout,
        };
        cached = channel::native_file_channel_create_cache(
            owner.raw_descriptor(), parent, allocation_error,
        ).cast_mut();
        if cached.is_null() { return std::ptr::null(); }
        // Publish the immutable reference-build operations with the cache.
        (*owner.channel_operations.get()).write(ChannelOperations {
            close: channel::native_file_channel_close,
            release_cache: channel::native_file_channel_release_cache,
            close_readout: channel_close_readout,
        });
        owner.channel.store(cached, Ordering::Release);
    }
    channel::native_file_channel_acquire(cached);
    cached
}

#[cfg(not(native_framework_libcore))]
unsafe fn channel_close_readout(
    failure: &channel::Failure,
) -> native_throwable_print_abi::BorrowedException {
    #[cfg(target_os = "android")]
    {
        crate::native_core_oj::native_file_channel::close_failure_readout(failure)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = failure;
        native_throwable_print_abi::BorrowedException::UNAVAILABLE
    }
}
