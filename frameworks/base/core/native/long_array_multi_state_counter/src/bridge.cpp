// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// The original JNI language boundary; algorithm and state stay in libbattery.
#include <LongArrayMultiStateCounter.h>
#include <android/binder_parcel.h>
#include <android/binder_parcel_utils.h>
#include <log/log.h>
#include <algorithm>
#include <cstdint>
#include <memory>
#include <new>
#include <vector>
using Counter = android::battery::LongArrayMultiStateCounter;
// ABI-INTEROP: native_init
extern "C" void* native_long_array_counter_new(uint16_t states, size_t length) {
    return new (std::nothrow) Counter(states, std::vector<uint64_t>(length));
}
// ABI-INTEROP: native_dispose
extern "C" void native_long_array_counter_delete(void* pointer) {
    delete static_cast<Counter*>(pointer);
}
// ABI-INTEROP: native_setEnabled
extern "C" void native_long_array_counter_enabled(void* pointer, bool enabled, int64_t time) {
    static_cast<Counter*>(pointer)->setEnabled(enabled, time);
}
// ABI-INTEROP: native_setState
extern "C" void native_long_array_counter_state(void* pointer, uint16_t state, int64_t time) {
    static_cast<Counter*>(pointer)->setState(state, time);
}
// ABI-INTEROP: native_reset
extern "C" void native_long_array_counter_reset(void* pointer) {
    static_cast<Counter*>(pointer)->reset();
}
// ABI-INTEROP: native_updateValues
extern "C" void native_long_array_counter_update(void* pointer, const uint64_t* values,
        size_t size, int64_t time) {
    std::vector<uint64_t> value;
    if (size) value.assign(values, values + size);
    static_cast<Counter*>(pointer)->updateValue(value, time);
}
// ABI-INTEROP: addCpuTimeInFreqDelta
extern "C" void native_long_array_counter_update_copy(void* pointer, const uint64_t* values,
        size_t size, int64_t time, void* context, void (*receive)(void*, const uint64_t*, size_t)) {
    std::vector<uint64_t> value;
    if (size) value.assign(values, values + size);
    const auto& delta = static_cast<Counter*>(pointer)->updateValue(value, time);
    receive(context, delta.data(), delta.size());
}
// ABI-INTEROP: native_addCounts
extern "C" void native_long_array_counter_add(void* pointer, const uint64_t* values, size_t size) {
    std::vector<uint64_t> value;
    if (size) value.assign(values, values + size);
    static_cast<Counter*>(pointer)->addValue(value);
}
// ABI-INTEROP: native_getCounts
extern "C" void native_long_array_counter_counts(void* pointer, uint16_t state, uint64_t* values) {
    const auto& value = static_cast<Counter*>(pointer)->getCount(state);
    if (!value.empty()) std::copy(value.begin(), value.end(), values);
}
// ABI-INTEROP: native_initFromParcel
extern "C" void native_long_array_counter_restore(void* pointer, uint16_t state,
        const uint64_t* values, size_t size) {
    std::vector<uint64_t> value;
    if (size) value.assign(values, values + size);
    static_cast<Counter*>(pointer)->setValue(state, value);
}
// ABI-INTEROP: native_toString
extern "C" void native_long_array_counter_string(void* pointer, void* context,
        void (*receive)(void*, const char*, size_t)) {
    const auto text = static_cast<Counter*>(pointer)->toString();
    receive(context, text.data(), text.size());
}
// ABI-INTEROP: native_writeToParcel
extern "C" int32_t native_long_array_counter_write(void* pointer, AParcel* parcel) {
    auto* counter = static_cast<Counter*>(pointer);
    const uint16_t states = counter->getStateCount();
    binder_status_t status = AParcel_writeInt32(parcel, states);
    if (status == STATUS_OK) status = AParcel_writeInt32(parcel, counter->getCount(0).size());
    for (uint16_t state = 0; status == STATUS_OK && state < states; ++state) {
        status = ndk::AParcel_writeVector(parcel, counter->getCount(state));
    }
    if (status != STATUS_OK) ALOGE("Could not write LongArrayMultiStateCounter to Parcel, status = %d", status);
    return status;
}
// ABI-INTEROP: native_initFromParcel
extern "C" void* native_long_array_counter_read(const AParcel* parcel, int32_t* state_count,
        int32_t* array_length, int32_t* status_out) {
    binder_status_t status = AParcel_readInt32(parcel, state_count);
    if (status == STATUS_OK) status = AParcel_readInt32(parcel, array_length);
    // Malformed dimensions cannot be used to index C++ State[] or loop a uint16_t forever.
    // No valid original counter has these dimensions. Keep the original RuntimeException.
    if (status == STATUS_OK && (*state_count <= 0 || *state_count > UINT16_MAX || *array_length < 0)) {
        status = STATUS_BAD_VALUE;
    }
    std::unique_ptr<Counter> counter;
    if (status == STATUS_OK) {
        counter.reset(new (std::nothrow) Counter(*state_count, std::vector<uint64_t>(*array_length)));
        if (!counter) status = STATUS_NO_MEMORY;
    }
    std::vector<uint64_t> value;
    if (status == STATUS_OK) value.reserve(*array_length);
    for (int32_t state = 0; status == STATUS_OK && state < *state_count; ++state) {
        status = ndk::AParcel_readVector(parcel, &value);
        if (status == STATUS_OK && value.size() != static_cast<size_t>(*array_length)) status = STATUS_BAD_VALUE;
        if (status == STATUS_OK) counter->setValue(state, value);
    }
    *status_out = status;
    if (status != STATUS_OK) {
        ALOGE("Could not read LongArrayMultiStateCounter from Parcel, status = %d", status);
        return nullptr;
    }
    return counter.release();
}
