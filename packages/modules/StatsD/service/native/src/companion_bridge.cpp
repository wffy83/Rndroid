// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android/binder_ibinder.h>
#include <android/binder_parcel.h>
#include <android/binder_status.h>

#include <cstddef>
#include <cstdint>
#include <limits>
#include <string>

namespace {

constexpr uint32_t kUpdatePropertiesTransaction =
        FIRST_CALL_TRANSACTION + 26;

struct NativeStatsdPropertyView {
    const uint8_t* property;
    size_t property_length;
    const uint8_t* value;
    size_t value_length;
    bool value_present;
};

binder_status_t WriteUtf8(AParcel* parcel, const uint8_t* bytes, size_t length) {
    if ((bytes == nullptr && length != 0) ||
        length > static_cast<size_t>(std::numeric_limits<int32_t>::max())) {
        return STATUS_BAD_VALUE;
    }
    std::string value;
    if (length != 0) {
        value.assign(reinterpret_cast<const char*>(bytes), length);
    }
    return AParcel_writeString(parcel, value.c_str(), static_cast<int32_t>(value.size()));
}

binder_status_t WriteProperty(AParcel* parcel, const NativeStatsdPropertyView& property) {
    const int32_t start = AParcel_getDataPosition(parcel);
    binder_status_t status = AParcel_writeInt32(parcel, 0);
    if (status == STATUS_OK) {
        status = WriteUtf8(parcel, property.property, property.property_length);
    }
    if (status == STATUS_OK) {
        status = property.value_present
                ? WriteUtf8(parcel, property.value, property.value_length)
                : AParcel_writeString(parcel, nullptr, -1);
    }
    if (status != STATUS_OK) {
        return status;
    }
    const int32_t end = AParcel_getDataPosition(parcel);
    if (end < start) {
        return STATUS_BAD_VALUE;
    }
    status = AParcel_setDataPosition(parcel, start);
    if (status == STATUS_OK) {
        status = AParcel_writeInt32(parcel, end - start);
    }
    const binder_status_t restore = AParcel_setDataPosition(parcel, end);
    if (status == STATUS_OK) {
        status = restore;
    }
    return status;
}

}  // namespace

// Sends the exact Java-generated oneway IStatsd.updateProperties wire, including a nullable
// legacy String that the current non-null NDK receiver rejects during parcelable decoding.
extern "C" int32_t native_statsd_update_properties(
        AIBinder* raw_binder, const NativeStatsdPropertyView* properties, size_t count) {
    if (raw_binder == nullptr || (properties == nullptr && count != 0) ||
        count > static_cast<size_t>(std::numeric_limits<int32_t>::max())) {
        return STATUS_BAD_VALUE;
    }
    AParcel* data = nullptr;
    binder_status_t status = AIBinder_prepareTransaction(raw_binder, &data);
    if (status == STATUS_OK) {
        status = AParcel_writeInt32(data, static_cast<int32_t>(count));
    }
    for (size_t index = 0; status == STATUS_OK && index < count; ++index) {
        // Java Parcel.writeTypedArray and NDK AParcel_writeParcelableArray both prefix every
        // required parcelable element with the non-null marker before its stable size header.
        status = AParcel_writeInt32(data, 1);
        if (status == STATUS_OK) {
            status = WriteProperty(data, properties[index]);
        }
    }
    if (status != STATUS_OK) {
        AParcel_delete(data);
        return status;
    }
    AParcel* reply = nullptr;
    const binder_status_t transaction = AIBinder_transact(
            raw_binder, kUpdatePropertiesTransaction, &data, &reply, FLAG_ONEWAY);
    AParcel_delete(reply);
    // The unversioned Java Proxy treats transact(false) as a no-op when no default implementation
    // is installed. Other driver failures are RemoteException and remain visible to the caller.
    return transaction == STATUS_UNKNOWN_TRANSACTION ? STATUS_OK : transaction;
}
