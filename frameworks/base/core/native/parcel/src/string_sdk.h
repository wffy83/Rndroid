// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once

#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>

struct AParcel;

#ifdef __cplusplus
extern "C" {
#endif

// Synchronous borrowed result of Parcel.readString(). Null and the complete UTF-16
// code-unit range are separate. The AParcel and this range stay owned by the caller;
// the receiver must copy before returning and must not release either object.
typedef void (*NativeParcelStringReceiver)(void*, const uint16_t*, size_t, bool);

// Consumes precisely the original readString16Inplace operation at the current position.
void native_parcel_sdk_read_string(const struct AParcel*, void*, NativeParcelStringReceiver);

#ifdef __cplusplus
}
#endif
