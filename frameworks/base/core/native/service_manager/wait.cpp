// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#include <android/binder_libbinder.h>
#include <binder/IServiceManager.h>
#include <stdint.h>
#include <utils/String16.h>

// Original core/jni/android_os_ServiceManager.cpp, without its VM conversions.
// This stateless boundary is separate from the Framework cache/proxy bridge: clients
// must not pull that owner's private context/publication functions into their artifacts.
// The mature libbinder owner retains all notifications, retry policy and Binder state.
// ABI-INTEROP: android_os_ServiceManager_waitForServiceNative, AIBinder_fromPlatformBinder
extern "C" AIBinder* native_service_manager_wait(const uint16_t* name, size_t length) {
    // Copy before blocking, as JNI did before ReleaseStringCritical. Preserve NUL and
    // lone surrogates here; the original libbinder String8 conversion remains unchanged.
    const android::String16 spelling(length == 0 ? u"" : reinterpret_cast<const char16_t*>(name),
                                     length);
    return AIBinder_fromPlatformBinder(android::defaultServiceManager()->waitForService(spelling));
}
