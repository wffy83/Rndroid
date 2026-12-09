/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_font.h"
#include "jni/fonts/Font.h"
#include "jni/FontUtils.h"
#include "SkData.h"
#include <minikin/Font.h>
#include <minikin/FontFamily.h>
#include <minikin/LocaleList.h>
#include <memory>
#include <string_view>
#include <string>
#include <vector>

namespace {
struct BufferRoot { void* owner; void (*release)(void*); };
void releaseBuffer(const void*, void* context) {
    std::unique_ptr<BufferRoot> root(static_cast<BufferRoot*>(context));
    root->release(root->owner);
}
NativeFontBuildResult fail(NativeFontBuildFailure throwFailure, const std::string& message) {
    return {nullptr, throwFailure(message.data(), message.size())};
}
}

// API: M:android.graphics.fonts.Font.Builder#build()
extern "C" NativeFontBuildResult native_hwui_font_build(NativeFontBuffer buffer,
        const char* path, const char* langTags, int32_t weight, bool italic, int32_t ttcIndex,
        const NativeFontAxis* axes, size_t axisCount, NativeFontBuildFailure throwFailure) {
    // One owned original ByteBuffer retention, including all failing validation paths.
    std::unique_ptr<void, void (*)(void*)> root(buffer.owner, buffer.release);
    std::vector<minikin::FontVariation> variations;
    variations.reserve(axisCount);
    for (size_t i = 0; i < axisCount; ++i) variations.emplace_back(axes[i].tag, axes[i].value);
    if (buffer.address == nullptr) return fail(throwFailure, "Not a direct buffer");
    if (buffer.capacity <= 0) return fail(throwFailure, "buffer size must not be zero or negative");
    auto* dataRoot = new BufferRoot{root.release(), buffer.release};
    sk_sp<SkData> data(SkData::MakeWithProc(buffer.address, buffer.capacity, releaseBuffer, dataRoot));
    // Reuse the mature original font parser/Skia/Minikin implementation and actual file data.
    auto minikinFont = android::fonts::createMinikinFontSkia(std::move(data),
            std::string_view(path), buffer.address, buffer.capacity, ttcIndex, variations);
    if (minikinFont == nullptr) {
        return fail(throwFailure,
                std::string("Failed to create internal object. maybe invalid font data. filePath ") + path);
    }
    auto font = minikin::Font::Builder(minikinFont).setWeight(weight)
            .setSlant(static_cast<minikin::FontStyle::Slant>(italic))
            .setLocaleListId(minikin::registerLocaleList(langTags)).build();
    return {new android::FontWrapper(std::move(font)), nullptr};
}

// API: M:android.graphics.fonts.Font.Builder#build()
extern "C" void native_hwui_font_destroy(void* font) {
    delete static_cast<android::FontWrapper*>(font);
}

// API: M:android.graphics.fonts.Font#getStyle()
extern "C" uint32_t native_hwui_font_get_packed_style(const void* value) {
    const auto& font = static_cast<const android::FontWrapper*>(value)->font;
    return font->style().weight()
            | (font->style().slant() == minikin::FontStyle::Slant::ITALIC ? 1u << 16 : 0);
}

// ABI-INTEROP: FontFamily_Builder_build
extern "C" NativeFontFamilyBuildResult native_hwui_font_family_build_system(
        const void* const* fonts, size_t count, const uint8_t* languages, size_t languageLength,
        int32_t variant, bool customFallback, bool defaultFallback,
        NativeFontBuildFailure throwFailure) {
    // The Java Builder's ordered list replaces only the JNI builder carrier. Retain
    // the same Minikin Font objects, exactly as FontFamily_Builder_addFont did.
    std::vector<std::shared_ptr<minikin::Font>> nativeFonts;
    nativeFonts.reserve(count);
    for (size_t i = 0; i < count; ++i) {
        nativeFonts.push_back(static_cast<const android::FontWrapper*>(fonts[i])->font);
    }
    const std::string langTags(reinterpret_cast<const char*>(languages), languageLength);
    auto family = minikin::FontFamily::create(minikin::registerLocaleList(langTags.c_str()),
            static_cast<minikin::FamilyVariant>(variant), std::move(nativeFonts),
            customFallback, defaultFallback);
    if (family->getCoverage().length() == 0) {
        constexpr char message[] = "Failed to create internal object. maybe invalid font data";
        return {nullptr, throwFailure(message, sizeof(message) - 1)};
    }
    return {new android::FontFamilyWrapper(std::move(family)), nullptr};
}

// ABI-INTEROP: releaseFontFamily
extern "C" void native_hwui_font_family_destroy(void* family) {
    delete static_cast<android::FontFamilyWrapper*>(family);
}
