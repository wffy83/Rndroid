/* Copyright (C) 2026 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy at http://www.apache.org/licenses/LICENSE-2.0
 * Distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.
 */
#pragma once
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct NativeZipAccess {
    void *context;
    uint8_t enabled;
    uint8_t (*rejected)(void *context, const char *name, int length, int32_t flags);
} NativeZipAccess;
typedef struct NativeZipOpen {
    void *file;
    /* 0 success; 1 original open FileNotFound; 2 allocated ZIP message;
       3 original allocation error; 4 original generic ZIP open error. */
    int32_t code;
    int32_t error_number;
    char *message;
} NativeZipOpen;
typedef struct NativeZipRead {
    /* 0 success; 1 null array; 2 original native bounds; 3 ZIP error; 4 native IO error. */
    int32_t code;
    int32_t count;
    int32_t error_number;
    /* Borrowed immutable original ZIP error text, not a synthesized diagnostic. */
    const char *message;
} NativeZipRead;
typedef struct NativeZipEntry {
    void *entry;
    int64_t size;
    int64_t compressed_size;
    int32_t method;
    int32_t flags;
} NativeZipEntry;
typedef struct NativeZipEntryDetails {
    int64_t dos_time;
    int64_t crc;
    const uint8_t *extra;
    int32_t extra_length;
    const uint8_t *comment;
    int32_t comment_length;
} NativeZipEntryDetails;
/* Borrowed entry bytes with the original getEntryBytes null/length conventions. */
NativeZipEntryDetails native_zip_file_entry_details(void *entry);
/* Path is original platform encoding, NUL-terminated. access is mandatory and borrowed;
   enabled requires rejected. Cache hits do not invoke validation, as in original ZipFile. */
NativeZipOpen native_zip_file_open(const char *path, int64_t last_modified,
                                  uint8_t use_mmap, const NativeZipAccess *access);
void native_zip_file_message_free(char *message);
void native_zip_file_close(void *file);
/* Original immutable constructor fields; a successful live file is required. */
int32_t native_zip_file_total(void *file);
uint8_t native_zip_file_starts_with_loc(void *file);
/* name is writable for length+2 bytes: original lookup may append slash and NUL.
   Returns a distinct owned entry (or null absent/allocation as in original getEntry).
   file must outlive the entry; entry fields are immutable except original lazy data offset. */
NativeZipEntry native_zip_file_entry(void *file, char *name, int32_t length, uint8_t add_slash);
void native_zip_file_entry_free(void *file, void *entry);
/* Own owner's monitor/closed gates must be enforced by the ZipFile stream caller. */
NativeZipRead native_zip_file_read(void *file, void *entry, int64_t position,
                                  uint8_t *bytes, int32_t length, int32_t offset, int32_t count);
/* Immutable borrowed META-INF names for original JarFile verifier discovery. */
int32_t native_zip_file_meta_count(void *file);
const char *native_zip_file_meta_name(void *file, int32_t index);
#ifdef __cplusplus
}
#endif
