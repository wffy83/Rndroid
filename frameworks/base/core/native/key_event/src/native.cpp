// Copyright (C) 2010, 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <input/Input.h>
#include <array>
#include <cstdint>
#include <cstring>

// The original fromNative parameters. The Java fields live in the Rust KeyEvent;
// this record only copies the borrowed mature InputConsumer event synchronously.
struct NativeKeyFields {
    int32_t id, deviceId, source, displayId;
    uint8_t hmac[32];
    int32_t action, flags, keyCode, scanCode, metaState, repeatCount;
    int64_t downTime, eventTime;
};
// ABI-INTEROP: android_view_KeyEvent_fromNative
extern "C" void native_key_event_from_native(const void* borrowed, NativeKeyFields* output) {
    const auto& event = *static_cast<const android::KeyEvent*>(borrowed);
    output->id = event.getId();
    output->deviceId = event.getDeviceId();
    output->source = event.getSource();
    output->displayId = event.getDisplayId();
    std::memcpy(output->hmac, event.getHmac().data(), sizeof(output->hmac));
    output->action = event.getAction();
    output->flags = event.getFlags();
    output->keyCode = event.getKeyCode();
    output->scanCode = event.getScanCode();
    output->metaState = event.getMetaState();
    output->repeatCount = event.getRepeatCount();
    output->downTime = event.getDownTime();
    output->eventTime = event.getEventTime();
}
// ABI-INTEROP: android_view_KeyEvent_nativeKeyCodeToString
extern "C" const char* native_key_event_key_code_label(int32_t code) {
    return android::KeyEvent::getLabel(code);
}

// ABI-INTEROP: android_view_KeyEvent_nativeNextId
extern "C" int32_t native_key_event_next_id() {
    return static_cast<int32_t>(android::InputEvent::nextId());
}

// ABI-INTEROP: android_view_KeyEvent_toNative
extern "C" void* native_key_event_to_native(const NativeKeyFields* fields) {
    std::array<uint8_t, 32> hmac;
    std::memcpy(hmac.data(), fields->hmac, hmac.size());
    auto* key = new android::KeyEvent();
    key->initialize(fields->id, fields->deviceId, fields->source, fields->displayId,
                    hmac, fields->action, fields->flags, fields->keyCode, fields->scanCode,
                    fields->metaState, fields->repeatCount, fields->downTime, fields->eventTime);
    return key;
}

// ABI-INTEROP: android_view_KeyEvent_toNative
extern "C" void native_key_event_release_native(void* event) {
    delete static_cast<android::KeyEvent*>(event);
}
