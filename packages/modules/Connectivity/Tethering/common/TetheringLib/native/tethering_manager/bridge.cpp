// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// The reached Java-only ITetheringEventCallback/Network parcel boundary. The connector
// itself still uses the original Framework BinderProxy and tethering service authority.
#include <android/binder_ibinder.h>
#include <android/binder_parcel.h>
#include <android/binder_status.h>
#include <native_framework_binder_dispatch/dispatch.h>
#include "string_sdk.h"
#include <log/log.h>
#include <cstdint>
#include <cstring>
#include <limits>
#include <optional>
#include <new>
#include <string>
#include <vector>

namespace {
constexpr char kDescriptor[] = "android.net.ITetheringEventCallback";
constexpr char kInternalClass[] = "android.net.TetheringManager$TetheringCallbackInternal";
constexpr char kPublicClass[] = "android.net.TetheringManager$4";
constexpr int32_t kStarted = 1;
constexpr int32_t kStopped = 2;
constexpr int32_t kUpstream = 3;
struct Callbacks {
    void* context;
    void* (*invoke)(void*, int32_t, bool, int32_t, int32_t, bool);
    void* (*decode_failure)(void*, uint8_t, int32_t, const uint16_t*, size_t);
    void (*release_failure)(void*);
    bool (*report_failure)(void*, void*);
    void (*release)(void*);
    const uint8_t* class_name;
    size_t class_name_length;
};
const char* methodName(uint32_t code) {
    switch (code) {
        case 1: return "onCallbackStarted";
        case 2: return "onCallbackStopped";
        case 3: return "onUpstreamChanged";
        case 4: return "onConfigurationChanged";
        case 5: return "onTetherStatesChanged";
        case 6: return "onTetherClientsChanged";
        case 7: return "onOffloadStatusChanged";
        case 8: return "onSupportedTetheringTypes";
        default: return nullptr;
    }
}

class EventDecoder final {
public:
    explicit EventDecoder(const AParcel* parcel, const Callbacks& callbacks)
        : p(parcel), callbacks_(callbacks) {}
    EventDecoder(const EventDecoder&) = delete;
    EventDecoder& operator=(const EventDecoder&) = delete;
    ~EventDecoder() {
        if (failure_ != nullptr) callbacks_.release_failure(failure_);
    }
    void* takeFailure(binder_status_t status) {
        if (failure_ == nullptr) (void)fail(6, status);
        void* failure = failure_;
        failure_ = nullptr;
        return failure;
    }
    // Parcel.java readInt/readLong call the JNI value-returning methods: a short
    // read returns zero without advancing, not a thrown BadParcelableException.
    binder_status_t integer(int32_t* value) {
        *value = 0;
        (void)AParcel_readInt32(p, value);
        return STATUS_OK;
    }
    binder_status_t longInteger(int64_t* value) {
        *value = 0;
        (void)AParcel_readInt64(p, value);
        return STATUS_OK;
    }

    binder_status_t network(bool* present, int32_t* netId) {
        int32_t marker;
        binder_status_t status = integer(&marker);
        if (status != STATUS_OK) return status;
        *present = marker != 0;
        return *present ? integer(netId) : STATUS_OK;
    }

    template <typename Read>
    binder_status_t typed(Read read) {
        int32_t marker;
        binder_status_t status = integer(&marker);
        if (status != STATUS_OK || marker == 0) return status;
        return read();
    }

    template <typename Read>
    binder_status_t sized(Read read) {
        const size_t start = position();
        int32_t size;
        binder_status_t status = integer(&size);
        if (status != STATUS_OK) return status;
        // Construct the true original exception at the minimum-size check, before
        // executing finally. A finally overflow may replace and release this failure.
        try {
            status = size < 4 ? fail(2, STATUS_BAD_VALUE, u"Parcelable too small")
                    : read(start + static_cast<uint32_t>(size));
        } catch (const std::bad_alloc&) {
            // Error also runs the same Parcelable finally; an overflow there can
            // replace it, otherwise the original OOME leaves this decoder unchanged.
            status = fail(4, STATUS_NO_MEMORY);
        }
        // Match Java's int subtraction in the original generated finally, including
        // a negative size. This check belongs after the field readers, not before them.
        const int32_t limit = static_cast<int32_t>(
                static_cast<uint32_t>(std::numeric_limits<int32_t>::max())
                - static_cast<uint32_t>(size));
        if (static_cast<int32_t>(start) > limit) {
            return fail(2, STATUS_BAD_VALUE, u"Overflow in the size of parcelable");
        }
        // The generated stable Parcelable finally block seeks to start + size even
        // when a field reader throws or the parcel is an older, shorter version.
        seek(start + static_cast<uint32_t>(size));
        return status;
    }

