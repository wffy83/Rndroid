// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdbool.h>
#include <stdint.h>
#include <android/binder_parcel.h>

#ifdef __cplusplus
extern "C" {
#endif

// Scratch parcels use the existing complete Shortcut owner Binder value projection. Inputs
// are positioned at the snapshot; outputs are empty and writable. Handles borrow only for
// the synchronous call. Null returns success; non-null transfers one original Runtime failure.
bool native_shortcut_info_is_immutable(int32_t flags);
void* native_shortcut_info_get_id(AParcel* snapshot, AParcel* output);
void* native_shortcut_info_get_intent(AParcel* snapshot, AParcel* output);

#ifdef __cplusplus
}
#endif
