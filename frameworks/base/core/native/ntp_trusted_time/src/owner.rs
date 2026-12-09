// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/NtpTrustedTime.java
//   Copyright (C) 2011 The Android Open Source Project

//! Original `android.util.NtpTrustedTime` singleton's cached-result portion.
//!
//! The singleton records the actual Application identity selected by the first caller.
//! ActivityThread's mAllApplications roots that Application for this process lifetime; this
//! cache owner neither duplicates that root nor creates a Context proxy or second time cache.

use binder::{ExceptionCode, Status};
use crate::native_context_impl::NativeApplicationContext;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Three immutable fields consumed by TimeDetectorService.latestNetworkTime from TimeResult.
pub struct CachedTimeProjection {
    /// Time from the successful NTP reply in Unix epoch milliseconds.
    pub unix_epoch_millis: i64,
    /// Elapsed realtime at the successful reply.
    pub elapsed_realtime_millis: i64,
    /// Uncertainty reported by the successful reply.
    pub uncertainty_millis: i32,
}

struct State {
    _application: usize,
    cached: Option<CachedTimeProjection>,
}

static SINGLETON: Mutex<Option<State>> = Mutex::new(None);

/// A handle to the process-wide NTP cache and its first Application identity.
#[derive(Clone, Copy)]
pub struct NtpTrustedTime(&'static Mutex<Option<State>>);

impl NtpTrustedTime {
    /// Original synchronized getInstance, using the actual getApplicationContext result.
    pub fn get_instance(context: &NativeApplicationContext) -> binder::Result<Self> {
        let application = context.application_context().ok_or_else(|| {
            Status::new_exception_str(
                ExceptionCode::NULL_POINTER, Some("NtpTrustedTime application context is null"),
            )
        })?;
        let identity = application.as_owner_handle();
        if identity.is_null() {
            return Err(Status::new_exception_str(
                ExceptionCode::NULL_POINTER, Some("NtpTrustedTime application context is null"),
            ));
        }
        let mut state = SINGLETON.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.get_or_insert(State { _application: identity as usize, cached: None });
        Ok(Self(&SINGLETON))
    }

    /// Reads the original retained TimeResult projection when available.
    pub fn get_cached_time_result(self) -> Option<CachedTimeProjection> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(|state| state.cached)
    }

    /// Updates the time, elapsed time and uncertainty of the original cached result.
    pub fn set_cached_projection(self, value: &CachedTimeProjection) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("initialized NtpTrustedTime").cached = Some(*value);
    }

    /// Clears the original cached TimeResult.
    pub fn clear_cached_time_result(self) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("initialized NtpTrustedTime").cached = None;
    }
}
