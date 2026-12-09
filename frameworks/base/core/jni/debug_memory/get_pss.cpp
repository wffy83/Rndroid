// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// android_os_Debug_getPssPid's AOSP API-34 calculation, without JNI array copies.
#include <stdint.h>
#include <meminfo/procmeminfo.h>
#include "DebugMemory.h"

// ABI-INTEROP: android_os_Debug_getPssPid
extern "C" bool native_debug_get_pss_details(int32_t pid, NativeDebugPssDetails* output) {
    static_assert(sizeof(NativeDebugPssDetails) == 8 * sizeof(int64_t));
    NativeDebugPssDetails result{};
    android::graphics_memory_pss graphics_mem{};
    if (android::read_memtrack_memory(pid, &graphics_mem) == 0) {
        result.sample.pss = result.sample.uss = result.sample.rss = result.memtrack[0] =
            graphics_mem.graphics + graphics_mem.gl + graphics_mem.other;
        result.memtrack[1] = graphics_mem.graphics;
        result.memtrack[2] = graphics_mem.gl;
        result.memtrack[3] = graphics_mem.other;
    }

    android::meminfo::ProcMemInfo proc_mem(pid);
    android::meminfo::MemUsage stats;
    if (!proc_mem.SmapsOrRollup(&stats)) {
        // The JNI producer returns zero before writing out-array values on this branch.
        return false;
    }
    result.sample.pss += stats.pss;
    result.sample.uss += stats.uss;
    result.sample.rss += stats.rss;
    result.sample.swap_pss = stats.swap_pss;
    result.sample.pss += result.sample.swap_pss;
    *output = result;
    return true;
}

// ABI-INTEROP: android_os_Debug_getPssPid
extern "C" NativeDebugPss native_debug_get_pss(int32_t pid) {
    NativeDebugPssDetails result{};
    native_debug_get_pss_details(pid, &result);
    return result.sample;
}
