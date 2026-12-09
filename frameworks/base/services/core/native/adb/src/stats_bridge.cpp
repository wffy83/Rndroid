// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>

#include <openssl/evp.h>

#include <cstddef>
#include <cstdint>

extern "C" void native_adb_connection_changed_stats_write(
        int64_t last_connection_time_millis, int64_t auth_window_millis, int32_t state,
        bool always_allow) {
    (void)::android::util::stats_write(::android::util::ADB_CONNECTION_CHANGED,
                                       last_connection_time_millis, auth_window_millis, state,
                                       always_allow);
}

extern "C" bool native_adb_md5(const uint8_t* data, size_t length, uint8_t* digest) {
    if ((data == nullptr && length != 0) || digest == nullptr) {
        return false;
    }
    unsigned int digest_length = 0;
    return EVP_Digest(data, length, digest, &digest_length, EVP_md5(), nullptr) == 1 &&
            digest_length == 16;
}
