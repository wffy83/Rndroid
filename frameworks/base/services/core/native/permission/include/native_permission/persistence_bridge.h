// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdint.h>

// Enables fs-verity with the SHA-256/4 KiB parameters used by Android 14 VerityUtils.
// Returns zero on success or a positive errno value on failure.
extern "C" int32_t native_permission_enable_fsverity(int fd);
