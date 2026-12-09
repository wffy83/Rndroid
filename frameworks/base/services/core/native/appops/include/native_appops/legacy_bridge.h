// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <android/binder_ibinder.h>

#include <cstddef>
#include <cstdint>

// Narrow bidirectional ABI between the owner-local libbinder legacy facade and Rust authority.
// Every AIBinder argument passed from C++ to Rust transfers one owned strong reference.

struct NativeAppOpsLegacyStatus {
    int32_t exception_code;
    char* message;
};

struct NativeAppOpsLegacyIntResult {
    NativeAppOpsLegacyStatus status;
    int32_t value;
};

extern "C" {

AIBinder* native_appops_legacy_binder_create(void* context, AIBinder* typed_extension);

void native_appops_legacy_context_destroy(void* context);
void native_appops_legacy_status_message_destroy(char* message);

NativeAppOpsLegacyIntResult native_appops_legacy_check_operation(void* context, int32_t code,
                                                                 int32_t uid,
                                                                 const char16_t* package_name,
                                                                 size_t package_name_length);
NativeAppOpsLegacyIntResult native_appops_legacy_note_operation(
        void* context, int32_t code, int32_t uid, const char16_t* package_name,
        size_t package_name_length, const char16_t* attribution_tag, size_t attribution_tag_length,
        bool has_attribution_tag, bool should_collect_async_noted_op, const char16_t* message,
        size_t message_length, bool should_collect_message);
NativeAppOpsLegacyIntResult native_appops_legacy_start_operation(
        void* context, AIBinder* client_token, int32_t code, int32_t uid,
        const char16_t* package_name, size_t package_name_length, const char16_t* attribution_tag,
        size_t attribution_tag_length, bool has_attribution_tag, bool start_if_mode_default,
        bool should_collect_async_noted_op, const char16_t* message, size_t message_length,
        bool has_message, bool should_collect_message);
NativeAppOpsLegacyStatus native_appops_legacy_finish_operation(
        void* context, AIBinder* client_token, int32_t code, int32_t uid,
        const char16_t* package_name, size_t package_name_length, const char16_t* attribution_tag,
        size_t attribution_tag_length, bool has_attribution_tag);
NativeAppOpsLegacyStatus native_appops_legacy_start_watching_mode(void* context, int32_t op,
                                                                  const char16_t* package_name,
                                                                  size_t package_name_length,
                                                                  bool has_package_name,
                                                                  int32_t flags,
                                                                  AIBinder* callback);
NativeAppOpsLegacyStatus native_appops_legacy_stop_watching_mode(void* context, AIBinder* callback);
NativeAppOpsLegacyIntResult native_appops_legacy_permission_to_op_code(void* context,
                                                                       const char16_t* permission,
                                                                       size_t permission_length);
NativeAppOpsLegacyIntResult native_appops_legacy_check_audio_operation(void* context, int32_t code,
                                                                       int32_t usage, int32_t uid,
                                                                       const char16_t* package_name,
                                                                       size_t package_name_length);
NativeAppOpsLegacyIntResult native_appops_legacy_should_collect_notes(void* context,
                                                                      int32_t op_code);
NativeAppOpsLegacyStatus native_appops_legacy_set_camera_audio_restriction(void* context,
                                                                           int32_t mode);

int32_t native_appops_legacy_callback_op_changed(AIBinder* callback, int32_t op, int32_t uid,
                                                 const char16_t* package_name,
                                                 size_t package_name_length);
}
