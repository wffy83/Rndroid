// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

struct NativeDropBoxByteSlice {
    const uint8_t* data;
    size_t len;
};

struct NativeDropBoxEntryResult {
    int32_t status;
    struct NativeDropBoxByteSlice tag;
    int64_t timestamp_millis;
    int32_t flags;
    int32_t fd;
};

void native_dropbox_release_service(const void* service);
int32_t native_dropbox_add_data(const void* service, const uint8_t* tag, size_t tag_len,
                                const uint8_t* data, size_t data_len, int32_t flags);
int32_t native_dropbox_add_file(const void* service, const uint8_t* tag, size_t tag_len, int32_t fd,
                                int32_t flags);
int32_t native_dropbox_is_tag_enabled(const void* service, const uint8_t* tag, size_t tag_len,
                                      bool* enabled);
struct NativeDropBoxEntryResult native_dropbox_get_next_entry(
        const void* service, const uint8_t* tag, size_t tag_len, bool has_tag, int64_t millis,
        const uint8_t* package_name, size_t package_name_len, const uint8_t* attribution_tag,
        size_t attribution_tag_len, bool has_attribution_tag);
struct NativeDropBoxByteSlice native_dropbox_dump(const void* service, const uint8_t* args,
                                                  size_t args_len, int32_t* status);
void native_dropbox_free_bytes(const uint8_t* data, size_t len);

#ifdef __cplusplus
}
#endif
