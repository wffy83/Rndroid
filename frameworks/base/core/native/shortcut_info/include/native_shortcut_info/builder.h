// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <android/binder_parcel.h>
#ifdef __cplusplus
extern "C" {
#endif
/* Null return is success; a non-null return transfers the existing owned CallbackFailure.
 * Context is the borrowed native_application_abi::Context C view, never a Rust object ABI.
 * All UTF-16 views and scratch AParcels are borrowed for the synchronous call only. */
void* native_shortcut_info_builder_new(const uint16_t*, size_t, bool);
void* native_shortcut_info_builder_set_intent(AParcel*, AParcel*);
void* native_shortcut_info_builder_build(const void*, const uint16_t*, size_t, bool,
                                       AParcel*, AParcel*);
#ifdef __cplusplus
}
#endif
