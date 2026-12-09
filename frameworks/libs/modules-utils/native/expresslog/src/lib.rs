// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 com.android.modules.expresslog reached Counter and Histogram operations.
//! Catalog filtering belongs to StatsD, not an added client-side registry or local counter.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod histogram;

extern "C" {
    fn native_platform_string_encode(input: *const u16, length: usize, output: *mut u8) -> usize;
    fn native_farmhash_fingerprint64(bytes: *const u8, length: usize) -> u64;
}

/// Counter.logIncrement(metricId) delegates with amount=1, then writes atom 528.
pub fn log_increment(metric_id: &str) {
    log_increment_utf16(&metric_id.to_utf16_vec(), 1);
}

/// Counter.logIncrementWithUid(metricId, uid), including the original UID field annotation.
pub fn log_increment_with_uid(metric_id: &str, uid: i32) {
    log_increment_with_uid_utf16(&metric_id.to_utf16_vec(), uid, 1);
}

/// Original long-amount overload for a UTF-16 caller; signed amounts are not validated.
pub fn log_increment_utf16(metric_id: &[u16], amount: i64) {
    let hash = hash_string(metric_id);
    let mut event = native_stats_event_sdk::Builder::new();
    event.set_atom_id(528);
    event.write_long(hash).write_long(amount);
    event.use_pooled_buffer();
    native_stats_event_sdk::write(event.build());
}

/// Original UID/long-amount overload; neither UID nor signed amount is filtered here.
pub fn log_increment_with_uid_utf16(metric_id: &[u16], uid: i32, amount: i64) {
    let hash = hash_string(metric_id);
    let mut event = native_stats_event_sdk::Builder::new();
    event.set_atom_id(644);
    event.write_long(hash).write_long(amount).write_int(uid);
    event.add_bool_annotation(1, true); // StatsLog.ANNOTATION_ID_IS_UID on preceding UID.
    event.use_pooled_buffer();
    native_stats_event_sdk::write(event.build());
}

/// Utils.hashString uses this tree's GetStringUTFChars bytes, including C0 80 for NUL,
/// four-byte supplementary characters and unreplaced isolated surrogates, not plain UTF-8.
fn hash_string(metric_id: &[u16]) -> i64 {
    let mut bytes = vec![0_u8; metric_id.len() * 3 + 1];
    let length = unsafe {
        native_platform_string_encode(metric_id.as_ptr(), metric_id.len(), bytes.as_mut_ptr())
    };
    unsafe { native_farmhash_fingerprint64(bytes.as_ptr(), length) as i64 }
}
