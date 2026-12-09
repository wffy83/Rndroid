/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_typeface.h"
#include <hwui/Typeface.h>
#include "jni/FontUtils.h"
#include <minikin/FontFamily.h>
#include <minikin/SystemFonts.h>
#include <unordered_map>
#include <string>
#include <vector>
#include <algorithm>

namespace android {
// Same resident Minikin factory used by the original serializers. This does
// not invoke JNI or construct an alternate font/cache owner.
void initializeTypefaceSerializationFactory();
}

namespace {
NativeTypefaceResult result(android::Typeface* face) {
    // Java's constructor checks null before querying these immutable native fields.
    return {face, face == nullptr ? 0 : static_cast<int32_t>(face->fAPIStyle),
            face == nullptr ? 0 : static_cast<int32_t>(face->fStyle.weight())};
}
}

// ABI-INTEROP: Typeface_createFromTypefaceWithVariation
NativeTypefaceResult native_hwui_typeface_create_variation(const void* base,
        const uint32_t* tags, const float* values, size_t count) {
    std::vector<minikin::FontVariation> variations;
    variations.reserve(count);
    for (size_t i = 0; i < count; ++i) variations.push_back({tags[i], values[i]});
    return result(android::Typeface::createFromTypefaceWithVariation(
            const_cast<android::Typeface*>(static_cast<const android::Typeface*>(base)), variations));
}
// ABI-INTEROP: Typeface_getSupportedAxes
size_t native_hwui_typeface_supported_axis_count(const void* value) {
    return static_cast<const android::Typeface*>(value)->fFontCollection->getSupportedAxesCount();
}
// ABI-INTEROP: Typeface_getSupportedAxes
void native_hwui_typeface_supported_axes(const void* value, int32_t* axes) {
    const auto& collection = static_cast<const android::Typeface*>(value)->fFontCollection;
    const size_t count = collection->getSupportedAxesCount();
    for (size_t i = 0; i < count; ++i) axes[i] = collection->getSupportedAxisAt(i);
    std::sort(axes, axes + count);
}

// API: M:android.graphics.Typeface#create(android.graphics.Typeface,int)
extern "C" NativeTypefaceResult native_hwui_typeface_create_relative(const void* base,
                                                                    int32_t style) {
    auto* family = const_cast<android::Typeface*>(static_cast<const android::Typeface*>(base));
    auto* face = android::Typeface::createRelative(family, static_cast<android::Typeface::Style>(style));
    // Preserve the original JNI closest-style retries, not a Skia substitute or new default.
    if (face == nullptr) {
        face = android::Typeface::createRelative(
                family, static_cast<android::Typeface::Style>(style ^ android::Typeface::kItalic));
    }
    for (int i = 0; face == nullptr && i < 4; ++i) {
        face = android::Typeface::createRelative(family, static_cast<android::Typeface::Style>(i));
    }
    return result(face);
}

// API: M:android.graphics.Typeface#create(android.graphics.Typeface,int,boolean)
extern "C" NativeTypefaceResult native_hwui_typeface_create_weighted(const void* base,
                                                                    int32_t weight, bool italic) {
    return result(android::Typeface::createAbsolute(
            const_cast<android::Typeface*>(static_cast<const android::Typeface*>(base)), weight, italic));
}

// API: M:android.graphics.Typeface#create(android.graphics.Typeface,int), M:android.graphics.Typeface#create(android.graphics.Typeface,int,boolean)
extern "C" void native_hwui_typeface_destroy(void* face) {
    // Same Typeface allocator and immutable FontCollection as both public result writers.
    delete static_cast<android::Typeface*>(face);
}

// ABI-INTEROP: Typeface_createFromArray
extern "C" NativeTypefaceResult native_hwui_typeface_create_from_families(
        const void* const* families, size_t count) {
    std::vector<std::shared_ptr<minikin::FontFamily>> nativeFamilies;
    nativeFamilies.reserve(count);
    for (size_t i = 0; i < count; ++i) {
        nativeFamilies.push_back(
                static_cast<const android::FontFamilyWrapper*>(families[i])->family);
    }
    return result(android::Typeface::createFromFamilies(std::move(nativeFamilies),
            android::RESOLVE_BY_FONT_TABLE, android::RESOLVE_BY_FONT_TABLE, nullptr));
}

