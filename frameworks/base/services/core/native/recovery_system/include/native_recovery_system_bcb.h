// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Verifies the build-produced uncrypt binary and init service definition. The setup call remains
// the runtime authority for ctl.start acceptance, socket availability, and protocol completion.
int32_t native_recovery_bcb_ensure_ready(char* error, size_t error_size);

// Runs RecoverySystemService's serialized setup-bcb socket protocol. The init-managed uncrypt
// process remains the only writer and persists through libbootloader_message before replying 100.
int32_t native_recovery_setup_bcb(const char* command, char* error, size_t error_size);

#ifdef __cplusplus
}
#endif
