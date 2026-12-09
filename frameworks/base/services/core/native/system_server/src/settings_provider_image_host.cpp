// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <dlfcn.h>
#include <native_settings_provider/native_settings_provider_image.h>
#include <sys/stat.h>

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <new>

namespace {

struct SettingsProviderImageHost {
    uintptr_t image_base;
    struct stat image_stat;
    const NativeSettingsProviderSystemProcessImageOperationsV3* operations;
    // Rust's ImageHost retains ActivityThread's same verified image through every callback
    // and destruction. This metadata neither owns nor closes another linker reference.
};

void SetError(uint8_t* buffer, size_t capacity, const char* message) {
    if (buffer == nullptr || capacity == 0) return;
    std::snprintf(reinterpret_cast<char*>(buffer), capacity, "%s",
                  message == nullptr ? "unknown SettingsProvider image host error" : message);
}

bool SameFile(const struct stat& left, const struct stat& right) {
    return left.st_dev == right.st_dev && left.st_ino == right.st_ino &&
            left.st_size == right.st_size && left.st_mode == right.st_mode;
}

bool AddressOwnedByImage(const void* address, uintptr_t image_base, const struct stat& image_stat) {
    if (address == nullptr) return false;
    Dl_info info{};
    if (dladdr(address, &info) == 0 || info.dli_fbase == nullptr || info.dli_fname == nullptr ||
        reinterpret_cast<uintptr_t>(info.dli_fbase) != image_base) {
        return false;
    }
    struct stat owner_stat {};
    return stat(info.dli_fname, &owner_stat) == 0 && SameFile(image_stat, owner_stat);
}

bool ViewEquals(NativeSettingsProviderUtf8ViewV3 view, const char* expected) {
    const size_t size = std::strlen(expected);
    return view.size == size && view.data != nullptr && std::memcmp(view.data, expected, size) == 0;
}

bool ValidateOperations(const NativeSettingsProviderSystemProcessImageOperationsV3* operations,
                        uintptr_t image_base, const struct stat& image_stat) {
    if (operations == nullptr || operations->struct_size != sizeof(*operations) ||
        operations->abi_version != NATIVE_SETTINGS_PROVIDER_IMAGE_HOST_ABI_V3 ||
        !ViewEquals(operations->package_name, "com.android.providers.settings") ||
        !ViewEquals(operations->process_name, "system") ||
        !ViewEquals(operations->class_name, "com.android.providers.settings.SettingsProvider") ||
        !ViewEquals(operations->authority, "settings")) {
        return false;
    }
    const void* callbacks[] = {
            reinterpret_cast<const void*>(operations->construct),
            reinterpret_cast<const void*>(operations->attach_info),
            reinterpret_cast<const void*>(operations->on_create),
            reinterpret_cast<const void*>(operations->acknowledge_publication),
            reinterpret_cast<const void*>(operations->detach),
            reinterpret_cast<const void*>(operations->start_user),
            reinterpret_cast<const void*>(operations->stop_user),
            reinterpret_cast<const void*>(operations->remove_user),
            reinterpret_cast<const void*>(operations->destroy),
    };
    for (const void* callback : callbacks) {
        if (!AddressOwnedByImage(callback, image_base, image_stat)) return false;
    }
    return true;
}

SettingsProviderImageHost* Host(void* opaque) {
    return static_cast<SettingsProviderImageHost*>(opaque);
}

int32_t InvalidHost(NativeSettingsProviderErrorBufferV3* error) {
    if (error != nullptr) {
        error->size = 0;
        SetError(error->data, error->capacity, "SettingsProvider image host is not live");
        if (error->data != nullptr && error->capacity != 0) {
            error->size = std::min(std::strlen("SettingsProvider image host is not live"),
                                   error->capacity);
        }
    }
    return NATIVE_SETTINGS_PROVIDER_IMAGE_OWNER_FAILURE_V3;
}

} // namespace

