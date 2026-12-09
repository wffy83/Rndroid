// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NetworkStatsFactory.Dependencies BPF reads through mature libnetworkstats.
//! No private pinned maps, empty fallback, JNI, or second accounting engine.
use native_framework::native_network_stats::value::{Entry, NetworkStats};
use std::{ffi::{c_char, c_void}, io};

#[repr(C)]
#[derive(Default)]
struct Row {
    iface: [c_char; 32],
    uid: u32,
    set: u32,
    tag: u32,
    rx_bytes: i64,
    rx_packets: i64,
    tx_bytes: i64,
    tx_packets: i64,
}

extern "C" {
    fn native_network_stats_read(detail: bool, output: *mut *mut c_void) -> i32;
    fn native_network_stats_row_count(snapshot: *const c_void) -> usize;
    fn native_network_stats_get_row(snapshot: *const c_void, index: usize, row: *mut Row);
    fn native_network_stats_release(snapshot: *mut c_void);
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
}

struct Snapshot(*mut c_void);
impl Drop for Snapshot {
    fn drop(&mut self) { unsafe { native_network_stats_release(self.0) } }
}

/// Same elapsedRealtime sample before the original nativeReadNetworkStatsDetail call.
pub(crate) fn read_detail() -> io::Result<NetworkStats> {
    read(true, "Failed to parse network stats")
}

/// Original device-level summary; parsing failures are IOException, never empty statistics.
pub(crate) fn read_summary_xt() -> io::Result<NetworkStats> {
    read(false, "Failed to parse bpf iface stats")
}

fn read(detail: bool, failure: &'static str) -> io::Result<NetworkStats> {
    let mut stats = NetworkStats::new(native_framework::native_system_clock_client::elapsed_realtime());
    let mut raw = std::ptr::null_mut();
    if unsafe { native_network_stats_read(detail, &mut raw) } != 0 {
        return Err(io::Error::new(io::ErrorKind::Other, failure));
    }
    let snapshot = Snapshot(raw);
    let count = unsafe { native_network_stats_row_count(snapshot.0) };
    for index in 0..count {
        let mut row = Row::default();
        unsafe { native_network_stats_get_row(snapshot.0, index, &mut row) };
        // getIfaceNameFromMap supplies a NUL-terminated name. Reuse the original shared
        // NewStringUTF scalar conversion and invalid-input reporting/throttle, not lossy UTF-8.
        let length = unsafe { native_string_utf_length(row.iface.as_ptr()) };
        let mut iface = vec![0_u16; row.iface.len()];
        let decoded = unsafe { native_platform_string_decode(row.iface.as_ptr(), iface.as_mut_ptr()) };
        debug_assert_eq!(length, decoded);
        iface.truncate(decoded);
        stats.insert_entry(Entry {
            iface: Some(iface), uid: row.uid as i32, set: row.set as i32, tag: row.tag as i32,
            metered: 0, roaming: 0, default_network: 0,
            rx_bytes: row.rx_bytes, rx_packets: row.rx_packets,
            tx_bytes: row.tx_bytes, tx_packets: row.tx_packets, operations: 0,
        });
    }
    Ok(stats)
}
