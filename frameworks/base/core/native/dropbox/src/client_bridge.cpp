// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android/binder_libbinder.h>
#include <binder/IBinder.h>
#include <binder/IInterface.h>
#include <binder/Status.h>
#include <com/android/internal/os/IDropBoxManagerService.h>
#include <utils/Errors.h>
#include <utils/String16.h>

#include <cstddef>
#include <cstdint>
#include <new>
#include <utility>
#include <vector>

namespace {

using ::com::android::internal::os::IDropBoxManagerService;

struct LocalManager {
    explicit LocalManager(android::sp<IDropBoxManagerService> value)
          : service(std::move(value)) {}
    android::sp<IDropBoxManagerService> service;
};

} // namespace

extern "C" int32_t native_dropbox_manager_local(AIBinder* binder, void** output) {
    if (binder == nullptr || output == nullptr) return android::BAD_VALUE;
    *output = nullptr;
    const android::sp<android::IBinder> platform = AIBinder_toPlatformBinder(binder);
    if (platform == nullptr) return android::BAD_TYPE;
    // Java Stub.asInterface first asks queryLocalInterface. A local Binder with no matching
    // descriptor is a remote-style proxy, not a license to call its onTransact directly.
    static const android::String16 descriptor(u"com.android.internal.os.IDropBoxManagerService");
    const auto local = platform->queryLocalInterface(descriptor);
    if (local == nullptr) return android::OK;
    // Same conversion as the generated asInterface local branch. The client
    // only invokes virtual methods on this service-owned implementation.
    auto service = android::sp<IDropBoxManagerService>::cast(local);
    auto* manager = new (std::nothrow) LocalManager(std::move(service));
    if (manager == nullptr) return android::NO_MEMORY;
    *output = manager;
    return android::OK;
}

extern "C" void native_dropbox_manager_local_release(void* manager) {
    delete static_cast<LocalManager*>(manager);
}

extern "C" void native_dropbox_manager_local_add_data(
        const void* manager, const uint16_t* tag, size_t tag_length,
        const uint8_t* bytes, size_t bytes_length, int32_t flags, void* output,
        void (*complete)(void*, int32_t, int32_t, int32_t, const uint8_t*, size_t)) {
    const auto* local = static_cast<const LocalManager*>(manager);
    const android::String16 name(reinterpret_cast<const char16_t*>(tag), tag_length);
    const std::vector<uint8_t> data = bytes_length == 0
            ? std::vector<uint8_t>() : std::vector<uint8_t>(bytes, bytes + bytes_length);
    const android::binder::Status status = local->service->addData(name, data, flags);
    const auto& message = status.exceptionMessage();
    complete(output, status.exceptionCode(), status.transactionError(),
             status.serviceSpecificErrorCode(),
             reinterpret_cast<const uint8_t*>(message.c_str()), message.size());
}
