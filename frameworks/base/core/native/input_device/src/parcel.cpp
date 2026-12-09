/*
 * Copyright (C) 2026 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *      http://www.apache.org/licenses/LICENSE-2.0
 */
#include <android/binder_libbinder.h>
#include <android/input.h>
#include <binder/Parcel.h>
#include <input/KeyCharacterMap.h>
#include <memory>
#include <new>

namespace {
// The same native KeyCharacterMap ownership as android_view_KeyCharacterMap.cpp.
// InputDevice's Java fields and ranges are owned by Rust, not mirrored here.
struct KeyCharacterMapPeer {
    int32_t deviceId;
    std::shared_ptr<android::KeyCharacterMap> map;
};
}

// ABI-INTEROP: nativeReadFromParcel
extern "C" void* native_framework_input_key_character_map_read(void* borrowedParcel) {
    auto* parcel = AParcel_viewPlatformParcel(static_cast<AParcel*>(borrowedParcel));
    if (!parcel) return nullptr;
    const int32_t deviceId = parcel->readInt32();
    if (parcel->errorCheck()) return nullptr;
    std::shared_ptr<android::KeyCharacterMap> map;
    if (parcel->readBool()) {
        map = android::KeyCharacterMap::readFromParcel(parcel);
        if (!map) return nullptr;
    }
    return new (std::nothrow) KeyCharacterMapPeer{deviceId, std::move(map)};
}

// ABI-INTEROP: nativeDispose
extern "C" void native_framework_input_key_character_map_release(void* map) {
    delete static_cast<KeyCharacterMapPeer*>(map);
}

// ABI-INTEROP: nativeGetFallbackAction
extern "C" bool native_framework_input_key_character_map_fallback(const void* borrowedMap,
        int32_t keyCode, int32_t metaState, int32_t* outKeyCode, int32_t* outMetaState) {
    const auto* peer = static_cast<const KeyCharacterMapPeer*>(borrowedMap);
    android::KeyCharacterMap::FallbackAction action;
    if (!peer->map || !peer->map->getFallbackAction(keyCode, metaState, &action)) {
        return false;
    }
    *outKeyCode = action.keyCode;
    *outMetaState = action.metaState;
    return true;
}

// ABI-INTEROP: nativeGetKeyboardType
extern "C" int32_t native_framework_input_key_character_map_keyboard_type(const void* borrowedMap) {
    const auto* peer = static_cast<const KeyCharacterMapPeer*>(borrowedMap);
    return peer->map ? static_cast<int32_t>(peer->map->getKeyboardType()) : 0;
}

// ABI-INTEROP: nativeGetCharacter
extern "C" uint16_t native_framework_input_key_character_map_get_character(const void* borrowedMap,
        int32_t keyCode, int32_t metaState) {
    const auto* peer = static_cast<const KeyCharacterMapPeer*>(borrowedMap);
    return peer->map ? peer->map->getCharacter(keyCode, metaState) : 0;
}

// ABI-INTEROP: nativeGetDisplayLabel, nativeGetNumber, nativeGetCharacter
extern "C" bool native_framework_input_key_character_map_get_key_data(const void* borrowedMap,
        int32_t keyCode, uint16_t* output) {
    const auto& map = static_cast<const KeyCharacterMapPeer*>(borrowedMap)->map;
    if (!map) return false;
    const char16_t label = map->getDisplayLabel(keyCode);
    if (label == 0) return false;
    output[0] = label;
    output[1] = map->getNumber(keyCode);
    output[2] = map->getCharacter(keyCode, 0);
    output[3] = map->getCharacter(keyCode, AMETA_SHIFT_ON);
    output[4] = map->getCharacter(keyCode, AMETA_ALT_ON);
    output[5] = map->getCharacter(keyCode, AMETA_ALT_ON | AMETA_SHIFT_ON);
    return true;
}
