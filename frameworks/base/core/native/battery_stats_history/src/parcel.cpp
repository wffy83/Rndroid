// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <binder/Parcel.h>
#include <new>

using android::Parcel;

extern "C" Parcel* native_battery_history_parcel_new() {
    return new (std::nothrow) Parcel();
}
extern "C" void native_battery_history_parcel_delete(Parcel* p) { delete p; }
extern "C" const uint8_t* native_battery_history_parcel_data(const Parcel* p) {
    return p->data();
}
extern "C" size_t native_battery_history_parcel_size(const Parcel* p) {
    return p->dataSize();
}
extern "C" size_t native_battery_history_parcel_position(const Parcel* p) {
    return p->dataPosition();
}
extern "C" int32_t native_battery_history_parcel_resize(Parcel* p, size_t size) {
    return p->setDataSize(size);
}
extern "C" int32_t native_battery_history_parcel_capacity(Parcel* p, size_t size) {
    return p->setDataCapacity(size);
}
extern "C" void native_battery_history_parcel_seek(Parcel* p, size_t pos) {
    p->setDataPosition(pos);
}
extern "C" int32_t native_battery_history_parcel_set_data(
        Parcel* p, const uint8_t* data, size_t size) {
    return p->setData(data, size);
}
extern "C" int32_t native_battery_history_parcel_append(
        Parcel* p, const Parcel* from, size_t offset, size_t size) {
    return p->appendFrom(from, offset, size);
}
extern "C" int32_t native_battery_history_parcel_i32(Parcel* p, int32_t value) {
    return p->writeInt32(value);
}
extern "C" int32_t native_battery_history_parcel_i64(Parcel* p, int64_t value) {
    return p->writeInt64(value);
}
extern "C" int32_t native_battery_history_parcel_f64(Parcel* p, double value) {
    return p->writeDouble(value);
}
extern "C" int32_t native_battery_history_parcel_string16(
        Parcel* p, const uint16_t* value, size_t length) {
    return p->writeString16(reinterpret_cast<const char16_t*>(value), length);
}
extern "C" int32_t native_battery_history_parcel_read_i32(Parcel* p) {
    // android_os_Parcel_readInt uses the value overload, including its zero-on-short-read
    // policy. Returning the status overload would make History reset on a short version header.
    return p->readInt32();
}
extern "C" int64_t native_battery_history_parcel_read_i64(Parcel* p) {
    return p->readInt64();
}
extern "C" int32_t native_battery_history_parcel_read_string16(
        Parcel* p, void* context,
        int32_t (*copy)(void*, const uint16_t*, size_t)) {
    size_t length = 0;
    const char16_t* value = p->readString16Inplace(&length);
    // A null pointer is the original Parcel.readString null (including malformed input).
    // The caller must distinguish it from an allocated, zero-length String16.
    return copy(context, reinterpret_cast<const uint16_t*>(value), length);
}
