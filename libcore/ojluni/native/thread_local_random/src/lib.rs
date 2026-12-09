// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.util.concurrent.ThreadLocalRandom.current/nextInt for real IME tags.
//! Class generators live once in core-oj. Seed/probe live in the same original
//! Thread allocation, never a Framework TLS replica or synthetic thread ID.
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

use once_cell::sync::OnceCell;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};

static PROBE_GENERATOR: AtomicI32 = AtomicI32::new(0);
static SEEDER: OnceCell<AtomicU64> = OnceCell::new();
static INSTANCE: ThreadLocalRandom = ThreadLocalRandom;
/// Original shared class instance; mutable seed/probe remain on each Thread.
pub struct ThreadLocalRandom;

fn mix64(mut value: u64) -> u64 {
    value = (value ^ (value >> 33)).wrapping_mul(0xff51afd7ed558ccd);
    value = (value ^ (value >> 33)).wrapping_mul(0xc4ceb9fe1a85ec53);
    value ^ (value >> 33)
}
fn mix32(mut value: u64) -> i32 {
    value = (value ^ (value >> 33)).wrapping_mul(0xff51afd7ed558ccd);
    ((value ^ (value >> 33)).wrapping_mul(0xc4ceb9fe1a85ec53) >> 32) as i32
}
fn initialize_class() -> &'static AtomicU64 {
    SEEDER.get_or_init(|| {
        let seed = mix64(native_system_time::current_time_millis() as u64)
            ^ mix64(native_system_time::nano_time() as u64);
        // Android's jdk.internal.misc.VM.savedProps starts empty. This tree's
        // System1701 comments out saveAndRemoveProperties, with no device-side
        // writer; getSavedProperty("java.util.secureRandomSeed") is therefore
        // genuinely null here. Do not substitute Android SystemProperties or
        // the mutable public System.props for that distinct VM mechanism.
        AtomicU64::new(seed)
    })
}
/// Original current() checks this current Thread's probe after class init.
pub fn current() -> &'static ThreadLocalRandom {
    let seeder = initialize_class();
    let thread = native_thread_client::Thread::current();
    unsafe {
        if thread.thread_local_random_probe() == 0 {
            let probe = PROBE_GENERATOR.fetch_add(0x9e3779b9_u32 as i32, Ordering::SeqCst)
                .wrapping_add(0x9e3779b9_u32 as i32);
            let probe = if probe == 0 { 1 } else { probe };
            let seed = mix64(seeder.fetch_add(0xbb67ae8584caa73b, Ordering::SeqCst));
            thread.initialize_thread_local_random(seed as i64, probe);
        }
    }
    &INSTANCE
}
impl ThreadLocalRandom {
    /// Original unbounded int: nextSeed updates same Thread seed using its
    /// actual getId before Android's mix32; no bound/retry or cached draw.
    pub fn next_int(&self) -> i32 {
        let thread = native_thread_client::Thread::current();
        mix32(unsafe { thread.next_thread_local_random_seed() } as u64)
    }
    /// Android 14 nextInt(bound), sharing this same Thread's seed/probe.
    pub fn next_int_bound(&self, bound: i32) -> Result<i32, native_handler_runtime::CallbackFailure> {
        if bound <= 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"bound must be positive".encode_utf16().collect::<Vec<_>>())));
        }
        let mask = bound - 1;
        let mut value = self.next_int();
        if bound & mask == 0 { return Ok(value & mask); }
        loop {
            let candidate = ((value as u32) >> 1) as i32;
            value = candidate % bound;
            if candidate.wrapping_add(mask).wrapping_sub(value) >= 0 { return Ok(value); }
            value = self.next_int();
        }
    }

}
