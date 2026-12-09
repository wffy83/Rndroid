// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/Watchdog.java
// Copyright (C) 2008 The Android Open Source Project

//! Watchdog.getInterestingNativePids: only the original HAL/command sources, in Java HashSet
//! iteration order. No pid cache or process-state authority is copied into this owner.
use native_framework::native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

extern "C" {
    fn native_watchdog_collect_native_pids(context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, i32));
}

unsafe extern "C" fn push_pid(context: *mut c_void, pid: i32) {
    (*context.cast::<Vec<i32>>()).push(pid);
}

/// Original Watchdog native PID selection, shared by Watchdog and InitThreadPool dumps.
pub fn interesting_native_pids() -> Result<Vec<i32>, CallbackFailure> {
    let mut inserted = Vec::new();
    unsafe { native_watchdog_collect_native_pids((&mut inserted as *mut Vec<i32>).cast(), push_pid); }
    // Original AIDL/HIDL collection precedes Process.getPidsForCommands.
    if let Some(commands) = native_stack_command_pids(None)? {
        inserted.try_reserve(commands.len())
            .map_err(|_| native_framework::native_throwable_sdk::out_of_memory_failure())?;
        inserted.extend(commands);
    }
    // HashSet<Integer> is backed by HashMap's power-of-two table. Its iteration visits
    // buckets in index order and preserves insertion order within each bucket. Keep the
    // ordering of first appearances from ServiceManager, HIDL debugDump and /proc readdir.
    let mut unique = Vec::new();
    for pid in inserted {
        if !unique.contains(&pid) { unique.push(pid); }
    }
    let mut capacity = 16_usize;
    while unique.len() > capacity * 3 / 4 { capacity *= 2; }
    unique.sort_by_key(|pid| {
        let value = *pid as u32;
        ((value ^ (value >> 16)) as usize) & (capacity - 1)
    });
    Ok(unique)
}


// Original Watchdog.NATIVE_STACKS_OF_INTEREST. Only policy data remains in Watchdog;
// command matching and /proc access belong to the shared Process C++ owner.
const fn ascii<const N: usize>(input: &[u8; N]) -> [u16; N] {
    let mut output = [0; N];
    let mut index = 0;
    while index < N { output[index] = input[index] as u16; index += 1; }
    output
}
const NATIVE_STACKS_OF_INTEREST: &[Option<&[u16]>] = &[
    Some(&ascii(b"/system/bin/audioserver")),
    Some(&ascii(b"/system/bin/cameraserver")),
    Some(&ascii(b"/system/bin/drmserver")),
    Some(&ascii(b"/system/bin/keystore2")),
    Some(&ascii(b"/system/bin/mediadrmserver")),
    Some(&ascii(b"/system/bin/mediaserver")),
    Some(&ascii(b"/system/bin/netd")),
    Some(&ascii(b"/system/bin/sdcard")),
    Some(&ascii(b"/system/bin/surfaceflinger")),
    Some(&ascii(b"/system/bin/vold")),
    Some(&ascii(b"media.extractor")),
    Some(&ascii(b"media.metrics")),
    Some(&ascii(b"media.codec")),
    Some(&ascii(b"media.swcodec")),
    Some(&ascii(b"media.transcoding")),
    Some(&ascii(b"com.android.bluetooth")),
    Some(&ascii(b"/apex/com.android.os.statsd/bin/statsd")),
];

/// Original command-list selection for Watchdog and ANR, delegated to the same Process
/// owner. Unknown single names skip the query; null /proc results and real failures stay distinct.
pub fn native_stack_command_pids(only: Option<&str>) -> Result<Option<Vec<i32>>, CallbackFailure> {
    let Some(only) = only else {
        return native_framework::native_process_name::get_pids_for_commands(Some(NATIVE_STACKS_OF_INTEREST));
    };
    for command in NATIVE_STACKS_OF_INTEREST.iter().flatten() {
        if command.iter().copied().eq(only.encode_utf16()) {
            return native_framework::native_process_name::get_pids_for_commands(Some(&[Some(*command)]));
        }
    }
    Ok(None)
}
