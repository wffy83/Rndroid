// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_resources_manager/apk_assets.h"
#include <androidfw/ApkAssets.h>

// Stateless ownership adapters for the original mature androidfw ApkAssets implementation.
// Cache keys, lookup/refresh ordering and application-owned paths remain in Rust ResourcesManager.
extern "C" void* native_resources_manager_apk_open(const char* path, bool shared_library,
                                                  bool overlay, bool application_owned) {
    if (path == nullptr) return nullptr;
    android::package_property_t flags = 0;
    if (shared_library) flags |= android::PROPERTY_DYNAMIC;
    if (application_owned) flags |= android::PROPERTY_DISABLE_INCREMENTAL_HARDENING;
    auto assets = overlay ? android::ApkAssets::LoadOverlay(path, flags)
                          : android::ApkAssets::Load(path, flags);
    if (!assets) return nullptr;
    return new NativeApkAssetsHandle(std::move(assets));
}
extern "C" const void* native_resources_manager_apk_pointer(const void* strong) {
    return static_cast<const NativeApkAssetsHandle*>(strong)->get();
}
extern "C" void native_resources_manager_apk_release(void* strong) {
    delete static_cast<NativeApkAssetsHandle*>(strong);
}
