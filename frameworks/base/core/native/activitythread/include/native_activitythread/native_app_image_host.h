// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <native_activitythread/native_app_image.h>

#include <cstddef>
#include <cstdint>

struct NativeAndroidAppImageHost;

// Exact Package generation-bound expectation supplied to the loader. Data-directory preparation
// and user-key state do not identify executable code. The loader does not derive any field or
// retain these views after this synchronous call.
struct NativeAndroidAppImageHostLoadRequestV2 {
    uint32_t struct_size;
    uint32_t reserved;
    NativeAndroidAppImageUtf8ViewV1 package_name;
    uint32_t user_id;
    uint32_t uid;
    uint64_t package_generation;
    NativeAndroidAppImageUtf8ViewV1 selected_isa;
    NativeAndroidAppImageUtf8ViewV1 canonical_image_path;
    uint8_t image_id[NATIVE_ANDROID_APP_IMAGE_ID_SIZE_V2];
    // Same LoadedApk namespace, borrowed from original libnativeloader through this call.
    void* native_namespace;
};

struct NativeAndroidAppImageHostLoadResultV2 {
    uint32_t struct_size;
    uint32_t descriptor_abi_version;
    NativeAndroidAppImageHost* host;
    uintptr_t entry_symbol_identity;
};

enum NativeAndroidAppImageHostStatusV2 : int32_t {
    NATIVE_ANDROID_APP_IMAGE_HOST_OK_V2 = 0,
    NATIVE_ANDROID_APP_IMAGE_HOST_INVALID_ARGUMENT_V2 = -1,
    NATIVE_ANDROID_APP_IMAGE_HOST_UNSUPPORTED_ISA_V2 = -2,
    NATIVE_ANDROID_APP_IMAGE_HOST_PATH_REJECTED_V2 = -3,
    NATIVE_ANDROID_APP_IMAGE_HOST_FILE_REJECTED_V2 = -4,
    NATIVE_ANDROID_APP_IMAGE_HOST_LINKER_FAILURE_V2 = -5,
    NATIVE_ANDROID_APP_IMAGE_HOST_SYMBOL_FAILURE_V2 = -6,
    NATIVE_ANDROID_APP_IMAGE_HOST_DESCRIPTOR_FAILURE_V2 = -7,
};

// Loads through the explicit original LoadedApk namespace with the same verified open FD.
// Read-only-system/ISA/identity checks remain independent of namespace library permissions.
extern "C" int32_t native_android_app_image_host_load_v2(
        const NativeAndroidAppImageHostLoadRequestV2* request,
        NativeAndroidAppImageHostLoadResultV2* out_result, char* error_buffer,
        size_t error_buffer_size);

extern "C" void native_android_app_image_host_release_v2(NativeAndroidAppImageHost* host);

// Rust's retained LoadedPackage image loans this handle to an owner-specific verifier.
// No load, reference transfer, namespace search, or close is performed by this borrow.
extern "C" void* native_android_app_image_host_library_v2(NativeAndroidAppImageHost* host);

// Called only after owner-table validation and before its first constructor. The original
// host keeps escaped APP callbacks/exceptions executable while still releasing FD/metadata.
extern "C" void native_android_app_image_host_mark_code_entered_v2(NativeAndroidAppImageHost* host);

// Successful construction retains host until component_destroy, keeping the descriptor and DSO
// alive even if the LoadedPackage handle is concurrently released.
extern "C" int32_t native_android_app_image_host_instantiate_application_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageFactoryRequestV2* request,
        NativeAndroidAppImageComponentV2* out_component, char* error_buffer,
        size_t error_buffer_size);

extern "C" int32_t native_android_app_image_host_instantiate_service_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageFactoryRequestV2* request,
        NativeAndroidAppImageComponentV2* out_component, char* error_buffer,
        size_t error_buffer_size);

extern "C" int32_t native_android_app_image_host_instantiate_receiver_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageFactoryRequestV2* request,
        NativeAndroidAppImageComponentV2* out_component, char* error_buffer,
        size_t error_buffer_size);

extern "C" int32_t native_android_app_image_host_instantiate_activity_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageActivityFactoryRequestV2* request,
        NativeAndroidAppImageActivityFactoryResultV2* out_result, void** out_failure, char* error_buffer,
        size_t error_buffer_size);

extern "C" int32_t native_android_app_image_host_instantiate_provider_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageProviderRequestV1* request,
        NativeAndroidAppImageComponentV2* out_component, char* error_buffer,
        size_t error_buffer_size);

extern "C" int32_t native_android_app_image_host_instantiate_backup_agent_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageBackupAgentRequestV1* request,
        NativeAndroidAppImageComponentV2* out_component, char* error_buffer,
        size_t error_buffer_size);

extern "C" void native_android_app_image_host_component_destroy_v2(
        NativeAndroidAppImageHost* host, NativeAndroidAppImageComponentV2* component);

// Domain adapters call through operation-table callbacks only after this owner verifies that the
// callback belongs to the same already-verified ELF as the component. This performs no symbol
// lookup, load, cache mutation, or callback invocation.
extern "C" uint8_t native_android_app_image_host_component_callback_owned_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageComponentV2* component,
        const void* callback);

// ActivityThread's owner-local raw-Binder validation seam. This performs the canonical
// libbinder INTERFACE_TRANSACTION through the NDK/platform bridge and compares the returned
// descriptor byte-for-byte; it does not associate a replacement AIDL class or publish a service.
extern "C" uint8_t native_activitythread_binder_matches_descriptor_v1(
        AIBinder* binder, NativeAndroidAppImageUtf8ViewV1 expected_descriptor);
