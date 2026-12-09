// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original CachedAppOptimizer native sysinfo operation; no Java/JNI runtime is retained.
#define LOG_TAG "CachedAppOptimizer"
#define ATRACE_TAG ATRACE_TAG_ACTIVITY_MANAGER
#include <android-base/logging.h>
#include <sys/sysinfo.h>
#include <meminfo/sysmeminfo.h>
#include <binder/IPCThreadState.h>
#include <processgroup/processgroup.h>
#include <cstring>
#include <string>
#include <unistd.h>
#include <atomic>
#include <utils/Trace.h>

#define ATRACE_COMPACTION_TRACK "Compaction"
#include "../../../jni/CachedAppOptimizerCompaction.h"

// ABI-INTEROP: com_android_server_am_CachedAppOptimizer_compactProcess
extern "C" void native_cached_app_optimizer_compact_anon(int32_t pid) {
    android::compactProcessOrFallback(pid, COMPACT_ACTION_ANON_FLAG);
}

// ABI-INTEROP: com_android_server_am_CachedAppOptimizer_getUsedZramMemory
extern "C" int64_t native_cached_app_optimizer_zram_kib() {
    return android::meminfo::SysMemInfo().mem_zram_kb();
}

// ABI-INTEROP: com_android_server_am_CachedAppOptimizer_cancelCompaction
extern "C" void native_cached_app_optimizer_cancel_compaction() {
    android::cancelRunningCompaction.store(true);
    ATRACE_INSTANT_FOR_TRACK(ATRACE_COMPACTION_TRACK, "Cancel compaction");
}

// ABI-INTEROP: com_android_server_am_CachedAppOptimizer_getFreezerCheckPath
extern "C" void native_cached_app_optimizer_get_freezer_check_path(
        void* context, void (*receive)(void*, const char*, size_t)) {
    std::string path;
    if (!getAttributePathForTask("FreezerState", getpid(), &path)) path = "";
    receive(context, path.data(), path.size());
}

// ABI-INTEROP: com_android_server_am_CachedAppOptimizer_isFreezerProfileValid
extern "C" bool native_cached_app_optimizer_is_freezer_profile_valid() {
    return isProfileValidForProcess("Frozen", getuid(), getpid()) &&
            isProfileValidForProcess("Unfrozen", getuid(), getpid());
}

// ABI-INTEROP: com_android_server_am_CachedAppOptimizer_getBinderFreezeInfo
extern "C" int32_t native_cached_app_optimizer_get_binder_freeze_info(
        int32_t pid, void* context, void (*throw_runtime)(void*, const char*)) {
    uint32_t sync_received = 0, async_received = 0;
    const int error = android::IPCThreadState::getProcessFreezeInfo(
            pid, &sync_received, &async_received);
    // Original JNI uses strerror(error), not strerror(-error).
    if (error < 0) throw_runtime(context, strerror(error));
    return static_cast<int32_t>((sync_received & 1) | ((async_received << 1) & 2)
            | ((sync_received << 1) & 4));
}

// ABI-INTEROP: com_android_server_am_CachedAppOptimizer_getFreeSwapPercent
extern "C" double native_cached_app_optimizer_get_free_swap_percent() {
    struct sysinfo memoryInfo;
    int error = sysinfo(&memoryInfo);
    if (error == -1) {
        LOG(ERROR) << "Could not check free swap space";
        return 0;
    }
    // Preserve the original division, including zero-total-swap NaN/Inf behavior.
    return static_cast<double>(memoryInfo.freeswap) / static_cast<double>(memoryInfo.totalswap);
}
