// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// Framework BinderProxy/Parcel primitives. The NDK/HAL transact contract stays unchanged.
#define LOG_TAG "JavaBinder"
#include <cinttypes>
#include <cstdint>
#include <cstring>
#include <memory>
#include <new>
#include <vector>
#if defined(__ANDROID__)
#include <fcntl.h>
#include <unistd.h>
#endif
#include <binder/IPCThreadState.h>
#include <android/binder_libbinder.h>
#include <log/log.h>
#include "ibinder_internal.h"
#include "parcel_internal.h"
#include "status_internal.h"

// ABI-INTEROP: AStatus::get,android::binder::Status::Status
// Copy the mature C++ AStatus value for the existing synchronous API completion.
// The original stays borrowed; a successful result transfers one AStatus to its Rust owner.
extern "C" AStatus* native_framework_binder_status_copy(const AStatus* status) {
    return new (std::nothrow) AStatus(android::binder::Status(status->get()));
}

extern "C" bool native_binder_work_source_propagation_enabled();
extern "C" int32_t native_binder_thread_work_source_uid();
extern "C" size_t native_platform_string_encoded_length(const uint16_t*, size_t);
extern "C" size_t native_platform_string_encode(const uint16_t*, size_t, char*);
extern "C" size_t native_string_utf_length(const char*);
extern "C" size_t native_platform_string_decode(const char*, uint16_t*);
extern "C" void native_framework_binder_proxy_materialize(const void*);
#if defined(__ANDROID__)
// Existing shared CoreOj FileDescriptor fields; no descriptor object is copied here.
extern "C" const void* native_file_descriptor_create(int32_t);
extern "C" int32_t native_file_descriptor_get(const void*);
#endif

namespace {
// Binder.PropagateWorkSourceTransactListener and BinderProxy's request-header update.
// Only the Framework remote-proxy entry owns this scope: a local Binder invocation and
// an NDK/HAL transaction must not acquire Framework outgoing-listener semantics.
class FrameworkProxyWorkSource final {
public:
    FrameworkProxyWorkSource(AIBinder* target, AParcel* request) {
        if (target->getBinder()->remoteBinder() == nullptr ||
                !native_binder_work_source_propagation_enabled()) {
            return;
        }
        const int32_t uid = native_binder_thread_work_source_uid();
        if (uid == -1) return; // UID_NONE leaves the previous Binder state untouched.
        mState = android::IPCThreadState::self();
        const uid_t previous = mState->getCallingWorkSourceUid();
        mToken = mState->setCallingWorkSourceUid(static_cast<uid_t>(uid));
        const uid_t updated = mState->getCallingWorkSourceUid();
        if (previous != updated) {
            // The original Java method ignores false (e.g. a plain Parcel without header).
            (void)request->get()->replaceCallingWorkSourceUid(updated);
        }
    }
    ~FrameworkProxyWorkSource() {
        if (mState != nullptr) mState->restoreCallingWorkSource(mToken);
    }
    FrameworkProxyWorkSource(const FrameworkProxyWorkSource&) = delete;
    FrameworkProxyWorkSource& operator=(const FrameworkProxyWorkSource&) = delete;
private:
    android::IPCThreadState* mState = nullptr;
    int64_t mToken = 0;
};
} // namespace

extern "C" void native_framework_binder_proxy_log_error(int32_t code, int32_t size) {
    // signalExceptionForError uses native ALOGE, not Log.printlns' line-buffered Throwable
    // overload. Both messages are single records, with no appended newline or stack.
    if (code == android::FAILED_TRANSACTION) {
        ALOGE("!!! FAILED BINDER TRANSACTION !!!  (parcel size = %d)", size);
    } else {
        ALOGE("Unknown binder error code. 0x%" PRIx32, static_cast<uint32_t>(code));
    }
}

