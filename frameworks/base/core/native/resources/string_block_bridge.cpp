/* SPDX-License-Identifier: Apache-2.0 */
#include "native_resources/string_block.h"
#include <androidfw/ApkAssets.h>
#include <androidfw/LoadedArsc.h>
#include <androidfw/ResourceTypes.h>
#include <cstring>
// Existing shared platform-string language boundary, also used by original
// no-VM libcore and Parcel. Same NewStringUTF validation/decoder/reporter.
extern "C" size_t native_string_utf_length(const char* input);
extern "C" size_t native_platform_string_decode(const char* input, uint16_t* output);

// ABI-INTEROP: android_content_StringBlock_nativeCreate
extern "C" void* native_string_block_create(const uint8_t* data, size_t length) {
    auto* pool = new android::ResStringPool(data, length, true);
    if (pool == nullptr || pool->getError() != android::NO_ERROR) {
        delete pool;
        return nullptr;
    }
    return pool;
}
// ABI-INTEROP: android_content_StringBlock_nativeDestroy
extern "C" void native_string_block_destroy(void* pool) {
    delete static_cast<android::ResStringPool*>(pool);
}
// ABI-INTEROP: android_content_StringBlock_nativeGetSize
extern "C" int32_t native_string_block_size(const void* value) {
    return static_cast<const android::ResStringPool*>(value)->size();
}
// ABI-INTEROP: android_content_StringBlock_nativeGetString
extern "C" int32_t native_string_block_string(const void* value, int32_t index,
        NativeStringBlockAllocate allocate, void* context) {
    const auto* pool = static_cast<const android::ResStringPool*>(value);
    if (auto string8 = pool->string8At(index); string8.has_value()) {
        // Original NewStringUTF consumes a NUL-terminated input, not the pool's
        // stored byte length. Reuse its exact shared VisitUtf8Chars pass and
        // decoder, including truncated '?' and 4-byte/modified sequences.
        const size_t count = native_string_utf_length(string8->data());
        uint16_t* output = allocate(context, count);
        if (output == nullptr) return -2;
        native_platform_string_decode(string8->data(), output);
        return 1;
    }
    auto string = pool->stringAt(index);
    if (android::IsIOError(string)) return 0;
    if (!string.has_value()) return -1;
    uint16_t* output = allocate(context, string->size());
    if (output == nullptr) return -2;
    memcpy(output, string->data(), string->size() * sizeof(char16_t));
    return 1;
}
// ABI-INTEROP: android_content_StringBlock_nativeGetStyle
extern "C" bool native_string_block_style(const void* value, int32_t index,
        NativeStringBlockStyle emit, void* context) {
    const auto* pool = static_cast<const android::ResStringPool*>(value);
    auto spans = pool->styleAt(index);
    if (!spans.has_value()) return false;
    int count = 0;
    auto position = *spans;
    while (true) {
        if (!position) return false;
        if (position->name.index == android::ResStringPool_span::END) break;
        ++count;
        ++position;
    }
    if (count == 0) return false;
    // Same original flat name/start/end int-array copy, after physical incfs
    // availability has been checked. No markup interpretation lives here.
    static_assert(sizeof(android::ResStringPool_span) == 3 * sizeof(int32_t));
    return emit(context, reinterpret_cast<const int32_t*>((*spans).unsafe_ptr()), count * 3);
}
// ABI-INTEROP: NativeGetStringBlock
extern "C" const void* native_apk_assets_string_pool(const void* value) {
    const auto* assets = static_cast<const android::ApkAssets*>(value);
    return assets->GetLoadedArsc()->GetStringPool();
}
// ABI-INTEROP: NativeIsUpToDate
extern "C" bool native_apk_assets_is_up_to_date(const void* value) {
    const auto* assets = static_cast<const android::ApkAssets*>(value);
    return assets->IsUpToDate();
}
