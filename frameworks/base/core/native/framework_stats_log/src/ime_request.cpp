// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <cstdint>
#include <statslog.h>

// ABI-INTEROP: stats_write
extern "C" void native_framework_stats_log_ime_request_finished(
        int32_t uid, int64_t duration, int32_t type, int32_t status,
        int32_t reason, int32_t origin, int32_t phase) {
    // Generated IME_REQUEST_FINISHED preserves the original uid annotation,
    // field order, atom schema and statistics encoder/writer.
    (void)android::util::stats_write(android::util::IME_REQUEST_FINISHED,
            uid, duration, type, status, reason, origin, phase);
}
