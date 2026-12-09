// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <memory>

namespace android {
class ApkAssets;
}

// The original ApkAssets owner shared by ResourcesManager and the native asset graph.
using NativeApkAssetsHandle = std::shared_ptr<android::ApkAssets>;
