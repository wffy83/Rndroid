// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsService.getUidStats's existing mature libnetworkstats backend.
//! No new helper C symbol, BPF engine, pinned-map handle or cross-APEX ABI is introduced.

// netd.h's global Stats typedef (six uint64_t fields), consumed by the existing same-APEX
// android::bpf::bpfGetUidStats(uid_t, Stats*) C++ function. Android disables C++ exceptions
// in this original library, and both architectures use the ordinary scalar/pointer ABI.
#[repr(C)]
#[derive(Default)]
struct Stats {
    rx_bytes: u64,
    rx_packets: u64,
    tx_bytes: u64,
    tx_packets: u64,
    tcp_rx_packets: u64,
    tcp_tx_packets: u64,
}

extern "C" {
    #[link_name = "_ZN7android3bpf14bpfGetUidStatsEjP5Stats"]
    fn original_bpf_get_uid_stats(uid: u32, stats: *mut Stats) -> i32;
}

pub(crate) fn get(uid: i32, kind: i32) -> i64 {
    let mut stats = Stats::default();
    // Original JNI starts with zeroed Stats. libnetworkstats maps ENOENT to successful
    // zero counters; every other read error becomes UNKNOWN, not IOException or zero.
    if unsafe { original_bpf_get_uid_stats(uid as u32, &mut stats) } != 0 {
        return -1;
    }
    (match kind {
        0 => stats.rx_bytes,
        1 => stats.rx_packets,
        2 => stats.tx_bytes,
        3 => stats.tx_packets,
        4 => stats.tcp_rx_packets,
        5 => stats.tcp_tx_packets,
        _ => return -1,
    }) as i64
}
