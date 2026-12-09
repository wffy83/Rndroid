// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original ResultReceiver.send's remote Binder language seam, not another Shell service.
#include <android/binder_libbinder.h>
#include <binder/IResultReceiver.h>
#include <cstdint>

// ABI-INTEROP: android::BpResultReceiver::send
extern "C" void native_activity_manager_hang_send_result(AIBinder* receiver, int32_t result) {
    if (receiver == nullptr) return;
    const auto target = android::IResultReceiver::asInterface(AIBinder_toPlatformBinder(receiver));
    if (target != nullptr) target->send(result); // original nullable Bundle, oneway, remote failure ignored
}
