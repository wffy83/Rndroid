// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// Original com_android_internal_os_LongMultiStateCounter.cpp language boundary.
#include <MultiStateCounter.h>
#include <android/binder_parcel.h>
#include <log/log.h>
#include <cstdint>
#include <memory>
#include <new>
#include <string>

namespace android::battery {
using LongCounter = MultiStateCounter<int64_t>;
template <>
bool LongCounter::delta(const int64_t& previous, const int64_t& current, int64_t* out) const {
    *out = current - previous;
    return *out >= 0;
}
template <>
void LongCounter::add(int64_t* value, const int64_t& increment,
        uint64_t numerator, uint64_t denominator) const {
    if (numerator != denominator) {
        *value += increment * numerator / denominator;
    } else {
        *value += increment;
    }
}
template <>
std::string LongCounter::valueToString(const int64_t& value) const { return std::to_string(value); }
} // namespace android::battery
using Counter = android::battery::LongCounter;
// Preserve the original JNI jlong -> native time_t conversion on each Android ABI.
// ABI-INTEROP: native_init
extern "C" void* native_long_counter_new(uint16_t states) {
    return new (std::nothrow) Counter(states, 0);
}
// ABI-INTEROP: native_dispose
extern "C" void native_long_counter_delete(void* pointer) { delete static_cast<Counter*>(pointer); }
// ABI-INTEROP: native_setEnabled
extern "C" void native_long_counter_enabled(void* pointer, bool enabled, int64_t time) {
    static_cast<Counter*>(pointer)->setEnabled(enabled, time);
}
// ABI-INTEROP: native_setState
extern "C" void native_long_counter_state(void* pointer, uint16_t state, int64_t time) {
    static_cast<Counter*>(pointer)->setState(state, time);
}
// ABI-INTEROP: native_updateValue
extern "C" int64_t native_long_counter_update(void* pointer, int64_t value, int64_t time) {
    return static_cast<Counter*>(pointer)->updateValue(value, time);
}
// ABI-INTEROP: native_incrementValue
extern "C" void native_long_counter_increment(void* pointer, int64_t count, int64_t time) {
    static_cast<Counter*>(pointer)->incrementValue(count, time);
}
// ABI-INTEROP: native_addCount
extern "C" void native_long_counter_add(void* pointer, int64_t count) {
    static_cast<Counter*>(pointer)->addValue(count);
}
// ABI-INTEROP: native_reset
extern "C" void native_long_counter_reset(void* pointer) { static_cast<Counter*>(pointer)->reset(); }
// ABI-INTEROP: native_getCount
extern "C" int64_t native_long_counter_count(void* pointer, uint16_t state) {
    return static_cast<Counter*>(pointer)->getCount(state);
}
// ABI-INTEROP: native_initFromParcel
extern "C" void native_long_counter_restore(void* pointer, uint16_t state, int64_t value) {
    static_cast<Counter*>(pointer)->setValue(state, value);
}
// ABI-INTEROP: native_toString
extern "C" void native_long_counter_string(void* pointer, void* context,
        void (*receive)(void*, const char*, size_t)) {
    const auto text = static_cast<Counter*>(pointer)->toString();
    receive(context, text.data(), text.size());
}
// ABI-INTEROP: native_writeToParcel
extern "C" int32_t native_long_counter_write(void* pointer, AParcel* parcel) {
    auto* counter = static_cast<Counter*>(pointer);
    const uint16_t states = counter->getStateCount();
    binder_status_t status = AParcel_writeInt32(parcel, states);
    for (uint16_t state = 0; status == STATUS_OK && state < states; ++state) {
        status = AParcel_writeInt64(parcel, counter->getCount(state));
    }
    if (status != STATUS_OK) ALOGE("Could not write LongMultiStateCounter to Parcel, status = %d", status);
    return status;
}
// ABI-INTEROP: native_initFromParcel
extern "C" void* native_long_counter_read(const AParcel* parcel, int32_t* states, int32_t* status_out) {
    binder_status_t status = AParcel_readInt32(parcel, states);
    // Original JNI narrowed int32_t to uint16_t but then iterated the unbounded int32_t;
    // reject malformed dimensions before out-of-range indexing or a wrapping state loop.
    if (status == STATUS_OK && (*states < 0 || *states > UINT16_MAX)) status = STATUS_BAD_VALUE;
    std::unique_ptr<Counter> counter;
    if (status == STATUS_OK) {
        counter.reset(new (std::nothrow) Counter(*states, 0));
        if (!counter) status = STATUS_NO_MEMORY;
    }
    for (int32_t state = 0; status == STATUS_OK && state < *states; ++state) {
        int64_t value;
        status = AParcel_readInt64(parcel, &value);
        if (status == STATUS_OK) counter->setValue(state, value);
    }
    *status_out = status;
    if (status != STATUS_OK) {
        ALOGE("Could not read LongMultiStateCounter from Parcel, status = %d", status);
        return nullptr;
    }
    return counter.release();
}
