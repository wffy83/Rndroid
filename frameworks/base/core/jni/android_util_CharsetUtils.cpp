/*
 * Copyright (C) 2020 The Android Open Source Project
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

#include <stddef.h>
#include <stdint.h>
#include <string.h>

namespace {

// Original storage-independent control flow, shared by the JNI and Native callers.
template <typename Encode, typename EncodedLength>
int32_t toModifiedUtf8Bytes(int32_t srcLen, int64_t dest, int32_t destOff, int32_t destLen,
                          Encode encode, EncodedLength encodedLength) {
    char* destPtr = reinterpret_cast<char*>(dest);
    const size_t worstLen = static_cast<size_t>(srcLen) * 4u;
    if (destOff >= 0 && static_cast<size_t>(destOff) + worstLen < static_cast<size_t>(destLen)) {
        encode(destPtr + destOff);
        return static_cast<int32_t>(strlen(destPtr + destOff + srcLen) + srcLen);
    }
    const size_t encodedLen = encodedLength();
    if (destOff >= 0 && static_cast<size_t>(destOff) + encodedLen < static_cast<size_t>(destLen)) {
        encode(destPtr + destOff);
        return static_cast<int32_t>(encodedLen);
    }
    return static_cast<int32_t>(-encodedLen);
}

template <typename CreateString>
auto fromModifiedUtf8Bytes(int64_t src, int32_t srcOff, int32_t srcLen, CreateString create)
        -> decltype(create(static_cast<const char*>(nullptr))) {
    char* srcPtr = reinterpret_cast<char*>(src);
    char tmp = srcPtr[srcOff + srcLen];
    srcPtr[srcOff + srcLen] = '\0';
    auto result = create(srcPtr + srcOff);
    srcPtr[srcOff + srcLen] = tmp;
    return result;
}

}  // namespace

#ifdef NATIVE_ANDROID_RUNTIME

// Existing one-copy ART algorithms used by GetStringUTFLength/GetStringUTFRegion.
extern "C" size_t native_platform_string_encoded_length(const uint16_t*, size_t);
extern "C" size_t native_platform_string_encode(const uint16_t*, size_t, char*);

// ABI-INTEROP: android_util_CharsetUtils_toModifiedUtf8Bytes
extern "C" int32_t native_android_util_charset_to_modified_utf8(
        const uint16_t* src, int32_t srcLen, int64_t dest, int32_t destOff, int32_t destLen) {
    return toModifiedUtf8Bytes(srcLen, dest, destOff, destLen,
            [&](char* output) { native_platform_string_encode(src, srcLen, output); },
            [&]() {
                // The original JNI accessor returns jsize before conversion to size_t.
                return static_cast<int32_t>(native_platform_string_encoded_length(src, srcLen));
            });
}

// The synchronous callback is the original NewStringUTF allocation, using Core's
// real StringFactory. Its success/failure never bypasses restoration of the byte.
// ABI-INTEROP: android_util_CharsetUtils_fromModifiedUtf8Bytes
extern "C" void native_android_util_charset_from_modified_utf8(
        int64_t src, int32_t srcOff, int32_t srcLen, void* context,
        bool (*create)(void*, const char*)) {
    fromModifiedUtf8Bytes(src, srcOff, srcLen,
            [&](const char* input) { return create(context, input); });
}

#else

#include "core_jni_helpers.h"
#include "nativehelper/scoped_primitive_array.h"

namespace android {

static jint android_util_CharsetUtils_toModifiedUtf8Bytes(JNIEnv *env, jobject clazz,
        jstring src, jint srcLen, jlong dest, jint destOff, jint destLen) {
    return toModifiedUtf8Bytes(srcLen, dest, destOff, destLen,
            [&](char* output) { env->GetStringUTFRegion(src, 0, srcLen, output); },
            [&]() { return env->GetStringUTFLength(src); });
}

static jstring android_util_CharsetUtils_fromModifiedUtf8Bytes(JNIEnv *env, jobject clazz,
        jlong src, jint srcOff, jint srcLen) {
    return fromModifiedUtf8Bytes(src, srcOff, srcLen,
            [&](const char* input) { return env->NewStringUTF(input); });
}

static const JNINativeMethod methods[] = {
    // @FastNative
    {"toModifiedUtf8Bytes",      "(Ljava/lang/String;IJII)I",
            (void*)android_util_CharsetUtils_toModifiedUtf8Bytes},
    // @FastNative
    {"fromModifiedUtf8Bytes",    "(JII)Ljava/lang/String;",
            (void*)android_util_CharsetUtils_fromModifiedUtf8Bytes},
};

int register_android_util_CharsetUtils(JNIEnv *env) {
    return RegisterMethodsOrDie(env, "android/util/CharsetUtils", methods, NELEM(methods));
}

}

#endif  // NATIVE_ANDROID_RUNTIME
