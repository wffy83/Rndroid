// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <stdint.h>
typedef struct { void *address; int32_t code; const char *message; } NativeDeflaterInit;
typedef struct {
    int32_t code, consumed, produced;
    uint8_t finished;
    const char *message;
} NativeDeflaterStep;
NativeDeflaterInit native_deflater_init(int32_t level, int32_t strategy, uint8_t nowrap);
NativeDeflaterStep native_deflater_step(void *address, const uint8_t *input,
    int32_t input_length, uint8_t *output, int32_t output_length, uint8_t finish);
int32_t native_deflater_end(void *address);
