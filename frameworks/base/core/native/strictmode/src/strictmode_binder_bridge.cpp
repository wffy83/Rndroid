// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Native StrictMode's narrow bridge to libbinder's transaction boundary and real Parcel.
//
// IPCThreadState owns callback ordering and Parcel owns its cursor. Rust owns policy, nested
// transaction scopes, violations, and penalties. All Parcel helpers below operate directly on the
// pointer supplied by libbinder; no secondary Parcel or side channel is involved.

#include <climits>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <new>
#include <optional>
#include <string>
#include <vector>
#include <unwindstack/MapInfo.h>
#include <unwindstack/Regs.h>
#include <unwindstack/Unwinder.h>

// Immutable capture-view formatting remains at libunwindstack; do not recapture the reporter's
// stack or fabricate symbol names from addresses at this later logging site.
struct NativeStrictModeFrameView {
    uint64_t relative_pc;
    uint64_t function_offset;
    const uint8_t* map_name;
    size_t map_name_length;
    uint8_t map_name_present;
    const uint8_t* function_name;
    size_t function_name_length;
    uint8_t function_name_present;
};

extern "C" void native_strictmode_format_frame(
        size_t index, const NativeStrictModeFrameView* view, uint32_t arch, void* context,
        void (*receive)(void*, const uint8_t*, size_t)) {
    unwindstack::FrameData frame{};
    frame.num = index;
    frame.rel_pc = view->relative_pc;
    frame.function_offset = view->function_offset;
    if (view->map_name_present) {
        const std::string name(reinterpret_cast<const char*>(view->map_name), view->map_name_length);
        frame.map_info = unwindstack::MapInfo::Create(0, 0, 0, 0,
                name.empty() ? "<anonymous>" : name);
    }
    if (view->function_name_present) {
        frame.function_name = std::string(reinterpret_cast<const char*>(view->function_name),
                view->function_name_length);
    }
    // Capture's narrow DTO contains no map start, ELF offset or build-id. Do not invent an
    // anonymous start address or perform live map lookups. Remote values retain
    // their producer's ISA; zero selects the original local formatter.
    const std::string text = unwindstack::Unwinder::FormatFrame(
            arch == 0 ? unwindstack::Regs::CurrentArch() : static_cast<unwindstack::ArchEnum>(arch),
            frame, false);
    receive(context, reinterpret_cast<const uint8_t*>(text.data()), text.size());
}

#ifdef __ANDROID__
#include <binder/IPCThreadState.h>
#include <binder/Parcel.h>
#include <utils/Errors.h>
#else
namespace {
thread_local int32_t gStrictModePolicy = 0;
} // namespace
#endif

struct NativeStrictModeOwnedBytes {
    uint8_t* data;
    size_t length;
    uint8_t present;
};


extern "C" void native_strictmode_callback_transaction_start();
extern "C" void native_strictmode_callback_policy_change(int32_t policy);
extern "C" void native_strictmode_callback_transaction_end();
extern "C" uint8_t native_strictmode_callback_has_gathered_violations();
extern "C" int32_t native_strictmode_callback_write_gathered_violations(void* parcel);
extern "C" int32_t native_strictmode_callback_read_and_handle_violations(const void* parcel,
                                                                         size_t header_end);
extern "C" void native_strictmode_callback_clear_gathered_violations();

#ifdef __ANDROID__
namespace {


void onTransactionStart() {
    native_strictmode_callback_transaction_start();
}

void onPolicyChange(int32_t policy) {
    native_strictmode_callback_policy_change(policy);
}

void onTransactionEnd() {
    native_strictmode_callback_transaction_end();
}

bool hasGatheredViolations() {
    return native_strictmode_callback_has_gathered_violations() != 0;
}

android::status_t writeGatheredViolations(android::Parcel* reply) {
    return native_strictmode_callback_write_gathered_violations(reply);
}

android::status_t readAndHandleBinderCallViolations(const android::Parcel* reply,
                                                    size_t header_end) {
    return native_strictmode_callback_read_and_handle_violations(reply, header_end);
}

void clearGatheredViolations() {
    native_strictmode_callback_clear_gathered_violations();
}

const android::IPCThreadState::StrictModeCallbacks kStrictModeCallbacks = {
        .onTransactionStart = onTransactionStart,
        .onPolicyChange = onPolicyChange,
        .onTransactionEnd = onTransactionEnd,
        .hasGatheredViolations = hasGatheredViolations,
        .writeGatheredViolations = writeGatheredViolations,
        .readAndHandleBinderCallViolations = readAndHandleBinderCallViolations,
        .clearGatheredViolations = clearGatheredViolations,
};

bool canRead(const android::Parcel* parcel, size_t header_end, size_t byte_count) {
    const size_t position = parcel->dataPosition();
    return position <= header_end && byte_count <= header_end - position;
}

size_t paddedSize(size_t size) {
    if (size > std::numeric_limits<size_t>::max() - 3) return 0;
    return (size + 3) & ~static_cast<size_t>(3);
}

android::status_t copyBytes(const uint8_t* data, size_t length, bool present,
                            NativeStrictModeOwnedBytes* result) {
    if (result == nullptr || (present && length != 0 && data == nullptr)) {
        return android::BAD_VALUE;
    }
    *result = {};
    if (!present) return android::OK;
    result->present = 1;
    result->length = length;
    if (length == 0) return android::OK;
    result->data = static_cast<uint8_t*>(std::malloc(length));
    if (result->data == nullptr) {
        *result = {};
        return android::NO_MEMORY;
    }
    std::memcpy(result->data, data, length);
    return android::OK;
}

} // namespace
#endif

