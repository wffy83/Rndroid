// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Process.setArgV0/myProcessName, for the actual UTF-8 Native startup-name inputs.
#pragma once
#include <stddef.h>
#include <stdint.h>
extern "C" int32_t native_process_set_arg_v0(const uint8_t* name, size_t length);