extern "C" int32_t native_framework_binder_proxy_transact(AIBinder* target, uint32_t code,
        AParcel* request, AParcel** reply, uint32_t flags, bool wantsReply) {
    // Borrow target/request and preserve the original nullable reply argument independently
    // of flags. A requested reply survives EVERY outcome, including transact=false/errors.
    *reply = wantsReply ? new AParcel(target) : nullptr;
    const FrameworkProxyWorkSource workSource(target, request);
    return target->getBinder()->transact(code, *request->get(),
            *reply == nullptr ? nullptr : (*reply)->get(), flags);
}

extern "C" AParcel* native_framework_binder_proxy_prepare(AIBinder* target,
        const uint16_t* descriptor, size_t length) {
    // Parcel.obtain(target) followed by Parcel.writeInterfaceToken. Java does not call
    // getInterfaceDescriptor/NDK associateClass while constructing an AIDL proxy.
    AParcel* parcel = new AParcel(target);
    parcel->get()->markForBinder(target->getBinder());
    // android_os_Parcel_writeInterfaceToken ignores the status from this exact overload.
    parcel->get()->writeInterfaceToken(reinterpret_cast<const char16_t*>(descriptor), length);
    return parcel;
}

extern "C" int32_t native_framework_parcel_read_int(const AParcel* parcel) {
    // android_os_Parcel_readInt uses this value-returning primitive, not readInt32(&out).
    // Its actual short-read value/position are part of the Framework contract.
    return parcel->get()->readInt32();
}

// ABI-INTEROP: android_os_Parcel_compareData
extern "C" int32_t native_framework_parcel_compare_data(const AParcel* left, const AParcel* right) {
    LOG_ALWAYS_FATAL_IF(left == nullptr || right == nullptr, "Should not be null");
    return const_cast<android::Parcel*>(left->get())->compareData(*right->get());
}

// API: M:android.os.Parcel#readStrongBinder()
extern "C" AIBinder* native_framework_parcel_read_strong_binder(const AParcel* parcel) {
    // Original android_os_Parcel_readStrongBinder uses this value-returning overload.
    // Preserve its nullable/ignored-error semantics, then transfer one real Binder root.
    if (parcel == nullptr) return nullptr;
    const auto binder = parcel->get()->readStrongBinder();
    AIBinder* result = AIBinder_fromPlatformBinder(binder);
    // This live native view also covers constructor-fact classification. It
    // preserves the original first BinderProxy conversion's warning snapshot.
    native_framework_binder_proxy_materialize(binder.get());
    return result;
}

// API: M:android.os.Parcel#readLong()
extern "C" int64_t native_framework_parcel_read_long(const AParcel* parcel) {
    // android_os_Parcel_readLong uses the value-returning primitive on the same Parcel.
    return parcel->get()->readInt64();
}

extern "C" int32_t native_framework_parcel_write_int(AParcel* parcel, int32_t value) {
    return parcel->get()->writeInt32(value);
}

extern "C" int32_t native_framework_parcel_write_long(AParcel* parcel, int64_t value) {
    return parcel->get()->writeInt64(value);
}

#if defined(__ANDROID__)
// ABI-INTEROP: android_os_Parcel_readFileDescriptor
extern "C" const void* native_framework_parcel_read_raw_file_descriptor(const AParcel* parcel) {
    if (parcel == nullptr) return nullptr;
    const int descriptor = parcel->get()->readFileDescriptor();
    if (descriptor < 0) return nullptr;
    // Original nativeReadFileDescriptor owns a CLOEXEC duplicate, never the
    // Parcel's borrowed descriptor. A failed duplication returns null.
    const int duplicated = fcntl(descriptor, F_DUPFD_CLOEXEC, 0);
    if (duplicated < 0) return nullptr;
    const void* object = native_file_descriptor_create(duplicated);
    if (object == nullptr) close(duplicated);
    return object;
}

