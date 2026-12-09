// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

// Enables fs-verity with the same SHA-256/4 KiB parameters used by Android 14 VerityUtils.
// Returns zero on success or a positive errno value on failure.
extern "C" int native_package_enable_fsverity(int fd);

// Applies the loaded Android SELinux file-context policy recursively. Returns zero or errno.
extern "C" int native_package_restorecon_recursive(const char* path);
