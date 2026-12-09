// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Native boundary of com_android_server_sensor_SensorService.cpp. The mature sensor engine,
// HAL, Binder interface, UID and privacy policies remain in the original shared library.
#include <android-base/properties.h>
#include <binder/IServiceManager.h>
#include <cutils/trace.h>
#include <log/log.h>
#include <sensorservice/SensorService.h>
#include <utils/SystemClock.h>
#include <cinttypes>

namespace {
class ProximityActiveListener final : public android::SensorService::ProximityActiveListener {
    void* const context;
    void (*const callback)(void*, bool);
    void (*const release)(void*);
public:
    ProximityActiveListener(void* context, void (*callback)(void*, bool), void (*release)(void*))
          : context(context), callback(callback), release(release) {}
    ~ProximityActiveListener() override { release(context); }
    void onProximityActive(bool active) override {
        // The mature owner invokes this listener on its same real OS thread.
        callback(context, active);
    }
};
struct NativeSensorService {
    android::sp<android::SensorService> service;
    android::sp<ProximityActiveListener> proximity;
    NativeSensorService(void* context, void (*callback)(void*, bool), void (*release)(void*))
          : proximity(new ProximityActiveListener(context, callback, release)) {
        if (android::base::GetBoolProperty("system_init.startsensorservice", true)) {
            android::sp<android::IServiceManager> manager(android::defaultServiceManager());
            service = new android::SensorService();
            // The original ignores addService's status. Do not introduce a readiness default,
            // a second service name, isolated access, or a separate sensorservice process.
            manager->addService(android::String16(android::SensorService::getServiceName()),
                    service, false, android::IServiceManager::DUMP_FLAG_PRIORITY_CRITICAL);
        }
    }
};
}

extern "C" void* native_sensor_service_start(void* context, void (*callback)(void*, bool),
                                             void (*release)(void*)) {
    return new NativeSensorService(context, callback, release);
}
extern "C" void native_sensor_service_release(void* handle) {
    delete static_cast<NativeSensorService*>(handle);
}

// ABI-INTEROP: android::SensorService::addProximityActiveListener
extern "C" void native_sensor_service_register_proximity(void* handle) {
    auto* owner = static_cast<NativeSensorService*>(handle);
    if (owner->service == nullptr) {
        ALOGD("Dropping registerProximityActiveListener, sensor service not available.");
        return;
    }
    owner->service->addProximityActiveListener(owner->proximity);
}
// ABI-INTEROP: android::SensorService::removeProximityActiveListener
extern "C" void native_sensor_service_unregister_proximity(void* handle) {
    auto* owner = static_cast<NativeSensorService*>(handle);
    if (owner->service == nullptr) {
        ALOGD("Dropping unregisterProximityActiveListener, sensor service not available.");
        return;
    }
    owner->service->removeProximityActiveListener(owner->proximity);
}

// This constructor's one balanced TimingsTraceAndSlog.newAsyncLog scope. No shared trace
// registry or extra execution context: use the same platform atrace/log/clock backends.
extern "C" int64_t native_sensor_service_trace_begin() {
    __android_log_buf_write(LOG_ID_SYSTEM, ANDROID_LOG_DEBUG, "SystemServerTimingAsync",
            "StartNativeSensorService");
    atrace_begin(ATRACE_TAG_SYSTEM_SERVER, "StartNativeSensorService");
    return android::elapsedRealtime();
}
extern "C" void native_sensor_service_trace_end(int64_t start) {
    atrace_end(ATRACE_TAG_SYSTEM_SERVER);
    if (android::base::GetProperty("ro.build.type", "") != "user") {
        __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_VERBOSE, "SystemServerTimingAsync",
                "StartNativeSensorService took to complete: %" PRId64 "ms",
                android::elapsedRealtime() - start);
    }
}
