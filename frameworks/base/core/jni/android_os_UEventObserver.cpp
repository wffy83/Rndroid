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

#define LOG_TAG "UEventObserver"
//#define LOG_NDEBUG 0

#include "utils/Log.h"

#include "hardware_legacy/uevent.h"
#if !defined(NATIVE_ANDROID_RUNTIME)
#include "jni.h"
#include <nativehelper/JNIHelp.h>
#include "core_jni_helpers.h"
#include <nativehelper/ScopedUtfChars.h>
#endif

#include <utils/Mutex.h>
#include <utils/Vector.h>
#include <utils/String8.h>
#include <stdint.h>
#include <string.h>
#include <memory>
#include <new>
#include <limits>

namespace android {

static Mutex gMatchesMutex;
static Vector<String8> gMatches;

#if !defined(NATIVE_ANDROID_RUNTIME)
static void nativeSetup(JNIEnv *env, jclass clazz) {
    if (!uevent_init()) {
        jniThrowException(env, "java/lang/RuntimeException",
                "Unable to open socket for UEventObserver");
    }
}

#endif

static bool isMatch(const char* buffer, size_t length) {
    AutoMutex _l(gMatchesMutex);

    for (size_t i = 0; i < gMatches.size(); i++) {
        const String8& match = gMatches.itemAt(i);

        // Consider all zero-delimited fields of the buffer.
        const char* field = buffer;
        const char* end = buffer + length + 1;
        do {
            if (strstr(field, match.string())) {
                ALOGV("Matched uevent message with pattern: %s", match.string());
                return true;
            }
            field += strlen(field) + 1;
        } while (field != end);
    }
    return false;
}

#if !defined(NATIVE_ANDROID_RUNTIME)
static jstring nativeWaitForNextEvent(JNIEnv *env, jclass clazz) {
    char buffer[1024];

    for (;;) {
        int length = uevent_next_event(buffer, sizeof(buffer) - 1);
        if (length <= 0) {
            return NULL;
        }
        buffer[length] = '\0';

        ALOGV("Received uevent message: %s", buffer);

        if (isMatch(buffer, length)) {
            // Assume the message is ASCII.
            jchar message[length];
            for (int i = 0; i < length; i++) {
                message[i] = buffer[i];
            }
            return env->NewString(message, length);
        }
    }
}

static void nativeAddMatch(JNIEnv* env, jclass clazz, jstring matchStr) {
    ScopedUtfChars match(env, matchStr);

    AutoMutex _l(gMatchesMutex);
    gMatches.add(String8(match.c_str()));
}

static void nativeRemoveMatch(JNIEnv* env, jclass clazz, jstring matchStr) {
    ScopedUtfChars match(env, matchStr);

    AutoMutex _l(gMatchesMutex);
    for (size_t i = 0; i < gMatches.size(); i++) {
        if (gMatches.itemAt(i) == match.c_str()) {
            gMatches.removeAt(i);
            break; // only remove first occurrence
        }
    }
}

static const JNINativeMethod gMethods[] = {
    { "nativeSetup", "()V",
            (void *)nativeSetup },
    { "nativeWaitForNextEvent", "()Ljava/lang/String;",
            (void *)nativeWaitForNextEvent },
    { "nativeAddMatch", "(Ljava/lang/String;)V",
            (void *)nativeAddMatch },
    { "nativeRemoveMatch", "(Ljava/lang/String;)V",
            (void *)nativeRemoveMatch },
};


int register_android_os_UEventObserver(JNIEnv *env)
{
    FindClassOrDie(env, "android/os/UEventObserver");

    return RegisterMethodsOrDie(env, "android/os/UEventObserver", gMethods, NELEM(gMethods));
}

#else
// Socket, matches and receive algorithm stay in this original owner.
// ABI-INTEROP: nativeSetup
extern "C" bool native_uevent_setup() { return uevent_init() != 0; }

// output has room for the original 1023 jchars.
// ABI-INTEROP: nativeWaitForNextEvent
extern "C" int32_t native_uevent_wait(uint16_t* output) {
    char buffer[1024];
    for (;;) {
        int length = uevent_next_event(buffer, sizeof(buffer) - 1);
        if (length <= 0) return 0;
        buffer[length] = '\0';
        ALOGV("Received uevent message: %s", buffer);
        if (isMatch(buffer, length)) {
            for (int i = 0; i < length; i++) output[i] = buffer[i];
            return length;
        }
    }
}

// Both language calls use the same original shared platform codec, not a Rust UTF-8 copy.
extern "C" size_t native_platform_string_encoded_length(const uint16_t*, size_t);
extern "C" size_t native_platform_string_encode(const uint16_t*, size_t, char*);

// GetStringUTFChars conversion happens after Java's observer-table append. Preserve that
// allocation failure prefix; String8/Vector statuses below remain ignored as in the original.
// ABI-INTEROP: nativeAddMatch
extern "C" bool native_uevent_add_match(const uint16_t* pattern, size_t length) {
    const size_t bytes = native_platform_string_encoded_length(pattern, length);
    if (bytes == std::numeric_limits<size_t>::max()) return false;
    std::unique_ptr<char[]> encoded(new (std::nothrow) char[bytes + 1]);
    if (!encoded) return false;
    native_platform_string_encode(pattern, length, encoded.get());
    AutoMutex _l(gMatchesMutex);
    gMatches.add(String8(encoded.get()));
    return true;
}

// Compare with the SAME shared codec one scalar at a time. Include a surrogate pair in one
// call so its original four-byte encoding is unchanged; isolated surrogates stay isolated.
// This removes ScopedUtfChars' temporary allocation from resource retirement, without adding
// a second cached encoding or changing duplicate/native-match selection after a failed add.
static bool matchesUnits(const String8& native, const uint16_t* units, size_t length) {
    size_t byteOffset = 0;
    for (size_t at = 0; at < length;) {
        size_t count = 1;
        if (units[at] >= 0xd800 && units[at] <= 0xdbff && at + 1 < length &&
            units[at + 1] >= 0xdc00 && units[at + 1] <= 0xdfff) count = 2;
        char encoded[7];
        const size_t bytes = native_platform_string_encode(units + at, count, encoded);
        if (bytes > native.size() - byteOffset ||
            memcmp(native.string() + byteOffset, encoded, bytes) != 0) return false;
        byteOffset += bytes;
        at += count;
    }
    return byteOffset == native.size();
}

// Remove only the first equal original native pattern, without a new allocation/failure in
// final Native resource retirement. Explicit stop and last-holder cleanup use this same path.
// ABI-INTEROP: nativeRemoveMatch
extern "C" void native_uevent_remove_match(const uint16_t* pattern, size_t length) {
    AutoMutex _l(gMatchesMutex);
    for (size_t i = 0; i < gMatches.size(); i++) {
        if (matchesUnits(gMatches.itemAt(i), pattern, length)) { gMatches.removeAt(i); break; }
    }
}

#endif

}   // namespace android
