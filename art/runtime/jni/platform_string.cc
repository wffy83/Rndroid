/*
 * Copyright (C) 2011 The Android Open Source Project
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

// The platform codec used by original JNU_{NewStringPlatform,GetStringPlatformChars}.
// Keep the original ART algorithms; only their Java object/storage wrappers are removed.
#include "platform_string.h"
#include "dex/utf-inl.h"
#include "base/time_utils.h"
#include <atomic>
#include <limits>
#include <log/log.h>

// NewStringUTF's validation/reporting pass, before allocating the result. The original
// ten-second throttle is shared here by Native consumers, not copied into each Os caller.
extern "C" size_t native_string_utf_length(const char* input) {
    bool bad_input = false;
    const size_t length = art::platform_string::VisitUtf8Chars(input, strlen(input),
        [](const char*, size_t) {}, [&]() { bad_input = true; });
    // The original oversized-string failure precedes bad-input reporting.
    if (length > static_cast<size_t>(std::numeric_limits<int32_t>::max())) return length;
    if (bad_input) {
        android_errorWriteLog(0x534e4554, "172655291");
        static std::atomic<uint64_t> previous_bad_input_time(0);
        uint64_t previous = previous_bad_input_time.load(std::memory_order_relaxed);
        const uint64_t now = art::NanoTime();
        if ((previous == 0 || now - previous >= UINT64_C(10000000000)) &&
            previous_bad_input_time.compare_exchange_strong(previous, now,
                std::memory_order_relaxed)) {
            LOG(ERROR) << "Invalid UTF-8 input to JNI::NewStringUTF()";
        }
    }
    return length;
}

// Output has at least strlen(input) UTF-16 slots. Input is NUL-terminated.
extern "C" size_t native_platform_string_decode(const char* input, uint16_t* output) {
    uint16_t* value = output;
    auto good = [&](const char* ptr, size_t length) {
        if (length != 4u) {
            *value++ = art::platform_string::DecodeModifiedUtf8Character(ptr, length);
        } else {
            // Original NewStringUTFVisitor's uncompressed path, including out-of-range behavior.
            const uint32_t code_point = ((ptr[0] & 0x0fu) << 18) |
                                       ((ptr[1] & 0x3fu) << 12) |
                                       ((ptr[2] & 0x3fu) << 6) |
                                       (ptr[3] & 0x3fu);
            const uint32_t code_point_bits = code_point - 0x10000u;
            *value++ = 0xd800u | ((code_point_bits >> 10) & 0x3ffu);
            *value++ = 0xdc00u | (code_point_bits & 0x3ffu);
        }
    };
    auto bad = [&]() { *value++ = art::platform_string::kBadUtf8ReplacementChar; };
    return art::platform_string::VisitUtf8Chars(input, strlen(input), good, bad);
}

// GetStringUTFLength, with the same flags as GetStringUTFRegion below. Parcel uses
// this pass before requesting its in-place storage; no temporary encoded copy.
extern "C" size_t native_platform_string_encoded_length(const uint16_t* input, size_t length) {
    size_t bytes = 0;
    art::ConvertUtf16ToUtf8<false, true, false>(input, length, [&](char) { ++bytes; });
    return bytes;
}

// Output has at least encoded_length+1 byte slots; return excludes the terminating NUL.
extern "C" size_t native_platform_string_encode(const uint16_t* input, size_t length,
                                                char* output) {
    char* cursor = output;
    // Match GetUncompressedStringUTFChars: non-short zero, four-byte supplementary sequences,
    // and no replacement of isolated surrogates. File rejects embedded U+0000 before this call.
    art::ConvertUtf16ToUtf8<false, true, false>(input, length, [&](char c) { *cursor++ = c; });
    *cursor = 0;
    return cursor - output;
}

// CharsetUtils.toUtf8Bytes (String.getBytes(UTF_8)), not the platform-path codec above.
// Reuse the original Native algorithm with its original three flags: embedded zero is
// one byte, supplementary characters use four bytes, and isolated surrogates become '?'.
extern "C" size_t native_charset_utils_utf8_length(const uint16_t* input, size_t length) {
    size_t bytes = 0;
    art::ConvertUtf16ToUtf8<true, true, true>(input, length, [&](char) { ++bytes; });
    return bytes;
}

// Caller owns the original byte-array allocation. No terminator, JNI objects or VM state.
// Check capacity before writing so a failed internal ABI call cannot expose partial output.
extern "C" size_t native_charset_utils_utf8_encode(const uint16_t* input, size_t length,
                                                  uint8_t* output, size_t capacity) {
    const size_t bytes = native_charset_utils_utf8_length(input, length);
    if (bytes > capacity) return std::numeric_limits<size_t>::max();
    size_t position = 0;
    art::ConvertUtf16ToUtf8<true, true, true>(input, length,
        [&](char value) { output[position++] = static_cast<uint8_t>(value); });
    return position;
}
