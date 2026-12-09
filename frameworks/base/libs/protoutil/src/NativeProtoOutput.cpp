/*
 * Copyright (C) 2026 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy at http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software distributed under
 * the License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF
 * ANY KIND, either express or implied. See the License for the specific language
 * governing permissions and limitations under the License.
 */
#include <android/util/ProtoOutputStream.h>
#include <cmath>
#include <cstring>

using android::util::ProtoOutputStream;
using namespace android::util;

// Exclusive opaque objects; no global cache or separate encoding engine. Callback slices
// borrow the original EncodedBuffer pages only for the synchronous callback invocation.
extern "C" {
void* native_proto_output_create() { return new ProtoOutputStream(); }
void native_proto_output_destroy(void* raw) { delete static_cast<ProtoOutputStream*>(raw); }
// ABI-INTEROP: ProtoOutputStream::start
uint32_t native_proto_output_depth(void* raw) {
    return static_cast<ProtoOutputStream*>(raw)->nestingDepth();
}
// ABI-INTEROP: ProtoOutputStream::write
bool native_proto_output_is_compacted(void* raw) {
    return static_cast<ProtoOutputStream*>(raw)->isCompacted();
}
// Java overload policy (including narrowing, NaN canonicalization, zero omission,
// and complete tag validation) stays in the original Rust facade. This boundary
// only invokes the same mature C++ encoder with its already selected primitives.
// ABI-INTEROP: ProtoOutputStream::write
bool native_proto_output_write_i64(void* raw, uint64_t field, int64_t value) {
    return static_cast<ProtoOutputStream*>(raw)->write(field, static_cast<long long>(value));
}
// ABI-INTEROP: ProtoOutputStream::write
bool native_proto_output_write_f32(void* raw, uint64_t field, float value) {
    return static_cast<ProtoOutputStream*>(raw)->write(field, value);
}
// ABI-INTEROP: ProtoOutputStream::write
bool native_proto_output_write_f64(void* raw, uint64_t field, double value) {
    return static_cast<ProtoOutputStream*>(raw)->write(field, value);
}
// ABI-INTEROP: ProtoOutputStream::write
bool native_proto_output_write_utf8(void* raw, uint64_t field, const char* bytes, size_t length) {
    return static_cast<ProtoOutputStream*>(raw)->write(field, bytes, length);
}
bool native_proto_output_signed(void* raw, uint32_t field, int64_t value) {
    // Signed int32 is sign-extended by the Java caller too. C++ write(int32) instead uses
    // a five-byte negative varint, so use its existing int64 encoder for both signed types.
    return static_cast<ProtoOutputStream*>(raw)->write(
            FIELD_TYPE_INT64 | field, static_cast<long long>(value));
}
bool native_proto_output_unsigned32(void* raw, uint32_t field, int32_t value) {
    // Java writeUInt32Impl omits zero and casts the signed int to a 32-bit unsigned varint.
    if (value == 0) return true;
    return static_cast<ProtoOutputStream*>(raw)->write(FIELD_TYPE_UINT32 | field, value);
}
bool native_proto_output_float32(void* raw, uint32_t field, float value) {
    // Java writeFloatImpl omits both signed zeroes and Float.floatToIntBits canonicalizes NaN.
    if (value == 0.0f) return true;
    if (std::isnan(value)) {
        constexpr uint32_t kCanonicalNaN = 0x7fc00000U;
        std::memcpy(&value, &kCanonicalNaN, sizeof(value));
    }
    return static_cast<ProtoOutputStream*>(raw)->write(FIELD_TYPE_FLOAT | field, value);
}
bool native_proto_output_string(void* raw, uint32_t field, const char* bytes, size_t length) {
    return static_cast<ProtoOutputStream*>(raw)->write(FIELD_TYPE_STRING | field, bytes, length);
}
bool native_proto_output_repeated_string(void* raw, uint32_t field, const char* bytes,
        size_t length) {
    // ProtoOutputStream.writeRepeatedStringImpl emits an empty length-delimited element;
    // a single-field write would omit it and shift PackageTokenData string indices.
    return static_cast<ProtoOutputStream*>(raw)->write(
            FIELD_TYPE_STRING | FIELD_COUNT_REPEATED | field, bytes, length);
}
size_t native_proto_output_position(void* raw) {
    return static_cast<ProtoOutputStream*>(raw)->bytesWritten();
}
uint64_t native_proto_output_start_repeated(void* raw, uint32_t field) {
    return static_cast<ProtoOutputStream*>(raw)->start(
            FIELD_TYPE_MESSAGE | FIELD_COUNT_REPEATED | field);
}
uint64_t native_proto_output_start_single(void* raw, uint32_t field) {
    return static_cast<ProtoOutputStream*>(raw)->start(
            FIELD_TYPE_MESSAGE | FIELD_COUNT_SINGLE | field);
}
void native_proto_output_end(void* raw, uint64_t token) {
    static_cast<ProtoOutputStream*>(raw)->end(token);
}
bool native_proto_output_empty_message(void* raw, uint32_t field) {
    // C++ end removes an empty message even when repeated. Its existing known-length
    // writer can retain the empty element required by Java's endObjectImpl(repeated=true).
    return static_cast<ProtoOutputStream*>(raw)->write(FIELD_TYPE_MESSAGE | field, "", 0);
}
bool native_proto_output_bytes(void* raw, void* context,
        bool (*append)(void*, const uint8_t*, size_t)) {
    auto reader = static_cast<ProtoOutputStream*>(raw)->dataChecked();
    if (reader == nullptr) return false;
    while (reader->hasNext()) {
        const size_t count = reader->currentToRead();
        if (!append(context, reader->readBuffer(), count)) return false;
        reader->move(count);
    }
    return true;
}
}
