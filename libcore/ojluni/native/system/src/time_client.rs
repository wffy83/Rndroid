// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless caller of the original shared System time operation.
extern "C" { fn native_system_current_time_millis() -> i64; }
extern "C" { fn native_system_nano_time() -> i64; }

/// Original monotonic nanoseconds, including signed-long wrap semantics.
pub fn nano_time() -> i64 { unsafe { native_system_nano_time() } }

/// Original Unix epoch milliseconds; does not initialize System's properties or default streams.
pub fn current_time_millis() -> i64 { unsafe { native_system_current_time_millis() } }
