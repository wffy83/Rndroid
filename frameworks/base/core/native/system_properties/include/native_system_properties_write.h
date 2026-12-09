// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <stdint.h>

// Null exception is success. Otherwise transfers one shared immutable Throwable reference;
// kind 1 is IllegalArgumentException, kind 2 RuntimeException. Adoption/release uses the
// matching SystemProperties write/Throwable ABI, never free() or a caller-owned destructor.
typedef struct native_system_properties_write_result {
    void* exception;
    uint8_t kind;
} native_system_properties_write_result;