// ABI-INTEROP: android_os_Parcel_writeFileDescriptor
extern "C" int32_t native_framework_parcel_write_raw_file_descriptor(
        AParcel* parcel, const void* descriptor) {
    if (parcel == nullptr) return android::OK;
    // Borrow the same FileDescriptor fields, then let mature Parcel own its
    // duplicate (including close on a failed write). Do not detach/close the source.
    return parcel->get()->writeDupFileDescriptor(
            descriptor == nullptr ? -1 : native_file_descriptor_get(descriptor));
}
#endif

// ABI-INTEROP: Parcel::writeNoException
// Original native body; Frame writes AppOps first. Hidden language seam, not another API.
extern "C"
#if defined(__ANDROID__)
__attribute__((visibility("hidden")))
#endif
int32_t native_framework_parcel_write_no_exception_body(AParcel* parcel) {
    return parcel->get()->writeNoException();
}

extern "C" bool native_framework_parcel_has_file_descriptors(const AParcel* parcel) {
    // Bundle(Parcel) asks the original Parcel for its lazily scanned FD/object state.
    // The AParcel is only a wrapper around that same libbinder Parcel, not copied bytes.
    return parcel->get()->hasFileDescriptors();
}

// ABI-INTEROP: android_os_Parcel_hasFileDescriptorsInRange
extern "C" int32_t native_framework_parcel_has_file_descriptors_in_range(
        const AParcel* parcel, int32_t offset, int32_t length, bool* result) {
    // Same mature Parcel/object table and range operation as the original JNI;
    // report the original status so its caller preserves signalExceptionForError.
    if (parcel == nullptr) {
        *result = false;
        return android::OK;
    }
    return parcel->get()->hasFileDescriptorsInRange(offset, length, result);
}

extern "C" bool native_framework_parcel_push_allow_fds(AParcel* parcel, bool allow) {
    return parcel->get()->pushAllowFds(allow);
}

extern "C" void native_framework_parcel_restore_allow_fds(AParcel* parcel, bool previous) {
    parcel->get()->restoreAllowFds(previous);
}

extern "C" float native_framework_parcel_read_float(const AParcel* parcel) {
    // Same value-returning Parcel primitive as android_os_Parcel_readFloat, including short reads.
    return parcel->get()->readFloat();
}

// ABI-INTEROP: android_os_Parcel_writeFloat
extern "C" int32_t native_framework_parcel_write_float(AParcel* parcel, float value) {
    return parcel != nullptr ? parcel->get()->writeFloat(value) : android::OK;
}

// ABI-INTEROP: android_os_Parcel_writeByteArray
extern "C" int32_t native_framework_parcel_write_byte_array(AParcel* parcel,
        const uint8_t* value, size_t length) {
    if (parcel == nullptr) return android::OK;
    auto* target = parcel->get();
    // Java handles the nullable array before nativeWriteByteArray. A non-null empty
    // span still follows the native length/writeInplace path, including its padding.
    if (value == nullptr) return target->writeInt32(-1);
    if (length > INT32_MAX) return android::BAD_VALUE;
    const auto error = target->writeInt32(static_cast<int32_t>(length));
    if (error != android::OK) return error;
    void* destination = target->writeInplace(length);
    if (destination == nullptr) return android::NO_MEMORY;
    std::memcpy(destination, value, length);
    return android::OK;
}

// ABI-INTEROP: android_os_Parcel_createByteArray
extern "C" bool native_framework_parcel_create_byte_array(const AParcel* parcel,
        void* context, uint8_t* (*allocate)(void*, size_t)) {
    if (parcel == nullptr) return false;
    auto* source = parcel->get();
    const int32_t storedLength = source->readInt32();
    // Original JNI: signed length/dataAvail -> NewByteArray -> readInplace -> copy.
    // A failed managed-array allocation must leave only the length consumed.
    if (storedLength < 0 || storedLength > static_cast<int32_t>(source->dataAvail())) {
        return false;
    }
    auto* destination = allocate(context, static_cast<size_t>(storedLength));
    if (destination == nullptr) return false;
    const void* data = source->readInplace(storedLength);
    if (data == nullptr) return false;
    if (storedLength != 0) std::memcpy(destination, data, static_cast<size_t>(storedLength));
    return true;
}

