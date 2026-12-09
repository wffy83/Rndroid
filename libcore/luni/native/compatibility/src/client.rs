// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The native SDK calls used by other product images.
extern "C" {
    fn native_compatibility_query(change: i64) -> bool;
    fn native_compatibility_report(change: i64);
}

/// Queries the original process-wide compatibility delegate through the SDK.
pub fn is_change_enabled(change: i64) -> bool {
    unsafe { native_compatibility_query(change) }
}
/// Reports a change that is not guarded by an enabled-state query.
pub fn report_unconditional_change(change: i64) {
    unsafe { native_compatibility_report(change); }
}
