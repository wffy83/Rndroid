// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <utils/misc.h>

extern "C" void native_system_properties_call_callbacks();
// ABI-INTEROP: SystemProperties_add_change_callback
extern "C" void native_system_properties_install_callback() {
    // Original SystemProperties JNI priority; this is the existing libutils callback list.
    android::add_sysprop_change_callback(native_system_properties_call_callbacks, -10000);
}
// ABI-INTEROP: SystemProperties_report_sysprop_change
extern "C" void native_system_properties_report_native() {
    android::report_sysprop_change();
}