extern "C" int32_t native_framework_parcel_write_string16(AParcel* parcel,
        const uint16_t* value, size_t length) {
    // Keep android_os_Parcel_writeString16's partial-write order: writeInplace is attempted
    // even after writeInt32 fails, and a failed allocation selects NO_MEMORY.
    auto* target = parcel->get();
    if (value == nullptr) return target->writeString16(nullptr, 0);
    if (length > INT32_MAX) return android::BAD_VALUE;
    auto error = target->writeInt32(static_cast<int32_t>(length));
    const size_t bytes = length * sizeof(char16_t);
    auto* data = static_cast<char*>(target->writeInplace(bytes + sizeof(char16_t)));
    if (data == nullptr) return android::NO_MEMORY;
    std::memcpy(data, value, bytes);
    *reinterpret_cast<char16_t*>(data + bytes) = 0;
    return error;
}

extern "C" void native_framework_parcel_read_string16(const AParcel* parcel, void* context,
        void (*receive)(void*, const uint16_t*, size_t)) {
    // android_os_Parcel.readString16: null includes the mature Parcel's short-read result.
    // The receiver copies this borrowed UTF-16 span before the Parcel can be released.
    size_t length = 0;
    const char16_t* value = parcel->get()->readString16Inplace(&length);
    receive(context, reinterpret_cast<const uint16_t*>(value), value == nullptr ? 0 : length);
}

extern "C" int32_t native_framework_parcel_write_string8_utf16(AParcel* parcel,
        const uint16_t* value, size_t length) {
    auto* target = parcel->get();
    if (value == nullptr) return target->writeString8(nullptr, 0);
    const size_t bytes = native_platform_string_encoded_length(value, length);
    if (bytes > INT32_MAX) return android::BAD_VALUE;
    // android_os_Parcel_writeString8 attempts writeInplace even after writeInt32 fails.
    auto error = target->writeInt32(static_cast<int32_t>(bytes));
    auto* data = static_cast<char*>(target->writeInplace(bytes + 1));
    if (data == nullptr) return android::NO_MEMORY;
    native_platform_string_encode(value, length, data);
    return error;
}

extern "C" void native_framework_parcel_read_string8_utf16(const AParcel* parcel, void* context,
        void (*receive)(void*, const uint16_t*, size_t)) {
    size_t bytes = 0;
    const char* value = parcel->get()->readString8Inplace(&bytes);
    if (value == nullptr) {
        receive(context, nullptr, 0);
        return;
    }
    // android_os_Parcel_readString8 calls NewStringUTF, which stops at the first NUL,
    // not the Parcel's byte count. Reuse its existing no-VM codec and shared error throttle.
    const size_t length = native_string_utf_length(value);
    // Parcel caps its allocation at INT32_MAX; decoded UTF-16 never exceeds input bytes.
    std::vector<uint16_t> decoded(length + 1);
    native_platform_string_decode(value, decoded.data());
    receive(context, decoded.data(), length);
}

// ABI-INTEROP: readString8Inplace
// The same mature no-VM codec owns first-NUL handling and UTF-16 decoding.
extern "C" bool native_framework_parcel_read_string8_classified(const AParcel* parcel, void* context,
        void (*receive)(void*, const uint16_t*, size_t)) {
    size_t bytes = 0;
    const char* value = parcel->get()->readString8Inplace(&bytes);
    if (value == nullptr) { receive(context, nullptr, 0); return true; }
    const size_t length = native_string_utf_length(value);
    std::unique_ptr<uint16_t[]> decoded(new (std::nothrow) uint16_t[length + 1]);
    if (!decoded) return false;
    native_platform_string_decode(value, decoded.get());
    receive(context, decoded.get(), length);
    return true;
}
