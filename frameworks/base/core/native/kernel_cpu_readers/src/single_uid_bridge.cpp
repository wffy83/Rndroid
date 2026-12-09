// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <optional>
#include <sys/types.h>
#include <cputimeinstate.h>
#include <log/log.h>
#include <cstddef>
#include <cstdint>
#include <vector>
// ABI-INTEROP: getUidCpuFreqTimeMs, getUidCpuFreqTimes
extern "C" bool native_single_uid_times_ms(int32_t uid, void* context,
        bool (*receive)(void*, const uint64_t*, size_t)) {
    auto sample = android::bpf::getUidCpuFreqTimes(uid);
    if (!sample) return false;
    size_t count = 0;
    for (const auto& cluster : *sample) count += cluster.size();
    std::vector<uint64_t> values;
    values.reserve(count);
    for (const auto& cluster : *sample) {
        for (uint64_t value : cluster) values.push_back(value / 1000000);
    }
    return receive(context, values.data(), values.size());
}
// ABI-INTEROP: addCpuTimeInFreqDelta
extern "C" void native_single_uid_times_mismatch(size_t actual, size_t expected) {
    ALOGE("Mismatch between eBPF data size (%d) and the counter size (%d)",
            static_cast<int>(actual), static_cast<int>(expected));
}
