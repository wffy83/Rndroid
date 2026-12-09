// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original synchronous com.android.internal.util.TokenBucket. No timer or worker is added.
#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
use native_handler_runtime::CallbackFailure;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
/// Complete com.android.internal.util.TokenBucket.java.
/// Holding table: no reference fields; all state is owned scalar data.
/// Unsynchronized fields: callers retain their original Android monitor.
pub struct TokenBucket {
    fill_delta: i32,
    capacity: i32,
    last_fill: i64,
    available: i32,
}
impl TokenBucket {
    /// Original full constructor's validation and elapsedRealtime-scaled initial timestamp.
    pub fn new(delta_ms: i32, capacity: i32, tokens: i32) -> Result<Self, CallbackFailure> {
        let invalid = |message: &str| {
            native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
        };
        if delta_ms <= 0 {
            return Err(invalid("deltaMs must be strictly positive"));
        }
        if capacity <= 0 {
            return Err(invalid("capacity must be strictly positive"));
        }
        if tokens < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        Ok(Self {
            fill_delta: delta_ms,
            capacity,
            last_fill: native_system_clock_client::elapsed_realtime() / i64::from(delta_ms),
            available: tokens.min(capacity),
        })
    }
    /// Original two-argument constructor begins completely filled.
    pub fn full(delta_ms: i32, capacity: i32) -> Result<Self, CallbackFailure> {
        Self::new(delta_ms, capacity, capacity)
    }
    /// Original reset validates before writing and samples the clock after available.
    pub fn reset(&mut self, tokens: i32) -> Result<(), CallbackFailure> {
        if tokens < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        self.available = tokens.min(self.capacity);
        self.last_fill = self.scaled_time();
        Ok(())
    }
    /// Original inspections refill lazily, including queries after an overlong interval.
    pub fn available(&mut self) -> i32 {
        self.fill();
        self.available
    }
    /// Original positive-token query.
    pub fn has(&mut self) -> bool {
        self.fill();
        self.available > 0
    }
    fn scaled_time(&self) -> i64 {
        native_system_clock_client::elapsed_realtime() / i64::from(self.fill_delta)
    }
    fn fill(&mut self) {
        let now = self.scaled_time();
        let diff = now.wrapping_sub(self.last_fill) as i32;
        self.available = self.capacity.min(self.available.wrapping_add(diff));
        self.last_fill = now;
    }
    /// Original get(n) fills first, including for n<=0.
    pub fn get_many(&mut self, n: i32) -> i32 {
        self.fill();
        if n <= 0 {
            return 0;
        }
        if n > self.available {
            let old = self.available;
            self.available = 0;
            old
        } else {
            self.available = self.available.wrapping_sub(n);
            n
        }
    }
    /// One token is consumed at the original caller's inspection, not asynchronously.
    pub fn get(&mut self) -> bool {
        self.get_many(1) == 1
    }
    /// Current original configured maximum.
    pub fn capacity(&self) -> i32 {
        self.capacity
    }
}
