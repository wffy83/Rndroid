/*
 * Copyright (C) 2008 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
// Modified for the Native Android port.

#ifdef NATIVE_CASE_MAPPER
#include <stdint.h>
#include <utility>
#include "unicode/locid.h"
#include "unicode/stringpiece.h"
#include "unicode/translit.h"
#include "unicode/unistr.h"

struct NativeCaseMapped {
  void* value;
  const uint16_t* units;
  int32_t length;
  int32_t error;
  uint8_t same;
};
// Same ScopedJavaUnicodeString read-only alias, Locale language-tag parsing and UnicodeString
// toUpper as the original JNI peer. Only Locale.ENGLISH is needed by the current JarFile path.
extern "C" NativeCaseMapped native_case_mapper_upper_english(const uint16_t* input, int32_t length) {
  UErrorCode error = U_ZERO_ERROR;
  icu::Locale locale = icu::Locale::forLanguageTag("en", error);
  if (U_FAILURE(error) || locale.isBogus()) return {nullptr, nullptr, 0,
      U_FAILURE(error) ? error : U_ILLEGAL_ARGUMENT_ERROR, 0};
  icu::UnicodeString s(false, reinterpret_cast<const char16_t*>(input), length);
  icu::UnicodeString original(s);
  s.toUpper(locale);
  if (s.isBogus()) return {nullptr, nullptr, 0, U_MEMORY_ALLOCATION_ERROR, 0};
  if (s == original) return {nullptr, nullptr, length, 0, 1};
  // UMemory supplies the original noexcept allocator; it has no std::nothrow overload.
  auto* value = new icu::UnicodeString(std::move(s));
  if (value == nullptr) return {nullptr, nullptr, 0, U_MEMORY_ALLOCATION_ERROR, 0};
  return {value, reinterpret_cast<const uint16_t*>(value->getBuffer()), value->length(), 0, 0};
}
extern "C" void native_case_mapper_destroy(void* value) { delete static_cast<icu::UnicodeString*>(value); }

// ABI-INTEROP: CaseMapperNative_toLowerCase
// The original ScopedJavaUnicodeString / ScopedIcuLocale / UnicodeString peer.
// The Rust caller supplies this same Locale's toLanguageTag, never ICU defaults.
extern "C" NativeCaseMapped native_case_mapper_lower(const uint16_t* input, int32_t length,
    const char* languageTag, int32_t tagLength) {
  icu::UnicodeString s(false, reinterpret_cast<const char16_t*>(input), length);
  UErrorCode error = U_ZERO_ERROR;
  icu::Locale locale = icu::Locale::forLanguageTag(icu::StringPiece(languageTag, tagLength), error);
  if (U_FAILURE(error) || locale.isBogus()) return {nullptr, nullptr, 0,
      U_FAILURE(error) ? error : U_ILLEGAL_ARGUMENT_ERROR, 0};
  icu::UnicodeString original(s);
  s.toLower(locale);
  if (s.isBogus()) return {nullptr, nullptr, 0, U_MEMORY_ALLOCATION_ERROR, 0};
  if (s == original) return {nullptr, nullptr, length, 0, 1};
  auto* value = new icu::UnicodeString(std::move(s));
  if (value == nullptr) return {nullptr, nullptr, 0, U_MEMORY_ALLOCATION_ERROR, 0};
  return {value, reinterpret_cast<const uint16_t*>(value->getBuffer()), value->length(), 0, 0};
}

// ABI-INTEROP: CaseMapperNative_toUpperCase
extern "C" NativeCaseMapped native_case_mapper_upper_locale(const uint16_t* input, int32_t length,
    const char* languageTag, int32_t tagLength) {
  icu::UnicodeString s(false, reinterpret_cast<const char16_t*>(input), length);
  UErrorCode error = U_ZERO_ERROR;
  icu::Locale locale = icu::Locale::forLanguageTag(icu::StringPiece(languageTag, tagLength), error);
  if (U_FAILURE(error) || locale.isBogus()) return {nullptr, nullptr, 0,
      U_FAILURE(error) ? error : U_ILLEGAL_ARGUMENT_ERROR, 0};
  icu::UnicodeString original(s);
  s.toUpper(locale);
  if (s.isBogus()) return {nullptr, nullptr, 0, U_MEMORY_ALLOCATION_ERROR, 0};
  if (s == original) return {nullptr, nullptr, length, 0, 1};
  auto* value = new icu::UnicodeString(std::move(s));
  if (value == nullptr) return {nullptr, nullptr, 0, U_MEMORY_ALLOCATION_ERROR, 0};
  return {value, reinterpret_cast<const uint16_t*>(value->getBuffer()), value->length(), 0, 0};
}

// ABI-INTEROP: Transliterator::createInstance
// Rust's original CaseMapper EL_UPPER owns this one instance for its thread.
extern "C" void* native_case_mapper_greek_create(int32_t* error) {
  UErrorCode status = U_ZERO_ERROR;
  auto* value = icu::Transliterator::createInstance(
      UNICODE_STRING_SIMPLE("el-Upper"), UTRANS_FORWARD, status);
  if (value == nullptr && U_SUCCESS(status)) status = U_MEMORY_ALLOCATION_ERROR;
  if (U_FAILURE(status)) {
    delete value;
    *error = status;
    return nullptr;
  }
  *error = 0;
  return value;
}

// ABI-INTEROP: Transliterator::transliterate
extern "C" NativeCaseMapped native_case_mapper_greek_upper(void* mapper,
    const uint16_t* input, int32_t length) {
  icu::UnicodeString text(false, reinterpret_cast<const char16_t*>(input), length);
  static_cast<icu::Transliterator*>(mapper)->transliterate(text);
  if (text.isBogus()) return {nullptr, nullptr, 0, U_MEMORY_ALLOCATION_ERROR, 0};
  auto* value = new icu::UnicodeString(std::move(text));
  if (value == nullptr) return {nullptr, nullptr, 0, U_MEMORY_ALLOCATION_ERROR, 0};
  // The original Transliterator String overload uses a ReplaceableString and
  // StringBuffer.toString; equality here does not return the input String.
  return {value, reinterpret_cast<const uint16_t*>(value->getBuffer()), value->length(), 0, 0};
}

// ABI-INTEROP: Transliterator::~Transliterator
extern "C" void native_case_mapper_greek_destroy(void* value) {
  delete static_cast<icu::Transliterator*>(value);
}
#else
#include <nativehelper/JNIHelp.h>
#include <nativehelper/jni_macros.h>

#include "ScopedIcuLocale.h"
#include "ScopedJavaUnicodeString.h"

#include "unicode/locid.h"
#include "unicode/unistr.h"


static jstring CaseMapperNative_toLowerCase(JNIEnv* env, jclass, jstring javaString, jstring javaLanguageTag) {
  ScopedJavaUnicodeString scopedString(env, javaString);
  if (!scopedString.valid()) {
    return NULL;
  }
  ScopedIcuLocale icuLocale(env, javaLanguageTag);
  if (!icuLocale.valid()) {
    return NULL;
  }
  icu::UnicodeString& s(scopedString.unicodeString());
  icu::UnicodeString original(s);
  s.toLower(icuLocale.locale());
  return s == original ? javaString : jniCreateString(env, s.getBuffer(), s.length());
}

static jstring CaseMapperNative_toUpperCase(JNIEnv* env, jclass, jstring javaString, jstring javaLanguageTag) {
  ScopedJavaUnicodeString scopedString(env, javaString);
  if (!scopedString.valid()) {
    return NULL;
  }
  ScopedIcuLocale icuLocale(env, javaLanguageTag);
  if (!icuLocale.valid()) {
    return NULL;
  }
  icu::UnicodeString& s(scopedString.unicodeString());
  icu::UnicodeString original(s);
  s.toUpper(icuLocale.locale());
  return s == original ? javaString : jniCreateString(env, s.getBuffer(), s.length());
}

static JNINativeMethod gMethods[] = {
    NATIVE_METHOD(CaseMapperNative, toLowerCase, "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
    NATIVE_METHOD(CaseMapperNative, toUpperCase, "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
};

void register_com_android_icu_util_CaseMapperNative(JNIEnv* env) {
  jniRegisterNativeMethods(env, "com/android/icu/util/CaseMapperNative", gMethods, NELEM(gMethods));
}
#endif  // NATIVE_CASE_MAPPER
