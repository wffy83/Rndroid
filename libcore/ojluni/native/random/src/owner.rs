/*
 * Copyright (c) 1995, 2013, Oracle and/or its affiliates. All rights reserved.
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

// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
// Ported the original seed and bounded integer generation from java/util/Random.java.

//! java.util.Random constructors and nextInt(bound), with the original shared
//! default-constructor seedUniquifier and per-instance 48-bit seed.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod default_owner;
use std::{
    ffi::c_void,
    sync::atomic::{AtomicU64, Ordering},
};
use crate::native_java_random_abi::{DrawResult, RandomReference};

const MULTIPLIER: u64 = 0x5deece66d;
const ADDEND: u64 = 0xb;
const MASK: u64 = (1_u64 << 48) - 1;
#[cfg(target_os = "android")]
static SEED_UNIQUIFIER: AtomicU64 = AtomicU64::new(8682522807148012);

#[cfg(target_os = "android")]
fn default_seed() -> i64 {
    let mut current = SEED_UNIQUIFIER.load(Ordering::SeqCst);
    let unique = loop {
        let next = current.wrapping_mul(1181783497276652981);
        match SEED_UNIQUIFIER.compare_exchange(current, next,
            Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => break next,
            Err(observed) => current = observed,
        }
    };
    (unique as i64) ^ crate::native_system_time::nano_time()
}

/// Original java.util.Random allocation with its synchronized 48-bit seed.
pub struct JavaRandom {
    seed: AtomicU64,
}
impl JavaRandom {
    /// Original Random(long) initialization and its 48-bit seed scramble.
    pub fn new(seed: i64) -> Self {
        Self { seed: AtomicU64::new((seed as u64 ^ MULTIPLIER) & MASK) }
    }

    /// The original shared seedUniquifier CAS precedes the System.nanoTime read.
    #[cfg(target_os = "android")]
    pub fn new_default() -> Self { Self::new(default_seed()) }

    fn next(&self, bits: u32) -> i32 {
        let mut old = self.seed.load(Ordering::SeqCst);
        loop {
            let next = old.wrapping_mul(MULTIPLIER).wrapping_add(ADDEND) & MASK;
            match self
                .seed
                .compare_exchange_weak(old, next, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => return (next >> (48 - bits)) as i32,
                Err(observed) => old = observed,
            }
        }
    }
    /// Original nextInt(bound), including rejection sampling and invalid-bound failure.
    pub fn next_int(&self, bound: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
        next_int_with(bound, |bits| Ok(self.next(bits)))
    }
}

/// Original Random.nextInt's virtual next(bits) dispatch. SecureRandom's
/// actual subclass calls this SAME algorithm; it does not copy Random into
/// the APP/SPI or allocate a second 48-bit-seed Random instance.
pub fn next_int_with(bound: i32, mut next: impl FnMut(u32)
    -> Result<i32, native_handler_runtime::CallbackFailure>)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    if bound <= 0 { return Err(invalid_bound()); }
    if (bound & bound.wrapping_neg()) == bound {
        return Ok(((i64::from(bound) * i64::from(next(31)?)) >> 31) as i32);
    }
    loop {
        let bits = next(31)?;
        let value = bits % bound;
        if bits.wrapping_sub(value).wrapping_add(bound - 1) >= 0 { return Ok(value); }
    }
}

/// # Safety
/// The returned handle is owned by the caller and must be released once.
// API: C:java.util.Random#<init>(long)
#[no_mangle]
pub extern "C" fn native_java_random_create(seed: i64) -> RandomReference {
    sdk_reference(JavaRandom::new(seed))
}

fn sdk_reference(random: JavaRandom) -> RandomReference {
    let data = Box::into_raw(Box::new(random)).cast();
    RandomReference { data, next_int: native_java_random_next_int,
        next_float: native_java_random_next_float, release: native_java_random_release }
}
/// # Safety
/// `random` remains live through the call. A non-null failure transfers one original lease.
// API: M:java.util.Random#nextInt(int)
unsafe extern "C" fn native_java_random_next_int(
    random: *const c_void,
    bound: i32,
) -> DrawResult {
    match (*random.cast::<JavaRandom>()).next_int(bound) {
        Ok(value) => DrawResult { value, failure: std::ptr::null_mut() },
        Err(original) => DrawResult { value: 0, failure: original.into_owned_handle() },
    }
}
/// # Safety
/// `random` remains live through the call.
// API: M:java.util.Random#nextFloat()
unsafe extern "C" fn native_java_random_next_float(random: *const c_void) -> f32 {
    (*random.cast::<JavaRandom>()).next(24) as f32 / (1 << 24) as f32
}
/// # Safety
/// `random` is owned, no longer borrowed and released exactly once.
// API: C:java.util.Random#<init>(long)
unsafe extern "C" fn native_java_random_release(random: *mut c_void) {
    drop(Box::from_raw(random.cast::<JavaRandom>()));
}

#[cfg(target_os = "android")]
fn invalid_bound() -> native_handler_runtime::CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(
        &"bound must be positive".to_utf16_vec()))
}

// Keep the existing sole Host Throwable and stack providers. This is the same immutable
// IllegalArgumentException producer, not a device CoreOj DSO or a typed stand-in error.
#[cfg(not(target_os = "android"))]
fn invalid_bound() -> native_handler_runtime::CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    let data = unsafe { leaf::native_throwable_leaf_create(
        native_throwable_text_abi::Description::utf8(
            "java.lang.IllegalArgumentException", Some("bound must be positive")),
        native_stack_trace_capture()) };
    unsafe { native_handler_runtime::CallbackFailure::from_uncaught(
        native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload: data,
                destroy: Some(host_release_failure), describe: Some(host_describe_failure) },
            thread_death: false, print_stack: Some(leaf::native_throwable_leaf_print),
            readout: BorrowedException { context: data,
                operations: LocalExceptionReadout { print_no_args: None, describe: Some(host_describe_failure),
                    print_stack: Some(leaf::native_throwable_leaf_print),
                    leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None,
                    get_cause: None, unknown_host: false, dead_system: false,
                    thread_death: false, runtime_exception: true, java_error: false } },
        }) }
}
#[cfg(not(target_os = "android"))]
// API: M:java.util.Random#nextInt(int)
unsafe extern "C" fn host_release_failure(data: *mut c_void) {
    native_throwable_print_abi::leaf::native_throwable_leaf_release(data);
}
#[cfg(not(target_os = "android"))]
// API: M:java.util.Random#nextInt(int)
unsafe extern "C" fn host_describe_failure(data: *const c_void, context: *mut c_void,
    emit: native_throwable_text_abi::Text) {
    native_throwable_print_abi::leaf::native_throwable_leaf_describe_utf8(data, context, emit);
}