extern "C" int32_t native_system_server_settings_provider_image_open_v2(const char* image_path,
                                                                        void* loaded_library,
                                                                        uintptr_t loaded_entry_identity,
                                                                        void** out_host,
                                                                        uint8_t* error_buffer,
                                                                        size_t error_capacity) {
    if (out_host != nullptr) *out_host = nullptr;
    if (image_path == nullptr || image_path[0] != '/' || loaded_library == nullptr || out_host == nullptr) {
        SetError(error_buffer, error_capacity, "invalid SettingsProvider image open request");
        return -1;
    }

    struct stat expected_stat {};
    if (stat(image_path, &expected_stat) != 0 || !S_ISREG(expected_stat.st_mode)) {
        SetError(error_buffer, error_capacity, "SettingsProvider image path is not a regular file");
        return -1;
    }
    // ActivityThread loans its actual already-verified namespace handle. A path-based NOLOAD
    // lookup here would search this caller's namespace instead of the loaded APP namespace.
    void* handle = loaded_library;
    const void* loaded_entry = reinterpret_cast<const void*>(loaded_entry_identity);
    Dl_info loaded_info{};
    if (loaded_entry == nullptr || dladdr(loaded_entry, &loaded_info) == 0 ||
        loaded_info.dli_fbase == nullptr ||
        !AddressOwnedByImage(loaded_entry, reinterpret_cast<uintptr_t>(loaded_info.dli_fbase),
                             expected_stat)) {
        SetError(error_buffer, error_capacity,
                 "SettingsProvider image lease does not match its verified DSO");
        return -1;
    }
    const uintptr_t image_base = reinterpret_cast<uintptr_t>(loaded_info.dli_fbase);
    dlerror();
    void* symbol = dlsym(handle, NATIVE_SETTINGS_PROVIDER_IMAGE_HOST_ENTRY_V3);
    const char* symbol_error = dlerror();
    if (symbol == nullptr || symbol_error != nullptr ||
        !AddressOwnedByImage(symbol, image_base, expected_stat)) {
        SetError(error_buffer, error_capacity,
                 symbol_error == nullptr ? "invalid SettingsProvider owner image entry"
                                         : symbol_error);
        return -1;
    }
    using Entry = const NativeSettingsProviderSystemProcessImageOperationsV3* (*)();
    const auto operations = reinterpret_cast<Entry>(symbol)();
    if (!ValidateOperations(operations, image_base, expected_stat)) {
        SetError(error_buffer, error_capacity,
                 "SettingsProvider owner operation table is invalid or not image-owned");
        return -1;
    }
    auto* host = new (std::nothrow)
            SettingsProviderImageHost{image_base, expected_stat, operations};
    if (host == nullptr) {
        SetError(error_buffer, error_capacity, "allocating SettingsProvider image host failed");
        return -1;
    }
    *out_host = host;
    return 0;
}

extern "C" void native_system_server_settings_provider_image_close_v2(void* opaque) {
    auto* host = Host(opaque);
    if (host == nullptr) return;
    delete host;
}