extern "C" int32_t native_strictmode_register_binder_callbacks() {
#ifdef __ANDROID__
    return android::IPCThreadState::registerStrictModeCallbacks(&kStrictModeCallbacks);
#else
    return 0;
#endif
}

extern "C" void native_strictmode_set_binder_policy(int32_t policy) {
#ifdef __ANDROID__
    android::IPCThreadState::self()->setStrictModePolicy(policy);
#else
    gStrictModePolicy = policy;
#endif
}


extern "C" void native_strictmode_free_bytes(uint8_t* data) {
    std::free(data);
}

extern "C" int32_t native_strictmode_parcel_write_i32(void* parcel, int32_t value) {
#ifdef __ANDROID__
    if (parcel == nullptr) return android::BAD_VALUE;
    return static_cast<android::Parcel*>(parcel)->writeInt32(value);
#else
    (void)parcel;
    (void)value;
    return -38;
#endif
}

extern "C" int32_t native_strictmode_parcel_write_i64(void* parcel, int64_t value) {
#ifdef __ANDROID__
    if (parcel == nullptr) return android::BAD_VALUE;
    return static_cast<android::Parcel*>(parcel)->writeInt64(value);
#else
    (void)parcel;
    (void)value;
    return -38;
#endif
}

extern "C" int32_t native_strictmode_parcel_write_optional_bytes(void* parcel, const uint8_t* data,
                                                                 size_t length, uint8_t present) {
#ifdef __ANDROID__
    if (parcel == nullptr || length > INT32_MAX ||
        (present != 0 && length != 0 && data == nullptr)) {
        return android::BAD_VALUE;
    }
    auto* reply = static_cast<android::Parcel*>(parcel);
    if (present == 0) return reply->writeInt32(-1);
    android::status_t status = reply->writeInt32(static_cast<int32_t>(length));
    if (status != android::OK || length == 0) return status;
    return reply->write(data, length);
#else
    (void)parcel;
    (void)data;
    (void)length;
    (void)present;
    return -38;
#endif
}

extern "C" size_t native_strictmode_parcel_data_position(const void* parcel) {
#ifdef __ANDROID__
    return parcel == nullptr ? std::numeric_limits<size_t>::max()
                             : static_cast<const android::Parcel*>(parcel)->dataPosition();
#else
    (void)parcel;
    return std::numeric_limits<size_t>::max();
#endif
}

extern "C" int32_t native_strictmode_parcel_read_i32(const void* parcel, size_t header_end,
                                                     int32_t* value) {
#ifdef __ANDROID__
    if (parcel == nullptr || value == nullptr) return android::BAD_VALUE;
    const auto* reply = static_cast<const android::Parcel*>(parcel);
    if (!canRead(reply, header_end, sizeof(*value))) return android::BAD_VALUE;
    return reply->readInt32(value);
#else
    (void)parcel;
    (void)header_end;
    (void)value;
    return -38;
#endif
}

extern "C" int32_t native_strictmode_parcel_read_i64(const void* parcel, size_t header_end,
                                                     int64_t* value) {
#ifdef __ANDROID__
    if (parcel == nullptr || value == nullptr) return android::BAD_VALUE;
    const auto* reply = static_cast<const android::Parcel*>(parcel);
    if (!canRead(reply, header_end, sizeof(*value))) return android::BAD_VALUE;
    return reply->readInt64(value);
#else
    (void)parcel;
    (void)header_end;
    (void)value;
    return -38;
#endif
}

extern "C" int32_t native_strictmode_parcel_read_optional_bytes(
        const void* parcel, size_t header_end, NativeStrictModeOwnedBytes* result) {
#ifdef __ANDROID__
    if (parcel == nullptr || result == nullptr) return android::BAD_VALUE;
    *result = {};
    const auto* reply = static_cast<const android::Parcel*>(parcel);
    if (!canRead(reply, header_end, sizeof(int32_t))) return android::BAD_VALUE;

    int32_t length = 0;
    android::status_t status = reply->readInt32(&length);
    if (status != android::OK || length < -1) return android::BAD_VALUE;
    if (length == -1) return android::OK;
    const size_t byte_count = static_cast<size_t>(length);
    const size_t padded = paddedSize(byte_count);
    if ((byte_count != 0 && padded == 0) || !canRead(reply, header_end, padded)) {
        return android::BAD_VALUE;
    }
    std::vector<uint8_t> value(byte_count);
    if (byte_count != 0) status = reply->read(value.data(), value.size());
    if (status != android::OK || reply->dataPosition() > header_end) return android::BAD_VALUE;
    return copyBytes(value.data(), value.size(), true, result);
#else
    (void)parcel;
    (void)header_end;
    (void)result;
    return -38;
#endif
}
