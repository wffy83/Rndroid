// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/SimpleClock.java
//   Copyright (C) 2018 The Android Open Source Project

//! `core/java/android/os/SimpleClock.java`, using a Native time source and zone value.
//! No Java Clock/Instant/ZoneId class graph or default-zone state is created here.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The only operation needed from a time source. A Rust closure can supply it directly.
pub trait MillisSource {
    /// The original source owner's error, propagated without changing its classification.
    type Error;
    /// Samples this source's epoch milliseconds on the calling thread.
    fn millis(&self) -> Result<i64, Self::Error>;
}

impl<E, F: Fn() -> Result<i64, E>> MillisSource for F {
    type Error = E;
    fn millis(&self) -> Result<i64, E> { self() }
}

/// A zone is metadata: changing it never adjusts the source's epoch milliseconds.
///
/// Holding table:
/// - `zone`: supplied zone value / owned / getZone metadata / this clock's drop.
/// - `source`: original time source / keepalive / reads, including withZone views /
///   the last clock or zone view's drop.
///
/// `Z` is the caller's existing zone representation; `Option<Z>` can express the original
/// constructor's accepted null zone. There is no zone parser, cache or global default here.
/// Unlike Java's wrapper chain, every withZone view retains the same source directly. It
/// remains readable after the original view drops and does not retain obsolete zone values.
pub struct SimpleClock<Z, S> {
    zone: Z,
    source: Arc<S>,
}

impl<Z, S> SimpleClock<Z, S> {
    /// Stores the zone and source without reading time or validating the zone.
    pub fn new(zone: Z, source: S) -> Self { Self { zone, source: Arc::new(source) } }

    /// Borrows the same zone value supplied at construction.
    pub fn zone(&self) -> &Z { &self.zone }

    /// Always returns a distinct view, including when the zone is unchanged.
    pub fn with_zone<T>(&self, zone: T) -> SimpleClock<T, S> {
        SimpleClock { zone, source: Arc::clone(&self.source) }
    }
}

impl<Z, S: MillisSource> SimpleClock<Z, S> {
    /// Invokes the retained source once, preserving its success or error.
    pub fn millis(&self) -> Result<i64, S::Error> { self.source.millis() }

    /// Samples millis exactly once, then represents Instant.ofEpochMilli with Rust's absolute
    /// SystemTime. Android's std stores signed i64 seconds on both ABIs; every i64 millisecond
    /// value fits, including MIN and negative subsecond values. No wall-clock read occurs here.
    pub fn instant(&self) -> Result<SystemTime, S::Error> {
        self.millis().map(|millis| {
            let duration = Duration::from_millis(millis.unsigned_abs());
            if millis < 0 { UNIX_EPOCH - duration } else { UNIX_EPOCH + duration }
        })
    }
}
