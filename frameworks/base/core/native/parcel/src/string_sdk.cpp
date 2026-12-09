// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include "string_sdk.h"

#include <android/binder_libbinder.h>
#include <binder/Parcel.h>

// API: M:android.os.Parcel#readString()
extern "C" void native_parcel_sdk_read_string(const AParcel* input, void* output,
                                               NativeParcelStringReceiver receive) {
    // The original JNI body returns null for a null native pointer. Otherwise, use
    // the same mature read: object-range validation, terminator/logging, position and
    // null/malformed behavior stay in Parcel. No UTF-8 conversion or new status branch.
    const android::Parcel* parcel = input == nullptr ? nullptr : AParcel_viewPlatformParcel(input);
    size_t length = 0;
    const char16_t* value = parcel == nullptr ? nullptr : parcel->readString16Inplace(&length);
    receive(output, reinterpret_cast<const uint16_t*>(value), value == nullptr ? 0 : length,
            value != nullptr);
}
