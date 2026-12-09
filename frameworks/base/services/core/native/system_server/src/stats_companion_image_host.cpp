// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <dlfcn.h>
#include <native_statsd/stats_companion_image.h>
#include <openssl/sha.h>
#include <sys/stat.h>

#include <algorithm>
#include <cstring>
#include <new>

namespace {

#if defined(__LP64__)
constexpr char kImagePath[] =
        "/system/lib64/libnative_stats_companion_service.so";
#else
constexpr char kImagePath[] =
        "/system/lib/libnative_stats_companion_service.so";
#endif

struct StatsCompanionImageHost {
    const NativeStatsCompanionImageOperationsV1* operations;
    void* instance;
};

int32_t Failure(NativeStatsCompanionErrorBufferV1* error, const char* message) {
    if (error != nullptr) {
        const size_t size = std::strlen(message);
        error->size = size;
        if (error->data != nullptr && error->capacity != 0) {
            std::memcpy(error->data, message, std::min(size, error->capacity));
        }
    }
    return NATIVE_STATS_COMPANION_IMAGE_HOST_FAILURE_V1;
}

bool SameFile(const struct stat& left, const struct stat& right) {
    return left.st_dev == right.st_dev && left.st_ino == right.st_ino;
}

bool ImageOwns(const void* address, void* image_base, const struct stat& image_file) {
    if (address == nullptr) return false;
    Dl_info information{};
    struct stat owner_file {};
    return dladdr(address, &information) != 0 && information.dli_fbase == image_base &&
            information.dli_fname != nullptr && stat(information.dli_fname, &owner_file) == 0 &&
            SameFile(image_file, owner_file);
}

bool ViewEquals(NativeStatsCompanionUtf8ViewV1 view, const char* value) {
    const size_t size = std::strlen(value);
    return view.size == size && view.data != nullptr && std::memcmp(view.data, value, size) == 0;
}

bool Validate(const NativeStatsCompanionImageOperationsV1* operations, void* image_base,
              const struct stat& image_file) {
    if (!ImageOwns(operations, image_base, image_file) ||
        operations->struct_size != sizeof(*operations) ||
        operations->abi_version != NATIVE_STATS_COMPANION_IMAGE_ABI_V1 ||
        !ViewEquals(operations->apex_name, "com.android.os.statsd") ||
        !ViewEquals(operations->lifecycle_class_name,
                    "com.android.server.stats.StatsCompanion$Lifecycle")) {
        return false;
    }
    const void* callbacks[] = {
            reinterpret_cast<const void*>(operations->construct),
            reinterpret_cast<const void*>(operations->on_start),
            reinterpret_cast<const void*>(operations->on_boot_phase),
            reinterpret_cast<const void*>(operations->destroy),
    };
    for (const void* callback : callbacks) {
        if (!ImageOwns(callback, image_base, image_file)) return false;
    }
    return true;
}

}  // namespace

extern "C" int32_t native_system_server_stats_companion_image_open_v1(
        void* linker_handle, void** out_host, NativeStatsCompanionErrorBufferV1* error) {
    if (out_host == nullptr) return Failure(error, "missing StatsCompanion image output");
    *out_host = nullptr;

    struct stat image_file {};
    if (stat(kImagePath, &image_file) != 0 || !S_ISREG(image_file.st_mode)) {
        return Failure(error, "StatsCompanion service image is not a regular platform file");
    }
    // Synchronous borrow of the original linker lease. Its Rust lifecycle retains
    // the lease through destroy; original NODELETE protects escaped callbacks/CFs.
    if (linker_handle == nullptr) return Failure(error, "missing StatsCompanion original image lease");

    dlerror();
    void* entry = dlsym(linker_handle, NATIVE_STATS_COMPANION_IMAGE_ENTRY_V1);
    const char* symbol_error = dlerror();
    Dl_info entry_information{};
    if (entry == nullptr || symbol_error != nullptr || dladdr(entry, &entry_information) == 0 ||
        entry_information.dli_fbase == nullptr ||
        !ImageOwns(entry, entry_information.dli_fbase, image_file)) {
        const int32_t result = Failure(error, symbol_error == nullptr
                ? "StatsCompanion entry does not belong to the selected APEX image" : symbol_error);
        return result;
    }
    using Entry = const NativeStatsCompanionImageOperationsV1* (*)();
    const auto* operations = reinterpret_cast<Entry>(entry)();
    if (!Validate(operations, entry_information.dli_fbase, image_file)) {
        return Failure(error, "StatsCompanion image lifecycle table is incompatible or foreign");
    }
    auto* host = new (std::nothrow) StatsCompanionImageHost{operations, nullptr};
    if (host == nullptr) {
        return Failure(error, "allocating the StatsCompanion image lease failed");
    }
    *out_host = host;
    return NATIVE_STATS_COMPANION_IMAGE_OK_V1;
}

extern "C" int32_t native_system_server_stats_companion_image_construct_v1(
        void* opaque, const NativeStatsCompanionHostOperationsV1* dependencies,
        NativeStatsCompanionErrorBufferV1* error) {
    auto* host = static_cast<StatsCompanionImageHost*>(opaque);
    if (host == nullptr || dependencies == nullptr || host->instance != nullptr) {
        return Failure(error, "invalid StatsCompanion image construction");
    }
    return host->operations->construct(dependencies, &host->instance, error);
}

extern "C" int32_t native_system_server_stats_companion_image_start_v1(
        void* opaque, NativeStatsCompanionErrorBufferV1* error, void** failure) {
    if (failure == nullptr) return Failure(error, "missing StatsCompanion start failure output");
    *failure = nullptr;
    auto* host = static_cast<StatsCompanionImageHost*>(opaque);
    if (host == nullptr || host->instance == nullptr) {
        return Failure(error, "StatsCompanion image instance is unavailable");
    }
    return host->operations->on_start(host->instance, error, failure);
}

extern "C" int32_t native_system_server_stats_companion_image_phase_v1(
        void* opaque, int32_t phase, NativeStatsCompanionErrorBufferV1* error, void** failure) {
    if (failure == nullptr) return Failure(error, "missing StatsCompanion phase failure output");
    *failure = nullptr;
    auto* host = static_cast<StatsCompanionImageHost*>(opaque);
    if (host == nullptr || host->instance == nullptr) {
        return Failure(error, "StatsCompanion image instance is unavailable");
    }
    return host->operations->on_boot_phase(host->instance, phase, error, failure);
}

extern "C" void native_system_server_stats_companion_image_close_v1(void* opaque) {
    auto* host = static_cast<StatsCompanionImageHost*>(opaque);
    if (host == nullptr) return;
    if (host->instance != nullptr) host->operations->destroy(host->instance);
    delete host;
}

// StatsCompanion's certificate digest uses the system process's existing platform crypto
// implementation. No crypto engine, provider state or cache is copied into the StatsD APEX.
extern "C" int32_t native_system_server_stats_companion_sha256_v1(
        const uint8_t* input, size_t size, uint8_t* output,
        NativeStatsCompanionErrorBufferV1* error) {
    if (output == nullptr || (input == nullptr && size != 0)) {
        return Failure(error, "invalid StatsCompanion certificate digest buffer");
    }
    if (SHA256(input, size, output) == nullptr) {
        return Failure(error, "StatsCompanion SHA-256 calculation failed");
    }
    return NATIVE_STATS_COMPANION_IMAGE_OK_V1;
}
