// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Narrow Native entry to the original shared FarmHash implementation. No JNI or new engine.
#include <cstddef>
#include <cstdint>
#include "utils/hash/farmhash.h"

extern "C" uint64_t native_farmhash_fingerprint64(const uint8_t* bytes, size_t length) {
    return farmhash::Fingerprint64(reinterpret_cast<const char*>(bytes), length);
}