    template <typename Read>
    binder_status_t typedList(Read read) {
        int32_t count;
        binder_status_t status = integer(&count);
        if (status != STATUS_OK) return status;
        if (count < 0) return STATUS_OK;  // null array/list
        // Java createTypedArrayList/createTypedArray allocates count entries without a
        // dataAvail gate, then reads every typed-object marker with readInt().
        std::vector<void*> entries(static_cast<size_t>(count));
        for (size_t index = 0; index < entries.size(); ++index) {
            status = typed(read);
            if (status != STATUS_OK) return status;
        }
        return STATUS_OK;
    }

    binder_status_t stringArray() {
        int32_t count;
        (void)integer(&count);
        if (count < 0) return STATUS_OK;
        // Parcel.java createString16Array has no dataAvail gate. readString16 is
        // nullable and JNI returns null for both null and malformed strings.
        std::vector<const char16_t*> entries(static_cast<size_t>(count));
        for (auto& entry : entries) {
            (void)entry;
            (void)string();
        }
        return STATUS_OK;
    }

    binder_status_t intArray() {
        int32_t count;
        (void)integer(&count);
        // Unlike typed/string arrays, Parcel.java createIntArray does check this
        // exact bound and returns null rather than throwing when it fails.
        if (count < 0 || static_cast<size_t>(count) > (available() >> 2)) {
            return STATUS_OK;
        }
        std::vector<int32_t> entries(static_cast<size_t>(count));
        for (auto& entry : entries) (void)integer(&entry);
        return STATUS_OK;
    }

    binder_status_t configuration() {
        return sized([&](size_t end) -> binder_status_t {
            for (int field = 0; field < 5; ++field) {
                if (position() >= end) return STATUS_OK;
                binder_status_t status = stringArray();
                if (status != STATUS_OK) return status;
            }
            if (position() >= end) return STATUS_OK;
            (void)string();
            return STATUS_OK;
        });
    }

    binder_status_t tetheringInterface() {
        int32_t type;
        binder_status_t status = integer(&type);
        if (status != STATUS_OK) return status;
        const auto name = string();
        // TetheringInterface(Parcel) delegates to a constructor requiring non-null iface.
        return !name.present ? fail(5, STATUS_UNEXPECTED_NULL) : status;
    }

    binder_status_t states() {
        return sized([&](size_t end) -> binder_status_t {
            for (int field = 0; field < 4; ++field) {
                if (position() >= end) return STATUS_OK;
                binder_status_t status = typedList([&] { return tetheringInterface(); });
                if (status != STATUS_OK) return status;
            }
            if (position() >= end) return STATUS_OK;
            return intArray();
        });
    }

    binder_status_t parcelable(const char16_t* expected, bool* present) {
        const auto name = string();
        *present = name.present;
        // This pre-existing decoder is not a dynamic Parcelable creator/cast owner.
        // A foreign class needs the original creator and cast; do not turn it into a
        // generic BadParcelableException as if BAD_TYPE established the Java class.
        return *present && name.units != expected ? fail(6, STATUS_BAD_TYPE) : STATUS_OK;
    }

    binder_status_t addressInfo() {
        bool present;
        binder_status_t status = parcelable(u"android.net.LinkAddress", &present);
        if (status != STATUS_OK) return status;
        if (present) {
            std::optional<std::vector<int8_t>> address;
            status = AParcel_readByteArray(p, &address, allocateBytes);
            if (status != STATUS_OK) return fail(6, status);
            int32_t field;
            int64_t time;
            for (int i = 0; i < 3; ++i) {
                status = integer(&field);
                if (status != STATUS_OK) return status;
            }
            for (int i = 0; i < 2; ++i) {
                status = longInteger(&time);
                if (status != STATUS_OK) return status;
            }
        }
        (void)string();
        return STATUS_OK;
    }

    binder_status_t tetheredClient() {
        bool present;
        binder_status_t status = parcelable(u"android.net.MacAddress", &present);
        if (status != STATUS_OK) return status;
        if (present) {
            int64_t mac;
            status = longInteger(&mac);
            if (status != STATUS_OK) return status;
        }
        status = typedList([&] { return addressInfo(); });
        if (status != STATUS_OK) return status;
        int32_t tetherType;
        return integer(&tetherType);
    }

