// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

// Original ZygoteInit sequence: catches only RuntimeException and preserves partial preload.
// False transfers no handle: its same failure is pending on the attached main Thread. The
// caller closes the server socket, then completes the existing legacy pending result.
bool native_zygote_preload_resources(void);

// Current Native preloaded-class initializers; false aborts startup before resources/fork.
bool native_zygote_preload_framework(void);

#ifdef __cplusplus
}
#endif
