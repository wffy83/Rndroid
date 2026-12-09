// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum NativeStagingApexSessionStateFlag {
    NATIVE_STAGING_APEX_UNKNOWN = 1U << 0,
    NATIVE_STAGING_APEX_VERIFIED = 1U << 1,
    NATIVE_STAGING_APEX_STAGED = 1U << 2,
    NATIVE_STAGING_APEX_ACTIVATED = 1U << 3,
    NATIVE_STAGING_APEX_REVERT_IN_PROGRESS = 1U << 4,
    NATIVE_STAGING_APEX_ACTIVATION_FAILED = 1U << 5,
    NATIVE_STAGING_APEX_SUCCESS = 1U << 6,
    NATIVE_STAGING_APEX_REVERTED = 1U << 7,
    NATIVE_STAGING_APEX_REVERT_FAILED = 1U << 8,
};

typedef void (*NativeStagingApexSessionCallback)(void* context, int32_t session_id,
                                                 uint32_t state_flags,
                                                 const char* crashing_native_process,
                                                 const char* error_message);

// Every operation reacquires apexservice through ServiceManager.waitForService, matching API-34
// ApexManager. String pointers passed to callbacks are valid only during the callback.
// Reads ApexManager's immutable API-34 implementation-selection fact. A missing or malformed
// `ro.apex.updatable` has the same false result as ApexProperties.updatable().orElse(false).
uint8_t native_staging_apex_is_supported();

int32_t native_staging_apex_ensure_ready(char* error_message, size_t error_message_size);

int32_t native_staging_apex_submit_session(int32_t session_id, const int32_t* child_session_ids,
                                           size_t child_session_count, int32_t rollback_id,
                                           uint8_t is_rollback, uint8_t has_rollback_enabled,
                                           char* error_message, size_t error_message_size);

int32_t native_staging_apex_mark_session_ready(int32_t session_id, char* error_message,
                                               size_t error_message_size);
int32_t native_staging_apex_get_session(int32_t session_id, void* context,
                                        NativeStagingApexSessionCallback callback,
                                        char* error_message, size_t error_message_size);
int32_t native_staging_apex_get_sessions(void* context, NativeStagingApexSessionCallback callback,
                                         char* error_message, size_t error_message_size);
int32_t native_staging_apex_abort_session(int32_t session_id, char* error_message,
                                          size_t error_message_size);
int32_t native_staging_apex_revert_active_sessions(char* error_message, size_t error_message_size);
int32_t native_staging_apex_mark_session_successful(int32_t session_id, char* error_message,
                                                    size_t error_message_size);
int32_t native_staging_apex_mark_boot_completed(char* error_message, size_t error_message_size);

#ifdef __cplusplus
}
#endif
