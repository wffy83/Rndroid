// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <gui/SurfaceComposerClient.h>
#include <gui/SurfaceControl.h>
#include <cstdint>

// ABI-INTEROP: nativeSetBackgroundBlurRadius
extern "C" void native_surface_control_transaction_background_blur(
        void* transaction, void* surface, int32_t radius) {
    static_cast<android::SurfaceComposerClient::Transaction*>(transaction)
        ->setBackgroundBlurRadius(static_cast<android::SurfaceControl*>(surface), radius);
}
// ABI-INTEROP: nativeSetEarlyWakeupStart, nativeSetEarlyWakeupEnd
extern "C" void native_surface_control_transaction_early_wakeup(void* transaction, bool start) {
    auto* same = static_cast<android::SurfaceComposerClient::Transaction*>(transaction);
    if (start) same->setEarlyWakeupStart();
    else same->setEarlyWakeupEnd();
}
