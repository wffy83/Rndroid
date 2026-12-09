// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <native_resources/resource_size_configurations.h>
#include <androidfw/AssetManager2.h>

// ABI-INTEROP: GetSizeAndUiModeConfigurations, NativeGetSizeConfigurations
extern "C" bool native_resource_manager_size_configurations(const void* manager,
        void (*receive)(void*, const NativeResourceSizeConfiguration*), void* context) {
    auto configurations = static_cast<const android::AssetManager2*>(manager)->
            GetResourceConfigurations(true /*exclude_system*/, false /*exclude_mipmap*/);
    if (!configurations.has_value()) return false;
    for (const android::ResTable_config& configuration : *configurations) {
        const NativeResourceSizeConfiguration value = {
            configuration.smallestScreenWidthDp, configuration.screenWidthDp,
            configuration.screenHeightDp, configuration.screenLayout, configuration.uiMode,
        };
        receive(context, &value);
    }
    return true;
}
