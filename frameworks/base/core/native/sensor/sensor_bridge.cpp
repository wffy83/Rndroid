// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// SystemSensorManager.nativeCreate/nativeGetSensorAtIndex, without JNI metadata caches.
#include <sensor/Sensor.h>
#include <sensor/SensorManager.h>
#include <utils/String16.h>
#include <cstddef>
#include <cstdint>
#include <cstring>

namespace {
struct Bytes { const uint8_t* data; size_t size; };
Bytes bytes(const android::String8& value) {
    // NewStringUTF consumes the NUL-terminated string, not bytes past its first NUL.
    return {reinterpret_cast<const uint8_t*>(value.c_str()), strlen(value.c_str())};
}
struct SensorFields {
    Bytes name, vendor, requiredPermission, stringType;
    int32_t version, handle, type;
    float maxRange, resolution, power;
    int32_t minDelay;
    uint32_t fifoReservedEventCount, fifoMaxEventCount;
    int32_t maxDelay;
    uint32_t flags;
    int32_t id;
    uint8_t uuid[16];
};
}

extern "C" void* native_system_sensor_manager_create(const char* opPackageName) {
    return &android::SensorManager::getInstanceForPackage(android::String16(opPackageName));
}

extern "C" bool native_system_sensor_manager_at(void* manager, int32_t index,
        void* context, void (*receive)(void*, const SensorFields*)) {
    const android::Sensor* const* sensors;
    const ssize_t count = static_cast<android::SensorManager*>(manager)->getSensorList(&sensors);
    // The original JNI returns false for negative native status as well as end-of-list.
    if (static_cast<ssize_t>(index) >= count) return false;
    const auto& sensor = *sensors[index];
    SensorFields fields {
        bytes(sensor.getName()), bytes(sensor.getVendor()),
        bytes(sensor.getRequiredPermission()), bytes(sensor.getStringType()),
        sensor.getVersion(), sensor.getHandle(), sensor.getType(),
        sensor.getMaxValue(), sensor.getResolution(), sensor.getPowerUsage(),
        sensor.getMinDelay(), sensor.getFifoReservedEventCount(), sensor.getFifoMaxEventCount(),
        sensor.getMaxDelay(), sensor.getFlags(), sensor.getId(), {},
    };
    memcpy(fields.uuid, sensor.getUuid().b, sizeof(fields.uuid));
    // Borrowed strings and the record are consumed synchronously; no C++ layouts cross ABI.
    receive(context, &fields);
    return true;
}

// No destroy: Java's mNativeInstance does not own the package-cached libsensor manager.
