/*
 * Copyright 2026 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 */

#include <android/binder_ibinder.h>
#include <android/binder_libbinder.h>
#include <binder/Binder.h>

extern "C" binder_status_t native_settings_provider_set_binder_extension(AIBinder* binder,
                                                                         AIBinder* extension) {
    const binder_status_t status = AIBinder_setExtension(binder, extension);
    if (status != STATUS_INVALID_OPERATION) {
        return status;
    }

    // AOSP's legacy DeviceConfigService is a platform BBinder rather than an AIDL/NDK class.
    // Its NDK view is therefore an ABpBinder even while the underlying object is local. Attach to
    // that one local BBinder so publication and extension discovery retain identical lifetime.
    android::sp<android::IBinder> platform = AIBinder_toPlatformBinder(binder);
    android::BBinder* local = platform != nullptr ? platform->localBinder() : nullptr;
    if (local == nullptr) {
        return STATUS_INVALID_OPERATION;
    }
    local->setExtension(AIBinder_toPlatformBinder(extension));
    return STATUS_OK;
}
