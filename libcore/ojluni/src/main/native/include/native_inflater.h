/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#pragma once
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct NativeInflaterInit {
    void *address;
    /* 0 success; 1 allocation; 2 original internal error. */
    int32_t code;
    const char *message;
} NativeInflaterInit;
typedef struct NativeInflaterStep {
    /* 0 success; 1 data format; 2 allocation; 3 original internal error. */
    int32_t code;
    int32_t consumed;
    int32_t produced;
    /* These bits SET the original fields; absence does not clear old fields. */
    uint8_t finished;
    uint8_t need_dictionary;
    const char *message;
} NativeInflaterStep;
/* Original C peers only. The Rust Inflater owner must supply zsRef locking,
   ensureOpen/argument gates, retained input, accounting and CloseGuard("end"). */
NativeInflaterInit native_inflater_init(uint8_t nowrap);
/* Input/output spans have already passed original Java bounds checks. Output
   is non-null even at size zero; input may be null only for zero available bytes.
   Message pointers are immutable original zlib diagnostics. */
NativeInflaterStep native_inflater_step(void *address, const uint8_t *input, int32_t input_length,
                                        uint8_t *output, int32_t output_length);
/* 0 success; 1 original InternalError. end frees only on the original success branch. */
int32_t native_inflater_reset(void *address);
int32_t native_inflater_end(void *address);
#ifdef __cplusplus
}
#endif
