// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#ifdef __cplusplus
extern "C" {
#endif
// Selected System static-initializer segment. Caller must have established the original
// shared main Thread and verified both startup encoding properties are absent. This is
// not an explicit-charset fallback or a full System/readiness initialization API.
// Constructs FIS(in), FOS(out), FOS(err), then publishes 128-byte stdin/out/err buffers in order.
void native_system_streams_initialize_defaults(void);
#ifdef __cplusplus
}
#endif
