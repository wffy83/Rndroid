// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <android/binder_libbinder.h>
#include <binder/Parcel.h>
#include <new>
#include <optional>
#include <string>
#include "parcel_internal.h"
#include "native_framework_binder/plain_binder.h"
#include "native_framework_binder_dispatch/dispatch.h"

namespace {
using Retrieve = int32_t (*)(const void*, const AParcel*, AParcel*, void*);
using Release = void (*)(const void*);
class ParceledListSliceRetriever final : public native_framework::PlainFrameworkBinder {
public:
    ParceledListSliceRetriever(const void* context, Retrieve retrieve, Release release)
        : mContext(context), mRetrieve(retrieve), mRelease(release) {}
    ~ParceledListSliceRetriever() override { mRelease(mContext); }
protected:
    android::status_t onTransact(uint32_t code, const android::Parcel& data,
                               android::Parcel* reply, uint32_t flags) override {
        // Original BinderTransactionNameResolver's fallback for this anonymous
        // Binder class (no getDefaultTransactionName). The original AIDL trace is absent.
        constexpr char kClass[] = "android.content.pm.BaseParceledListSlice$1";
        const std::string method = std::to_string(static_cast<int32_t>(code));
        void* const session = native_framework_binder_dispatch_platform_begin(nullptr, 0,
            reinterpret_cast<const uint8_t*>(kClass), sizeof(kClass) - 1,
            reinterpret_cast<const uint8_t*>(method.data()), method.size(),
            static_cast<int32_t>(code), flags);
        if (native_framework_binder_dispatch_mode(session) == 3) {
            native_framework_binder_dispatch_platform_end(session, &data, reply);
            return android::UNKNOWN_TRANSACTION;
        }
        // Binder.execTransact's Parcel.obtain(0) creates a temporary native
        // Parcel if its caller supplied no reply; dispose it after the same finally.
        std::optional<android::Parcel> temporary;
        if (reply == nullptr) temporary.emplace();
        android::Parcel* const actualReply = reply == nullptr ? &*temporary : reply;
        android::status_t result;
        if (code == FIRST_CALL_TRANSACTION) {
            const AParcel in = AParcel::readOnly(nullptr, &data);
            AParcel out(nullptr, actualReply, false);
            result = mRetrieve(mContext, &in, &out, session);
        } else {
            result = PlainFrameworkBinder::onTransact(code, data, actualReply, flags);
        }
        native_framework_binder_dispatch_platform_end(session, &data, actualReply);
        return result;
    }
private:
    const void* mContext;
    Retrieve mRetrieve;
    Release mRelease;
};
} // namespace

// Native body of BaseParceledListSlice's original anonymous Java Binder:
// the language seam calls the original C++ Binder allocation/lifetime owner.
// ABI-INTEROP: AIBinder_fromPlatformBinder
extern "C" AIBinder* native_parceled_list_slice_new_retriever(
        const void* context, Retrieve retrieve, Release release) {
    auto* const instance = new (std::nothrow) ParceledListSliceRetriever(context, retrieve, release);
    if (instance == nullptr) {
        release(context);
        return nullptr;
    }
    return AIBinder_fromPlatformBinder(android::sp<ParceledListSliceRetriever>(instance));
}
