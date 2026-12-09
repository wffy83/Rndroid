// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original VMRuntime_getSdkVersionNative's mature property read. No VM is recreated here.
#include <android-base/properties.h>
#include <stdint.h>

// ABI-INTEROP: VMRuntime_getSdkVersionNative
extern "C" int32_t native_vm_runtime_sdk_version_read() {
    return android::base::GetIntProperty<int32_t>("ro.build.version.sdk", 0);
}
