/*
 * Copyright (C) 2026 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

// SystemServer startup for the original C++ services in frameworks/native.
#include <android/binder_manager.h>
#include <android/binder_stability.h>
#include <android/hidl/manager/1.2/IServiceManager.h>
#include <hidl/HidlTransportSupport.h>
#include <memtrackproxy/MemtrackProxy.h>
#include <schedulerservice/SchedulingPolicyService.h>
#include <stats/StatsAidl.h>
#include <stats/StatsHal.h>
#include <utils/Log.h>

// ABI-INTEROP: android_server_SystemServer_startIStatsService
extern "C" void native_system_server_start_stats_services() {
    using android::frameworks::stats::V1_0::IStats;
    using android::frameworks::stats::V1_0::implementation::StatsHal;
    android::sp<IStats> stats = new StatsHal();
    const android::status_t hidlStatus = stats->registerAsService();
    ALOGW_IF(hidlStatus != android::OK, "Cannot register HIDL %s: %d",
             IStats::descriptor, hidlStatus);

    using AidlStatsHal = aidl::android::frameworks::stats::StatsHal;
    auto aidlStats = ndk::SharedRefBase::make<AidlStatsHal>();
    const auto instance = std::string(AidlStatsHal::descriptor) + "/default";
    const binder_exception_t status =
            AServiceManager_addService(aidlStats->asBinder().get(), instance.c_str());
    ALOGW_IF(status != EX_NONE, "Cannot register AIDL %s: %d", instance.c_str(), status);
}

// ABI-INTEROP: android_server_SystemServer_startMemtrackProxyService
extern "C" void native_system_server_start_memtrack_proxy() {
    using aidl::android::hardware::memtrack::MemtrackProxy;
    constexpr char kService[] = "memtrack.proxy";
    auto proxy = ndk::SharedRefBase::make<MemtrackProxy>();
    auto binder = proxy->asBinder();
    AIBinder_forceDowngradeToLocalStability(binder.get());
    const binder_exception_t status = AServiceManager_addService(binder.get(), kService);
    LOG_ALWAYS_FATAL_IF(status != EX_NONE, "Cannot register %s: %d", kService, status);
}

extern "C" void native_system_server_start_hidl_services() {
    using ::android::frameworks::schedulerservice::V1_0::ISchedulingPolicyService;
    using ::android::frameworks::schedulerservice::V1_0::implementation::SchedulingPolicyService;
    using ::android::hardware::configureRpcThreadpool;
    using ::android::hidl::manager::V1_0::IServiceManager;

    configureRpcThreadpool(5, false /* callerWillJoin */);

    android::sp<ISchedulingPolicyService> schedulingService = new SchedulingPolicyService();
    if (IServiceManager::Transport::HWBINDER ==
        android::hardware::defaultServiceManager1_2()->getTransport(
                ISchedulingPolicyService::descriptor, "default")) {
        android::status_t err = schedulingService->registerAsService("default");
        LOG_ALWAYS_FATAL_IF(err != android::OK, "Cannot register %s: %d",
                            ISchedulingPolicyService::descriptor, err);
    } else {
        ALOGW("%s is deprecated. Skipping registration.", ISchedulingPolicyService::descriptor);
    }
}
