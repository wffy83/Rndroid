// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android/binder_libbinder.h>
#include <binder/Binder.h>

// Original SystemVibratorManager.mToken = new Binder(): no service or polling thread.
extern "C" AIBinder* native_vibrator_manager_new_token() {
    return AIBinder_fromPlatformBinder(android::sp<android::BBinder>::make());
}
