// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original Parcel mechanics for SyncStorageEngine's legacy persistence migration.
#include <binder/Parcel.h>
#include <utils/String16.h>
#include <cstdint>
#include <new>

extern "C" {
void* native_sync_legacy_parcel_create(const uint8_t* data, size_t size, int32_t* status) {
    auto* parcel = new (std::nothrow) android::Parcel;
    if (!parcel) { *status = android::NO_MEMORY; return nullptr; }
    *status = parcel->setData(data, size);
    if (*status != android::OK) { delete parcel; return nullptr; }
    parcel->setDataPosition(0);
    return parcel;
}
void native_sync_legacy_parcel_release(void* parcel) {
    delete static_cast<android::Parcel*>(parcel);
}
int32_t native_sync_legacy_parcel_int(void* parcel) {
    // Java's nativeReadInt uses the value overload, including zero on a short buffer.
    return static_cast<android::Parcel*>(parcel)->readInt32();
}
int64_t native_sync_legacy_parcel_long(void* parcel) {
    return static_cast<android::Parcel*>(parcel)->readInt64();
}
void native_sync_legacy_parcel_string(void* parcel, void* context,
        void (*receive)(void*, const uint16_t*, size_t)) {
    size_t length = 0;
    const char16_t* value = static_cast<android::Parcel*>(parcel)->readString16Inplace(&length);
    receive(context, reinterpret_cast<const uint16_t*>(value), length);
}
}
