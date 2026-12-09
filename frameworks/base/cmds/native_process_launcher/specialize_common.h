// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <cstdint>
#include <string>
#include <sys/types.h>

namespace android::native_zygote {
void InitializeSecurity();
void SetUpSeccompFilter(uid_t uid);
bool InitializeStorage(std::string* error);
bool EnsureInAppMountNamespace(std::string* error);
bool MountEmulatedStorage(uid_t uid, int mount_mode, std::string* error);
bool SetInheritableCapabilities(uint64_t capabilities, std::string* error);
bool DropCapabilityBoundingSet(std::string* error);
bool SetCapabilities(uint64_t capabilities, std::string* error);
bool SetScheduler(bool top_app, std::string* error);
}  // namespace android::native_zygote
