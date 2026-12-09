// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Exclusive borrowed field of the same live Intent. Replaces flags; does not OR old flags.
void native_intent_set_flags(int32_t* current_flags, int32_t flags);

#ifdef __cplusplus
}
#endif
