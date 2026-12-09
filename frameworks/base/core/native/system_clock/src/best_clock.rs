// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/BestClock.java
//   Copyright (C) 2018 The Android Open Source Project

//! `core/java/android/os/BestClock.java`: prioritized reads, not a Java Clock hierarchy.

use crate::native_system_clock_client::simple_clock::{MillisSource, SimpleClock};
use native_handler_runtime::CallbackFailure;
use std::fmt::{Debug, Display};
use std::time::SystemTime;

/// The source owner classifies its errors. BestClock catches only DateTimeException and
/// creates that same category when every source is unavailable; other errors stay intact.
pub trait FallbackError: Display {
    /// Whether the original DateTimeException catch accepts this failure.
    fn is_date_time(&self) -> bool;
    /// Constructs the original DateTimeException when no clock supplies a value.
    fn no_clocks_available(message: String) -> Self;
    /// Log.w failed outside the DateTimeException catch body: preserve its original payload.
    fn log_failure(failure: CallbackFailure) -> Self;
}

/// A priority list belongs to this clock, never to a new time service or global cache.
///
/// Holding table:
/// - `clocks`: source clocks / owned / original ordered reads / last clock or zone view drop.
///
/// All real Android constructors supply a fixed list. Rust owns this list instead of retaining
/// a Java varargs array; each source still owns its original captured state. Error diagnostics
/// use the real Native sources' Debug text rather than fabricating Java class names/hashes.
struct Prioritized<S> { clocks: Box<[S]> }

impl<S: MillisSource + Debug> MillisSource for Prioritized<S>
where S::Error: FallbackError {
    type Error = S::Error;

    fn millis(&self) -> Result<i64, S::Error> {
        for clock in &self.clocks {
            match clock.millis() {
                Ok(millis) => return Ok(millis),
                Err(error) if error.is_date_time() => {
                    // Same synchronous Log.w, MAIN buffer and tag, before the next read.
                    const TAG: &[u16] = &[66, 101, 115, 116, 67, 108, 111, 99, 107]; // BestClock
                    let message = error.to_string().encode_utf16().collect::<Vec<_>>();
                    crate::native_log_output::warning_nullable(crate::native_log_output::MAIN, Some(TAG),
                        Some(&message)).map_err(S::Error::log_failure)?;
                }
                Err(error) => return Err(error),
            }
        }
        Err(S::Error::no_clocks_available(format!(
            "No clocks in {:?} were able to provide time", self.clocks)))
    }
}

/// Original BestClock, composed with the same SimpleClock behavior for zone and instant.
///
/// Holding table:
/// - `clock`: zone and priority list / owned / reads and zone views / this view's drop;
///   SimpleClock retains the list until its final zone view drops.
///
/// Reads run on the caller's thread with no added lock, task, Binder identity change or cache.
pub struct BestClock<Z, S> { clock: SimpleClock<Z, Prioritized<S>> }

impl<Z, S: MillisSource + Debug> BestClock<Z, S>
where S::Error: FallbackError {
    /// Construction neither reads a source nor requires a nonempty list / nonnull zone.
    pub fn new(zone: Z, clocks: impl Into<Box<[S]>>) -> Self {
        Self { clock: SimpleClock::new(zone, Prioritized { clocks: clocks.into() }) }
    }

    /// Borrows this view's zone metadata.
    pub fn zone(&self) -> &Z { self.clock.zone() }
    /// Reads sources in priority order, catching only original DateTime failures.
    pub fn millis(&self) -> Result<i64, S::Error> { self.clock.millis() }
    /// Samples the prioritized sources once and converts those milliseconds to SystemTime.
    pub fn instant(&self) -> Result<SystemTime, S::Error> { self.clock.instant() }

    /// Creates a new zone view retaining the same prioritized sources.
    pub fn with_zone<T>(&self, zone: T) -> BestClock<T, S> {
        BestClock { clock: self.clock.with_zone(zone) }
    }
}
