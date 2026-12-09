/* Copyright (C) 2006 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#pragma once
#include <inttypes.h>
#include <log/log.h>
#include <signal.h>

// Original android_util_Process.cpp implementation, shared by JNI and Native callers.
// No process registry, identity change or errno-to-exception conversion.
inline void android_process_send_signal(int32_t pid, int32_t sig) {
    if (pid > 0) {
        __android_log_print(ANDROID_LOG_INFO, "Process",
                            "Sending signal. PID: %" PRId32 " SIG: %" PRId32, pid, sig);
        kill(pid, sig);
    }
}
