// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// Original com_android_internal_os_KernelSingleProcessCpuThreadReader.cpp's BPF calls.
// Java registration, ScopedArray and mock-JNI parsing retire; libtimeinstate owns all BPF state.
#include <optional>
#include <sys/types.h>
#include <cputimeinstate.h>
#include <log/log.h>
#include <cstddef>
#include <cstdint>
#include <vector>
// ABI-INTEROP: getCpuFrequencyCount
extern "C" int32_t native_single_process_frequency_count() {
    auto frequencies = android::bpf::getCpuFreqs();
    if (!frequencies) { ALOGE("Cannot obtain CPU frequency count"); return 0; }
    size_t count = 0;
    for (const auto& cluster : *frequencies) count += cluster.size();
    return static_cast<int32_t>(count);
}
// ABI-INTEROP: startTrackingProcessCpuTimes
extern "C" bool native_single_process_tracking_start(int32_t pid) {
    return android::bpf::startTrackingProcessCpuTimes(pid);
}
// ABI-INTEROP: startAggregatingThreadCpuTimes
extern "C" bool native_single_process_aggregate(int32_t tid) {
    return android::bpf::startAggregatingTaskCpuTimes(tid, 1);
}
// ABI-INTEROP: readProcessCpuUsage
extern "C" bool native_single_process_times(int32_t pid, void* context,
        bool (*receive)(void*, uint16_t, const uint64_t*, size_t)) {
    auto data = android::bpf::getAggregatedTaskCpuFreqTimes(pid, {0, 1});
    if (!data) return false;
    for (uint16_t key : {0, 1}) {
        for (const auto& cluster : (*data)[key]) {
            if (!receive(context, key, cluster.data(), cluster.size())) return false;
        }
    }
    return true;
}
// ABI-INTEROP: readProcessCpuUsage, flattenTimeInStateData
extern "C" void native_single_process_error(int32_t kind, size_t actual, size_t expected,
        int32_t pid) {
    switch (kind) {
        case 0: ALOGE("Cannot read thread CPU times for PID %d", pid); break;
        case 1: ALOGE("CPU time-in-state reader returned data for %zu frequencies; expected: %zu",
                     actual, expected); break;
        case 2: ALOGE("Invalid threadCpuTimesMillis array length: %zu frequencies; expected: %zu",
                     actual, expected); break;
        case 3: ALOGE("Invalid selectedThreadCpuTimesMillis array length: %zu frequencies; expected: %zu",
                     actual, expected); break;
    }
}
