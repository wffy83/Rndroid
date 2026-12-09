// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <native_resources/resource_name_components.h>

#include <androidfw/AssetManager2.h>
#include <utils/String16.h>

namespace {
int32_t SendName(const char* bytes, const char16_t* units, size_t unit_count,
                 NativeResourceNameUnits receive, void* context) {
    if (bytes != nullptr) {
        // Same selected 8-bit resource name as the original NewStringUTF branch;
        // do not format/reparse the entire qualified resource name.
        const android::String16 string(bytes);
        receive(context, reinterpret_cast<const uint16_t*>(string.string()), string.size());
        return 0;
    }
    if (units != nullptr) {
        // Original string-pool UTF-16 branch retains its exact code units.
        receive(context, reinterpret_cast<const uint16_t*>(units), unit_count);
        return 0;
    }
    return 1;
}
}  // namespace

// ABI-INTEROP: NativeGetResourcePackageName
extern "C" int32_t native_resource_manager_resource_package_name(const void* manager,
        uint32_t id, NativeResourceNameUnits receive, void* context) {
    if (manager == nullptr || receive == nullptr) return 2;
    const auto name = static_cast<const android::AssetManager2*>(manager)->GetResourceName(id);
    if (!name.has_value()) return 1;
    return SendName(name->package, nullptr, 0, receive, context);
}

// ABI-INTEROP: NativeGetResourceTypeName
extern "C" int32_t native_resource_manager_resource_type_name(const void* manager,
        uint32_t id, NativeResourceNameUnits receive, void* context) {
    if (manager == nullptr || receive == nullptr) return 2;
    const auto name = static_cast<const android::AssetManager2*>(manager)->GetResourceName(id);
    if (!name.has_value()) return 1;
    return SendName(name->type, name->type16, name->type_len, receive, context);
}

// ABI-INTEROP: NativeGetResourceEntryName
extern "C" int32_t native_resource_manager_resource_entry_name(const void* manager,
        uint32_t id, NativeResourceNameUnits receive, void* context) {
    if (manager == nullptr || receive == nullptr) return 2;
    const auto name = static_cast<const android::AssetManager2*>(manager)->GetResourceName(id);
    if (!name.has_value()) return 1;
    return SendName(name->entry, name->entry16, name->entry_len, receive, context);
}
