// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Framework's nullable keys and nested reference semantics stay in its Rust adapter.
// Non-null scalar storage uses the existing libbinder PersistableBundle implementation.
#include <binder/PersistableBundle.h>
#include <android/binder_libbinder.h>
#include <utils/String16.h>
#include <cstring>

using android::String16;
using android::os::PersistableBundle;

static String16 keyFor(const uint16_t* key, size_t length) {
    // Internal discriminant keeps Java's null key distinct from the empty String key.
    String16 result(key == nullptr ? u"0" : u"1");
    if (key != nullptr) result.append(reinterpret_cast<const char16_t*>(key), length);
    return result;
}

extern "C" void* native_persistable_values_new() { return new PersistableBundle; }
extern "C" void* native_persistable_values_copy(const void* value) {
    return new PersistableBundle(*static_cast<const PersistableBundle*>(value));
}
extern "C" void native_persistable_values_drop(void* value) {
    delete static_cast<PersistableBundle*>(value);
}
extern "C" void native_persistable_values_erase(void* value, const uint16_t* key, size_t length) {
    static_cast<PersistableBundle*>(value)->erase(keyFor(key, length));
}
extern "C" void native_persistable_values_put(void* value, const uint16_t* key, size_t length,
        int32_t tag, int64_t bits, const uint16_t* text, size_t textLength) {
    auto& bundle = *static_cast<PersistableBundle*>(value);
    auto name = keyFor(key, length);
    switch (tag) {
        case 0: bundle.putString(name, String16(reinterpret_cast<const char16_t*>(text), textLength)); break;
        case 1: bundle.putInt(name, static_cast<int32_t>(bits)); break;
        case 6: bundle.putLong(name, bits); break;
        case 8: { double number; std::memcpy(&number, &bits, sizeof(number)); bundle.putDouble(name, number); break; }
        case 9: bundle.putBoolean(name, bits != 0); break;
    }
}
extern "C" int64_t native_persistable_values_get(const void* value, const uint16_t* key,
        size_t length, int32_t tag, void* context,
        void (*text)(void*, const uint16_t*, size_t)) {
    const auto& bundle = *static_cast<const PersistableBundle*>(value);
    auto name = keyFor(key, length);
    switch (tag) {
        case 0: { String16 result; bundle.getString(name, &result);
            text(context, reinterpret_cast<const uint16_t*>(result.string()), result.size()); return 0; }
        case 1: { int32_t result = 0; bundle.getInt(name, &result); return result; }
        case 6: { int64_t result = 0; bundle.getLong(name, &result); return result; }
        case 8: { double number = 0; bundle.getDouble(name, &number);
            int64_t bits; std::memcpy(&bits, &number, sizeof(bits)); return bits; }
        case 9: { bool result = false; bundle.getBoolean(name, &result); return result; }
        default: return 0; // Private ABI: Rust supplies a tag retained with this exact key.
    }
}

extern "C" int32_t native_persistable_value_write(const void* value, const uint16_t* key,
        size_t length, int32_t tag, AParcel* parcel) {
    return static_cast<const PersistableBundle*>(value)->writeValueToParcel(
            AParcel_viewPlatformParcel(parcel), keyFor(key, length), tag);
}
extern "C" int32_t native_persistable_value_read(void* value, const uint16_t* key,
        size_t length, int32_t tag, const AParcel* parcel) {
    auto& bundle = *static_cast<PersistableBundle*>(value);
    const auto name = keyFor(key, length);
    bundle.erase(name);
    return bundle.readValueFromParcel(AParcel_viewPlatformParcel(parcel), name, tag);
}