extern "C" int32_t native_system_server_settings_provider_image_construct_v2(
        void* opaque, const NativeSettingsProviderConstructRequestV3* request, void** out_instance,
        NativeSettingsProviderErrorBufferV3* error) {
    auto* host = Host(opaque);
    if (host == nullptr) return InvalidHost(error);
    if (request == nullptr || request->provider_operations == nullptr ||
        request->original_failure == nullptr || out_instance == nullptr) return InvalidHost(error);
    // Rust marks code entered on the same retained ActivityThread loader immediately before
    // this call, including a constructor that publishes callbacks or an original exception.
    const int32_t status = host->operations->construct(request, out_instance, error);
    if (status != 0) return status;
    // Same repr(C) public table used by existing Provider V3 readers. All callbacks
    // (including the inherited constructor receipt) must belong to this exact DSO.
    struct PublicProviderOperations {
        uint32_t struct_size;
        uint32_t reserved;
        uint64_t domain;
        void (*dispatch)();
        void (*attach)();
        void (*provider_name)();
        void (*query)();
        void (*get_type)();
        void (*insert)();
        void (*remove)();
        void (*superclass)();
        void (*call)();
        void (*provider_simple_name)();
    };
    const auto* provider = static_cast<const PublicProviderOperations*>(*request->provider_operations);
    bool valid = *out_instance != nullptr && AddressOwnedByImage(provider, host->image_base, host->image_stat);
    if (valid) {
        valid = provider->struct_size == sizeof(*provider) && provider->reserved == 0 &&
                provider->domain == UINT64_C(0x50524f5649444552);
    }
    if (valid) {
        const void* callbacks[] = {
            reinterpret_cast<const void*>(provider->dispatch), reinterpret_cast<const void*>(provider->attach),
            reinterpret_cast<const void*>(provider->provider_name), reinterpret_cast<const void*>(provider->query),
            reinterpret_cast<const void*>(provider->get_type), reinterpret_cast<const void*>(provider->insert),
            reinterpret_cast<const void*>(provider->remove), reinterpret_cast<const void*>(provider->superclass),
            reinterpret_cast<const void*>(provider->call),
            reinterpret_cast<const void*>(provider->provider_simple_name),
        };
        for (const void* callback : callbacks) {
            valid = valid && AddressOwnedByImage(callback, host->image_base, host->image_stat);
        }
    }
    if (!valid) {
        if (*out_instance != nullptr) host->operations->destroy(*out_instance);
        *out_instance = nullptr;
        *request->provider_operations = nullptr;
        return InvalidHost(error);
    }
    return status;
}

extern "C" int32_t native_system_server_settings_provider_image_attach_info_v2(
        void* opaque, void* instance, const NativeSettingsProviderAttachInfoV3* info,
        NativeSettingsProviderErrorBufferV3* error) {
    auto* host = Host(opaque);
    if (host == nullptr) return InvalidHost(error);
    return host->operations->attach_info(instance, info, error);
}

// Same pre-existing forwarding symbol, not a new API or private helper. The caller retains
// ImageHost's validated handle; a non-null result transfers the owner's CallbackFailure.
#define FORWARD_NO_ARGUMENT(name, member)                                  \
    extern "C" void* name(void* opaque, void* instance) {                 \
        auto* host = Host(opaque);                                         \
        if (host == nullptr) __builtin_trap();                             \
        return host->operations->member(instance);                         \
    }

FORWARD_NO_ARGUMENT(native_system_server_settings_provider_image_on_create_v2, on_create)

#define FORWARD_ID_ARGUMENT(name, member, type)                           \
    extern "C" int32_t name(void* opaque, void* instance, type value,     \
                            NativeSettingsProviderErrorBufferV3* error) { \
        auto* host = Host(opaque);                                        \
        if (host == nullptr) return InvalidHost(error);                   \
        return host->operations->member(instance, value, error);          \
    }

FORWARD_ID_ARGUMENT(native_system_server_settings_provider_image_acknowledge_v2,
                    acknowledge_publication, uint64_t)
FORWARD_ID_ARGUMENT(native_system_server_settings_provider_image_detach_v2, detach, uint64_t)
FORWARD_ID_ARGUMENT(native_system_server_settings_provider_image_start_user_v2, start_user, int32_t)
FORWARD_ID_ARGUMENT(native_system_server_settings_provider_image_stop_user_v2, stop_user, int32_t)
FORWARD_ID_ARGUMENT(native_system_server_settings_provider_image_remove_user_v2, remove_user,
                    int32_t)

extern "C" void native_system_server_settings_provider_image_destroy_v2(void* opaque,
                                                                        void* instance) {
    auto* host = Host(opaque);
    if (host != nullptr && instance != nullptr) host->operations->destroy(instance);
}
