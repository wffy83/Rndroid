// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original API-34 coretests/CTS DebugTest samples relevant to android_os_Debug.cpp.
//! Only the named Native fragment of CTS testGetAndReset is included: its ART
//! allocation/GC/loaded-class/HPROF assertions have no Native runtime equivalent.

use native_debug_memory_client as debug;

/// core/tests/coretests/src/com/android/internal/os/DebugTest.java:testGetMemoryInfo.
#[test]
fn test_get_memory_info() {
    let mut info = debug::MemoryInfo::default();
    debug::get_memory_info(-1, &mut info);
}

/// cts/tests/tests/os/src/android/os/cts/DebugTest.java:testGetAndReset, Native calls.
#[test]
fn test_get_and_reset_native_fragment() {
    assert!(debug::get_native_heap_size() >= 0);
    assert!(debug::get_native_heap_allocated_size() >= 0);
    assert!(debug::get_native_heap_free_size() >= 0);
    assert!(debug::get_native_heap_size() >= 0);
    assert!(native_debug_pss_client::get_current_pss() >= 0);
    debug::get_binder_received_transactions();
    debug::get_binder_sent_transactions();
    let mut info = debug::MemoryInfo::default();
    debug::get_current_memory_info(&mut info);
}
