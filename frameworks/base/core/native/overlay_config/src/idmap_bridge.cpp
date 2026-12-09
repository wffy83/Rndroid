// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_overlay_config/idmap_bridge.h"

#include <androidfw/PosixUtils.h>

#include <cstdio>
#include <sstream>
#include <string>
#include <unistd.h>
#include <utility>
#include <vector>

namespace {

using android::util::ExecuteBinary;

constexpr const char* kIdmap2Path = "/system/bin/idmap2";

int Fail(char* buffer, size_t size, const std::string& message) {
    if (buffer != nullptr && size > 0) {
        std::snprintf(buffer, size, "%s", message.c_str());
    }
    return -1;
}

}  // namespace

extern "C" int32_t native_overlay_config_create_framework_idmaps(
        const char* target_apk_path, const char* const* overlay_apk_paths,
        size_t overlay_apk_path_count, const char* const* policies, size_t policy_count,
        bool enforce_overlayable, NativeOverlayConfigIdmapPathCallback callback, void* context,
        char* error_buffer, size_t error_buffer_size) {
    if (target_apk_path == nullptr || target_apk_path[0] == '\0' ||
        overlay_apk_paths == nullptr || overlay_apk_path_count == 0 || policies == nullptr ||
        policy_count == 0 || callback == nullptr) {
        return Fail(error_buffer, error_buffer_size, "invalid framework idmap bridge arguments");
    }
    if (access(kIdmap2Path, X_OK) != 0) {
        return Fail(error_buffer, error_buffer_size,
                    "the required /system/bin/idmap2 binary is not executable");
    }

    std::vector<std::string> argv{
            kIdmap2Path,
            "create-multiple",
            "--target-apk-path",
            target_apk_path,
    };
    for (size_t index = 0; index < overlay_apk_path_count; ++index) {
        if (overlay_apk_paths[index] == nullptr || overlay_apk_paths[index][0] == '\0') {
            return Fail(error_buffer, error_buffer_size, "empty framework overlay APK path");
        }
        argv.emplace_back("--overlay-apk-path");
        argv.emplace_back(overlay_apk_paths[index]);
    }
    for (size_t index = 0; index < policy_count; ++index) {
        if (policies[index] == nullptr || policies[index][0] == '\0') {
            return Fail(error_buffer, error_buffer_size, "empty idmap policy");
        }
        argv.emplace_back("--policy");
        argv.emplace_back(policies[index]);
    }
    if (!enforce_overlayable) {
        argv.emplace_back("--ignore-overlayable");
    }

    const auto result = ExecuteBinary(argv);
    if (!result) {
        return Fail(error_buffer, error_buffer_size, "failed to execute /system/bin/idmap2");
    }
    if (result.status != 0) {
        return Fail(error_buffer, error_buffer_size,
                    std::string("idmap2 create-multiple failed: ") + result.stderr_str);
    }

    std::istringstream output(result.stdout_str);
    std::string path;
    while (std::getline(output, path)) {
        if (path.empty()) {
            return Fail(error_buffer, error_buffer_size,
                        "idmap2 create-multiple emitted an empty idmap path");
        }
        if (!callback(context, path.c_str())) {
            return Fail(error_buffer, error_buffer_size,
                        "framework idmap callback rejected idmap2 output");
        }
    }
    return 0;
}
