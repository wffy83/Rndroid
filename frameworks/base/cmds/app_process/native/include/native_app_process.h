// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Internal Framework entry, not an application SDK. Called only on the specialized Zygote child
// main thread, after process naming and before Binder/Looper initialization. All pointers remain
// valid for entry; argv contains seven launch options, with no program-name element.
// A pre-Binder initialization exception returns with the original peer failure pending.
// The launcher must detach the main Thread before the original outer process return.
void native_app_process_main(
        const char* expected_package, uint32_t argc, const char* const* argv);

#ifdef __cplusplus
}
#endif
