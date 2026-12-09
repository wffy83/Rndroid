// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android/system/suspend/internal/ISuspendControlServiceInternal.h>
#include <android/system/suspend/internal/WakeLockInfo.h>
#include <binder/IServiceManager.h>
#include <utils/String16.h>

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <mutex>
#include <new>
#include <string>
#include <vector>

using android::String16;
using android::defaultServiceManager;
using android::interface_cast;
using android::sp;
using android::system::suspend::internal::ISuspendControlServiceInternal;
using android::system::suspend::internal::WakeLockInfo;

namespace {

struct SuspendStatsClient {
    std::mutex mutex;
    sp<ISuspendControlServiceInternal> service;
};

void fail(char* error, size_t capacity, const std::string& detail) {
    if (error == nullptr || capacity == 0) return;
    std::snprintf(error, capacity, "%s", detail.c_str());
}

}  // namespace

extern "C" void* native_battery_stats_suspend_client_create() {
    return new (std::nothrow) SuspendStatsClient();
}

extern "C" void native_battery_stats_suspend_client_release(void* opaque) {
    delete static_cast<SuspendStatsClient*>(opaque);
}

extern "C" bool native_battery_stats_read_suspend_wakelocks(
        void* opaque,
        void (*row)(void*, const uint8_t*, size_t, int64_t, int64_t),
        void* row_context, char* error, size_t error_capacity) {
    if (opaque == nullptr || row == nullptr) {
        fail(error, error_capacity, "invalid SystemSuspend wakelock query arguments");
        return false;
    }
    auto* client = static_cast<SuspendStatsClient*>(opaque);
    std::lock_guard<std::mutex> lock(client->mutex);
    // KernelWakelockReader.waitForSuspendControlService replaces the proxy on every sample.  This
    // is what lets a subsequent UPDATE_ALL recover after a remote failure without a separate
    // death-recipient or a second SystemSuspend authority.
    client->service = nullptr;
    const auto manager = defaultServiceManager();
    for (int attempt = 0; attempt < 5 && client->service == nullptr; ++attempt) {
        const auto binder = manager->getService(String16("suspend_control_internal"));
        if (binder != nullptr) {
            client->service = interface_cast<ISuspendControlServiceInternal>(binder);
        }
    }
    if (client->service == nullptr) {
        fail(error, error_capacity, "Required service suspend_control_internal not available");
        return false;
    }

    std::vector<WakeLockInfo> stats;
    const auto status = client->service->getWakeLockStats(&stats);
    if (!status.isOk()) {
        fail(error, error_capacity,
             std::string("Failed to obtain wakelock stats from ISuspendControlService: ")
                     + status.toString8().c_str());
        return false;
    }
    for (const auto& stat : stats) {
        row(row_context, reinterpret_cast<const uint8_t*>(stat.name.data()), stat.name.size(),
            stat.activeCount, stat.totalTime);
    }
    return true;
}
