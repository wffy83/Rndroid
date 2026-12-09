// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original SensorManager JNI Receiver, using the same libsensor queue/libutils Looper and
// shared MessageQueue failure owner. Only the JNI object/array carrier is replaced.
#include <sensor/SensorEventQueue.h>
#include <sensor/SensorManager.h>
#include <android/sensor.h>
#include <hardware/sensors.h>
#include <native_handler/runtime.h>
#include <utils/Looper.h>
#include <utils/String8.h>
#include <utils/String16.h>
#include <log/log.h>
#include <cstdint>
#include <cstring>
#include <utility>

namespace {
struct Event {
    int32_t kind, handle, accuracy, type, serial;
    int64_t timestamp;
    float values[16];
    int32_t integers[16];
};
struct Callbacks {
    void* (*begin)(void*);
    void (*end)(void*);
    void* (*event)(void*, const Event*);
    void (*release)(void*);
};
const int kQueueReference = 0;

class Receiver final : public android::LooperCallback {
public:
    Receiver(android::sp<android::SensorEventQueue> queue, android::sp<android::Looper> looper,
            const void* runtimeQueue, void* context, Callbacks callbacks)
          : mQueue(std::move(queue)), mLooper(std::move(looper)), mRuntimeQueue(runtimeQueue),
            mContext(context), mCallbacks(callbacks) {
        native_handler_runtime_queue_retain(mRuntimeQueue);
    }
    ~Receiver() override {
        mCallbacks.release(mContext);
        native_handler_runtime_queue_release(mRuntimeQueue);
    }
    android::sp<android::SensorEventQueue> queue() const { return mQueue; }
    void destroy() { mLooper->removeFd(mQueue->getFd()); }
private:
    void onFirstRef() override {
        LooperCallback::onFirstRef();
        mLooper->addFd(mQueue->getFd(), 0, ALOOPER_EVENT_INPUT, this, mQueue.get());
    }
    int handleEvent(int, int, void* data) override {
        android::sp<android::SensorEventQueue> queue(static_cast<android::SensorEventQueue*>(data));
        // Retain the referent for the ENTIRE read loop, including reentrant unregistration.
        struct Lease {
            void* value;
            void (*end)(void*);
            ~Lease() { if (value) end(value); }
        } lease {mCallbacks.begin(mContext), mCallbacks.end};
        ASensorEvent buffer[16];
        ssize_t count;
        while ((count = queue->read(buffer, 16)) > 0) {
            for (ssize_t i = 0; i < count; ++i) {
                const auto& input = buffer[i];
                if (input.type == SENSOR_TYPE_STEP_COUNTER) {
                    mFloatScratch[0] = float(input.u64.step_counter);
                } else if (input.type == SENSOR_TYPE_DYNAMIC_SENSOR_META) {
                    mFloatScratch[0] = input.dynamic_sensor_meta.connected ? 1.f : 0.f;
                    mFloatScratch[1] = float(input.dynamic_sensor_meta.handle);
                } else if (input.type == SENSOR_TYPE_ADDITIONAL_INFO) {
                    memcpy(mFloatScratch, input.additional_info.data_float, 14 * sizeof(float));
                    memcpy(mIntScratch, input.additional_info.data_int32, 14 * sizeof(int32_t));
                } else {
                    memcpy(mFloatScratch, input.data, sizeof(mFloatScratch));
                }
                Event event {};
                event.handle = input.sensor;
                event.timestamp = input.timestamp;
                memcpy(event.values, mFloatScratch, sizeof(mFloatScratch));
                memcpy(event.integers, mIntScratch, sizeof(mIntScratch));
                if (input.type == SENSOR_TYPE_META_DATA) {
                    event.kind = 1;
                    event.handle = input.meta_data.sensor;
                } else if (input.type == SENSOR_TYPE_ADDITIONAL_INFO) {
                    event.kind = 2;
                    event.type = input.additional_info.type;
                    event.serial = input.additional_info.serial;
                } else {
                    switch (input.type) {
                        case SENSOR_TYPE_ORIENTATION: case SENSOR_TYPE_MAGNETIC_FIELD:
                        case SENSOR_TYPE_ACCELEROMETER: case SENSOR_TYPE_GYROSCOPE:
                        case SENSOR_TYPE_GRAVITY: case SENSOR_TYPE_LINEAR_ACCELERATION:
                            event.accuracy = input.vector.status; break;
                        case SENSOR_TYPE_HEART_RATE:
                            event.accuracy = input.heart_rate.status; break;
                        default: event.accuracy = SENSOR_STATUS_ACCURACY_HIGH; break;
                    }
                }
                if (lease.value) {
                    if (void* failure = mCallbacks.event(lease.value, &event)) {
                        // Ack the whole read batch even when one callback fails, as in JNI.
                        queue->sendAck(buffer, count);
                        ALOGE("Exception dispatching input event.");
                        native_handler_runtime_raise_native_callback_failure(mRuntimeQueue,
                                failure, "SensorEventQueue.dispatchSensorEvent");
                        return 1;
                    }
                }
            }
            queue->sendAck(buffer, count);
        }
        // The original keeps the registration on EAGAIN and on other read errors.
        return 1;
    }
    android::sp<android::SensorEventQueue> mQueue;
    android::sp<android::Looper> mLooper;
    const void* mRuntimeQueue;
    void* mContext;
    Callbacks mCallbacks;
    float mFloatScratch[16] {};
    int32_t mIntScratch[16] {};
};
}

// Context is consumed on every result. runtimeQueue is borrowed; Receiver retains it.
extern "C" void* native_system_sensor_queue_create(void* manager, const void* runtimeQueue,
        const char* client, const char* attribution, void* context, const Callbacks* callbacks,
        int32_t* error) {
    auto queue = static_cast<android::SensorManager*>(manager)->createEventQueue(
            android::String8(client), 0, android::String16(attribution ? attribution : ""));
    if (!queue) { callbacks->release(context); *error = 1; return nullptr; }
    void* rawLooper = native_handler_runtime_acquire_platform_looper(runtimeQueue);
    if (!rawLooper) { callbacks->release(context); *error = 2; return nullptr; }
    android::sp<android::Looper> looper(static_cast<android::Looper*>(rawLooper));
    native_handler_runtime_release_platform_looper(rawLooper);
    android::sp<Receiver> receiver(new Receiver(queue, looper, runtimeQueue, context, *callbacks));
    receiver->incStrong(&kQueueReference);
    *error = 0;
    return receiver.get();
}
extern "C" int32_t native_system_sensor_queue_enable(void* handle, int32_t sensor,
        int32_t delay, int32_t latency) {
    android::sp<Receiver> receiver(static_cast<Receiver*>(handle));
    return receiver->queue()->enableSensor(sensor, delay, latency, 0);
}
extern "C" int32_t native_system_sensor_queue_disable(void* handle, int32_t sensor) {
    android::sp<Receiver> receiver(static_cast<Receiver*>(handle));
    return receiver->queue()->disableSensor(sensor);
}
extern "C" void native_system_sensor_queue_destroy(void* handle) {
    android::sp<Receiver> receiver(static_cast<Receiver*>(handle));
    receiver->destroy();
    receiver->decStrong(&kQueueReference);
}