// ABI-INTEROP: Typeface_createWeightAlias
extern "C" NativeTypefaceResult native_hwui_typeface_create_weight_alias(
        const void* base, int32_t weight) {
    return result(android::Typeface::createWithDifferentBaseWeight(
            const_cast<android::Typeface*>(static_cast<const android::Typeface*>(base)), weight));
}

// ABI-INTEROP: Typeface_setDefault
extern "C" void native_hwui_typeface_set_default(const void* face) {
    const auto* typeface = static_cast<const android::Typeface*>(face);
    android::Typeface::setDefault(typeface);
    minikin::SystemFonts::registerDefault(typeface->fFontCollection);
}

// ABI-INTEROP: Typeface_registerGenericFamily
extern "C" void native_hwui_typeface_register_generic_family(
        const uint8_t* name, size_t length, const void* face) {
    const std::string familyName(reinterpret_cast<const char*>(name), length);
    minikin::SystemFonts::registerFallback(familyName.c_str(),
            static_cast<const android::Typeface*>(face)->fFontCollection);
}

// ABI-INTEROP: Typeface_writeTypefaces
size_t native_hwui_typeface_write(void* buffer, uint32_t position,
        const void* const* faces, size_t count) {
    android::initializeTypefaceSerializationFactory();
    if (buffer && reinterpret_cast<uintptr_t>(buffer) % minikin::BufferReader::kMaxAlignment) return 0;
    minikin::BufferWriter writer(buffer, position);
    std::vector<std::shared_ptr<minikin::FontCollection>> collections;
    std::unordered_map<std::shared_ptr<minikin::FontCollection>, size_t> indices;
    for (size_t i = 0; i < count; ++i) {
        const auto& collection = static_cast<const android::Typeface*>(faces[i])->fFontCollection;
        if (indices.emplace(collection, collections.size()).second) collections.push_back(collection);
    }
    minikin::FontCollection::writeVector(&writer, collections);
    writer.write<uint32_t>(count);
    for (size_t i = 0; i < count; ++i) {
        const auto* face = static_cast<const android::Typeface*>(faces[i]);
        writer.write<uint32_t>(indices.find(face->fFontCollection)->second);
        face->fStyle.writeTo(&writer);
        writer.write<android::Typeface::Style>(face->fAPIStyle);
        writer.write<int>(face->fBaseWeight);
    }
    return writer.size();
}

// ABI-INTEROP: Typeface_readTypefaces
bool native_hwui_typeface_read(const void* buffer, uint32_t position, void* context,
        bool (*emit)(void*, NativeTypefaceResult)) {
    android::initializeTypefaceSerializationFactory();
    if (!buffer || reinterpret_cast<uintptr_t>(buffer) % minikin::BufferReader::kMaxAlignment) return false;
    minikin::BufferReader reader(buffer, position);
    auto collections = minikin::FontCollection::readVector(&reader);
    const uint32_t count = reader.read<uint32_t>();
    for (uint32_t i = 0; i < count; ++i) {
        auto* face = new android::Typeface;
        face->fFontCollection = collections[reader.read<uint32_t>()];
        face->fStyle = minikin::FontStyle(&reader);
        face->fAPIStyle = reader.read<android::Typeface::Style>();
        face->fBaseWeight = reader.read<int>();
        if (!emit(context, result(face))) { delete face; return false; }
    }
    return true;
}

// ABI-INTEROP: Typeface_addFontCollection
void native_hwui_typeface_add_font_collection(const void* face) {
    auto collection = static_cast<const android::Typeface*>(face)->fFontCollection;
    minikin::SystemFonts::addFontMap(std::move(collection));
}
