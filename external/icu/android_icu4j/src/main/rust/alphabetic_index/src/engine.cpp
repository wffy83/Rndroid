// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Unicode-3.0
// LANG: Rust AlphabeticIndex -> AOSP's original shared ICU4C C++ owner.
#include <cstdint>
#include <unicode/alphaindex.h>
#include <unicode/locid.h>
#include <unicode/unistr.h>

using icu::AlphabeticIndex;
using icu::UnicodeString;
extern "C" {
// ABI-INTEROP: AlphabeticIndex::AlphabeticIndex
void* native_icu_alpha_cpp_new(const char* locale, int32_t* error) {
    UErrorCode status = U_ZERO_ERROR;
    auto* index = new AlphabeticIndex(icu::Locale::createFromName(locale), status);
    if (index == nullptr && U_SUCCESS(status)) status = U_MEMORY_ALLOCATION_ERROR;
    *error = status;
    if (U_FAILURE(status)) { delete index; return nullptr; }
    return index;
}
// ABI-INTEROP: AlphabeticIndex::~AlphabeticIndex
void native_icu_alpha_cpp_delete(void* value) { delete static_cast<AlphabeticIndex*>(value); }
// ABI-INTEROP: AlphabeticIndex::setMaxLabelCount
int32_t native_icu_alpha_cpp_max(void* value, int32_t count) {
    UErrorCode status = U_ZERO_ERROR;
    static_cast<AlphabeticIndex*>(value)->setMaxLabelCount(count, status);
    return status;
}
// ABI-INTEROP: AlphabeticIndex::addLabels
int32_t native_icu_alpha_cpp_add(void* value, const char* locale) {
    UErrorCode status = U_ZERO_ERROR;
    static_cast<AlphabeticIndex*>(value)->addLabels(icu::Locale::createFromName(locale), status);
    return status;
}
// ABI-INTEROP: AlphabeticIndex::buildImmutableIndex
void* native_icu_alpha_cpp_immutable(void* value, int32_t* error) {
    UErrorCode status = U_ZERO_ERROR;
    auto* result = static_cast<AlphabeticIndex*>(value)->buildImmutableIndex(status);
    if (result == nullptr && U_SUCCESS(status)) status = U_MEMORY_ALLOCATION_ERROR;
    *error = status;
    if (U_FAILURE(status)) { delete result; return nullptr; }
    return result;
}
// ABI-INTEROP: AlphabeticIndex::ImmutableIndex::~ImmutableIndex
void native_icu_alpha_cpp_immutable_delete(void* value) {
    delete static_cast<AlphabeticIndex::ImmutableIndex*>(value);
}
// ABI-INTEROP: AlphabeticIndex::ImmutableIndex::getBucketCount
int32_t native_icu_alpha_cpp_count(const void* value) {
    return static_cast<const AlphabeticIndex::ImmutableIndex*>(value)->getBucketCount();
}
// ABI-INTEROP: AlphabeticIndex::ImmutableIndex::getBucketIndex
int32_t native_icu_alpha_cpp_index(const void* value, const uint16_t* text, int32_t length,
        int32_t* error) {
    UErrorCode status = U_ZERO_ERROR;
    const UnicodeString name(reinterpret_cast<const char16_t*>(text), length);
    if (name.isBogus()) status = U_MEMORY_ALLOCATION_ERROR;
    const auto result = static_cast<const AlphabeticIndex::ImmutableIndex*>(value)->getBucketIndex(name, status);
    *error = status;
    return result;
}
// AlphabeticIndex::Bucket::getLabel is inline in alphaindex.h:216 as getLabel().
// ABI-INTEROP: AlphabeticIndex::ImmutableIndex::getBucket, getLabel
bool native_icu_alpha_cpp_label(const void* value, int32_t index,
        const uint16_t** text, int32_t* length) {
    const auto* bucket = static_cast<const AlphabeticIndex::ImmutableIndex*>(value)->getBucket(index);
    if (bucket == nullptr) return false;
    const auto& label = bucket->getLabel();
    *text = reinterpret_cast<const uint16_t*>(label.getBuffer());
    *length = label.length();
    return true;
}
}
