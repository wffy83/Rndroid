// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

/* Selected original BinaryDictionary JNI language boundary. */
#ifndef LATINIME_NATIVE_BINARY_DICTIONARY_H
#define LATINIME_NATIVE_BINARY_DICTIONARY_H

#include <stddef.h>
#include <stdint.h>

struct NativeLatinImeAttribute {
    const char *key;
    const char *value;
};
typedef void (*NativeLatinImeHeaderReceiver)(void *, const int32_t *, size_t,
        const int32_t *, size_t);
typedef void (*NativeLatinImeLogReceiver)(void *, const char *);

extern "C" {
void *native_latinime_binary_dictionary_open(const char *, int64_t, int64_t, bool);
void *native_latinime_binary_dictionary_create_memory(int64_t, const char *,
        const NativeLatinImeAttribute *, size_t);
void native_latinime_binary_dictionary_info(const void *, char *, int32_t);
void native_latinime_binary_dictionary_close(void *);
int32_t native_latinime_binary_dictionary_format_version(const void *);
void native_latinime_binary_dictionary_header_info(const void *, int32_t *, int32_t *,
        void *, NativeLatinImeHeaderReceiver);
bool native_latinime_binary_dictionary_flush(void *, const char *, bool);
bool native_latinime_binary_dictionary_needs_gc(void *, bool);
bool native_latinime_binary_dictionary_add_unigram(void *, const int32_t *, int32_t,
        int32_t, bool, bool, bool, int32_t);
bool native_latinime_binary_dictionary_migrate(void *, const char *, int64_t,
        void *, NativeLatinImeLogReceiver);
}
#endif
