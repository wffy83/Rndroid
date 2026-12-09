/* Copyright (C) 2006 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#include "process_signal.h"
extern "C" void native_process_send_signal(int32_t pid, int32_t sig) {
    android_process_send_signal(pid, sig);
}
// ABI-INTEROP: android_os_Process_sendSignalQuiet
extern "C" void native_process_send_signal_quiet(int32_t pid, int32_t sig) {
    if (pid > 0) { kill(pid, sig); }
}