    binder_status_t started(bool* present, int32_t* netId) {
        return sized([&](size_t end) -> binder_status_t {
            if (position() >= end) return STATUS_OK;
            int64_t supported;
            binder_status_t status = longInteger(&supported);
            if (status != STATUS_OK || position() >= end) return status;
            status = network(present, netId);
            if (status != STATUS_OK || position() >= end) return status;
            status = typed([&] { return configuration(); });
            if (status != STATUS_OK || position() >= end) return status;
            status = typed([&] { return states(); });
            if (status != STATUS_OK || position() >= end) return status;
            status = typedList([&] { return tetheredClient(); });
            if (status != STATUS_OK || position() >= end) return status;
            int32_t offload;
            return integer(&offload);
        });
    }

private:
    binder_status_t fail(uint8_t origin, binder_status_t status,
            const char16_t* message = nullptr) {
        void* replacement = callbacks_.decode_failure(callbacks_.context, origin, status,
                reinterpret_cast<const uint16_t*>(message),
                message == nullptr ? 0 : std::char_traits<char16_t>::length(message));
        // Keep the exception pending in the original try alive through construction
        // of a finally replacement, then release its one retained producer reference.
        if (failure_ != nullptr) callbacks_.release_failure(failure_);
        failure_ = replacement;
        return status;
    }
    // Actual public Parcel.readString: preserve all UTF-16 units, including isolated
    // surrogates, and the same mature readString16Inplace null/validation/position/logging.
    struct StringValue { bool present = false; std::u16string units; };
    static void receiveString(void* output, const uint16_t* data, size_t length, bool present) {
        auto& value = *static_cast<StringValue*>(output);
        value.present = present;
        if (present) value.units.assign(reinterpret_cast<const char16_t*>(data), length);
    }
    StringValue string() const {
        StringValue value;
        native_parcel_sdk_read_string(p, &value, receiveString);
        return value;
    }
    static bool allocateBytes(void* output, int32_t count, int8_t** data) {
        auto& value = *static_cast<std::optional<std::vector<int8_t>>*>(output);
        if (count < 0) { value.reset(); return true; }
        value.emplace(static_cast<size_t>(count));
        *data = value->data();
        return true;
    }
    size_t position() const { return static_cast<size_t>(AParcel_getDataPosition(p)); }
    void seek(size_t position) const { (void)AParcel_setDataPosition(p, static_cast<int32_t>(position)); }
    size_t available() const {
        const size_t size = static_cast<size_t>(AParcel_getDataSize(p));
        return size > position() ? size - position() : 0;
    }
    const AParcel* p;
    const Callbacks& callbacks_;
    void* failure_ = nullptr;
};
// The two original Java Stub implementation classes share the descriptor, but retain their
// actual class names for the Framework observer. Each original class is configured once,
// before its first instance; no callback TLS or secondary dispatcher is introduced here.
std::string traceName(uint32_t code) {
    return std::string("AIDL::java::ITetheringEventCallback::") + methodName(code) + "::server";
}
template <bool Internal>
void* beforeHeader(uint32_t code, const void*, void*, uint32_t flags, void*) {
    const char* method = methodName(code);
    if (method == nullptr) return nullptr;
    const auto trace = traceName(code);
    const char* klass = Internal ? kInternalClass : kPublicClass;
    return native_framework_binder_dispatch_preopen(
            reinterpret_cast<const uint8_t*>(trace.data()), trace.size(),
            reinterpret_cast<const uint8_t*>(klass), std::strlen(klass),
            reinterpret_cast<const uint8_t*>(method), std::strlen(method),
            static_cast<int32_t>(code), flags);
}
class TransactionScope final {
public:
    TransactionScope(uint32_t code, const Callbacks& callbacks) : callbacks_(callbacks) {
        const char* method = methodName(code);
        if (method == nullptr) return;
        const auto trace = traceName(code);
        session_ = native_framework_binder_dispatch_begin(
                reinterpret_cast<const uint8_t*>(trace.data()), trace.size(),
                callbacks.class_name, callbacks.class_name_length,
                reinterpret_cast<const uint8_t*>(method), std::strlen(method),
                static_cast<int32_t>(code));
    }
    ~TransactionScope() {
        // The same preopened token owns actual parcels. This is only the typed claim;
        // NDK OnComplete performs actual-size accounting/finally/identity restore then fatal.
        if (session_ != nullptr) native_framework_binder_dispatch_end(session_);
    }
    binder_status_t failure(void* error) const {
        return callbacks_.report_failure(session_, error) ? STATUS_OK : STATUS_UNKNOWN_ERROR;
    }
    binder_status_t decodeFailure(uint8_t origin, binder_status_t status) const {
        if (session_ == nullptr) return status;
        return failure(callbacks_.decode_failure(callbacks_.context, origin, status, nullptr, 0));
    }
private:
    const Callbacks& callbacks_;
    void* session_ = nullptr;
};

class TetheringEventCallback final {
public:
    explicit TetheringEventCallback(Callbacks callbacks) : mCallbacks(callbacks) {}
    ~TetheringEventCallback() { mCallbacks.release(mCallbacks.context); }
    binder_status_t transact(uint32_t code, const AParcel* data) {
        if (methodName(code) == nullptr) return STATUS_UNKNOWN_TRANSACTION;
        TransactionScope scope(code, mCallbacks);
        try {
            EventDecoder decoder(data, mCallbacks);
            int32_t netId = 0;
            bool present = false;
            bool payloadPresent = true;
            int32_t errorCode = 0;
            binder_status_t decoded = STATUS_OK;
            if (code == kStarted) {
                int32_t marker = 0;
                decoded = decoder.integer(&marker);
                if (decoded == STATUS_OK) {
                    payloadPresent = marker != 0;
                    if (payloadPresent) decoded = decoder.started(&present, &netId);
                }
            } else if (code == kStopped) {
                decoded = decoder.integer(&errorCode);
            } else if (code == kUpstream) {
                decoded = decoder.network(&present, &netId);
            } else if (code == 4) {
                decoded = decoder.typed([&] { return decoder.configuration(); });
            } else if (code == 5) {
                decoded = decoder.typed([&] { return decoder.states(); });
            } else if (code == 6) {
                decoded = decoder.typedList([&] { return decoder.tetheredClient(); });
            } else if (code == 7) {
                decoded = decoder.integer(&errorCode);
            } else {
                int64_t supported;
                decoded = decoder.longInteger(&supported);
            }
            // Original ITetheringEventCallback has no enforceNoDataAvail in this wire
            // baseline. Do not add a stricter NDK trailing-data rejection.
            if (decoded != STATUS_OK) return scope.failure(decoder.takeFailure(decoded));
            void* error = mCallbacks.invoke(mCallbacks.context, static_cast<int32_t>(code),
                    present, netId, errorCode, payloadPresent);
            return error == nullptr ? STATUS_OK : scope.failure(error);
        } catch (const std::bad_alloc&) {
            // This allocation is the original array/String allocation, not a malformed
            // Parcelable. Keep its Error outside the oneway RuntimeException catch.
            return scope.decodeFailure(4, STATUS_NO_MEMORY);
        }
    }
private:
    const Callbacks mCallbacks;
};
void* onCreate(void* user) { return user; }
void onDestroy(void* user) { delete static_cast<TetheringEventCallback*>(user); }
binder_status_t onTransact(AIBinder* binder, transaction_code_t code,
        const AParcel* input, AParcel*) {
    return static_cast<TetheringEventCallback*>(AIBinder_getUserData(binder))->transact(code, input);
}
template <bool Internal>
const AIBinder_Class* originalClass() {
    static const AIBinder_Class* const klass = [] {
        auto* klass = AIBinder_Class_define(kDescriptor, onCreate, onDestroy, onTransact);
        native_framework_binder_dispatch_install_header_hooks(klass, beforeHeader<Internal>, 0);
        return klass;
    }();
    return klass;
}
} // namespace

// Same existing C signature and transferred callback lease. No descriptor query, libbinder
// platform object, extra Binder class facade or private NDK mechanism is used.
extern "C" AIBinder* native_tethering_event_callback_create(Callbacks callbacks) {
    const bool internal = callbacks.class_name_length == sizeof(kInternalClass) - 1 &&
            std::memcmp(callbacks.class_name, kInternalClass, sizeof(kInternalClass) - 1) == 0;
    const AIBinder_Class* klass = internal ? originalClass<true>() : originalClass<false>();
    return AIBinder_new(klass, new TetheringEventCallback(callbacks));
}
