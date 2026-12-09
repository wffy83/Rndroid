// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#include <meminfo/procmeminfo.h>
#include <meminfo/sysmeminfo.h>

#include <array>
#include <cstdint>
#include <string_view>
#include <vector>

using namespace android;

// ABI-INTEROP: android_os_Process_getFreeMemory
extern "C" int64_t native_process_get_free_memory_impl(bool* success) {
    std::array<std::string_view, 2> tags{meminfo::SysMemInfo::kMemFree, meminfo::SysMemInfo::kMemCached};
    std::vector<uint64_t> memory(tags.size());
    meminfo::SysMemInfo info;
    *success = info.ReadMemInfo(tags.size(), tags.data(), memory.data());
    if (!*success) return -1;
    int64_t sum = 0;
    for (uint64_t value : memory) sum += value;
    return sum * 1024;
}
// ABI-INTEROP: android_os_Process_getPss
extern "C" int64_t native_process_get_pss_impl(int32_t pid) {
    meminfo::ProcMemInfo memory(pid);
    uint64_t pss;
    return memory.SmapsOrRollupPss(&pss) ? pss * 1024 : -1;
}
