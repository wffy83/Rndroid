// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <android/binder_ibinder.h>
#include <stddef.h>
#include <stdint.h>

// V3 replaces V2: notification and Handler failures carry shared Runtime owned references,
// not a delayed poison string. Integration supplies raw owner facts/effects only. Settings API
// policy and ordering stay in the retained SettingsProvider image DSO.
#define NATIVE_SETTINGS_PROVIDER_IMAGE_HOST_ABI_V3 3u
#define NATIVE_SETTINGS_PROVIDER_IMAGE_HOST_ENTRY_V3 \
    "native_settings_provider_system_process_image_get_v3"

typedef struct NativeSettingsProviderUtf8ViewV3 NativeSettingsProviderUtf8ViewV3;
typedef struct NativeSettingsProviderMutableBytesV3 NativeSettingsProviderMutableBytesV3;
typedef struct NativeSettingsProviderMutableUserIdsV3 NativeSettingsProviderMutableUserIdsV3;
typedef struct NativeSettingsProviderBytesViewV3 NativeSettingsProviderBytesViewV3;
typedef struct NativeSettingsProviderErrorBufferV3 NativeSettingsProviderErrorBufferV3;
typedef struct NativeSettingsProviderScheduledTaskV3 NativeSettingsProviderScheduledTaskV3;
typedef struct NativeSettingsProviderNotificationResultV3 NativeSettingsProviderNotificationResultV3;
typedef struct NativeSettingsProviderPackageFactsV3 NativeSettingsProviderPackageFactsV3;
typedef struct NativeSettingsProviderDependencyOperationsV3
        NativeSettingsProviderDependencyOperationsV3;
typedef struct NativeSettingsProviderConstructRequestV3 NativeSettingsProviderConstructRequestV3;
typedef struct NativeSettingsProviderAttachInfoV3 NativeSettingsProviderAttachInfoV3;
typedef struct NativeSettingsProviderSystemProcessImageOperationsV3
        NativeSettingsProviderSystemProcessImageOperationsV3;

struct NativeSettingsProviderUtf8ViewV3 {
    const uint8_t* data;
    size_t size;
};
struct NativeSettingsProviderMutableBytesV3 {
    uint8_t* data;
    size_t size;
};
struct NativeSettingsProviderMutableUserIdsV3 {
    int32_t* data;
    uint32_t capacity;
};
struct NativeSettingsProviderBytesViewV3 {
    const uint8_t* data;
    size_t size;
};
struct NativeSettingsProviderErrorBufferV3 {
    uint8_t* data;
    size_t capacity;
    size_t size;
};
struct NativeSettingsProviderScheduledTaskV3 {
    void* context;
    // Transfers one shared CallbackFailure owned handle; null means successful dispatch.
    void* (*run)(void* context);
    void (*destroy)(void* context);
};
// schedule_main_task consumes the task only on success and eventually calls exactly run or
// destroy. A closed Looper consumes/destroys the task and still returns success, matching the
// ignored boolean from Settings MyHandler.sendMessage. On actual adapter failure the image
// calls destroy before returning. The caller adopts a non-null run result with the shared
// CallbackFailure.from_owned_handle and returns it through the same fallible Handler callback.
struct NativeSettingsProviderNotificationResultV3 {
    void* failure;
    uint8_t security_exception;
    uint8_t reserved[7];
};
// notify_content_change returns null failure/zero flag on success, or one shared owned failure.
// security_exception is the actual notify exception's SecurityException category, never a
// diagnostic-string inference. Settings applies its original catch and passes that reference
// to report_notification_security, which consumes it while logging the supplied message and
// original Throwable. The report callback returns null or a new owned logging failure.

#ifdef __cplusplus
enum NativeSettingsProviderTableV3 : uint32_t {
#else
enum NativeSettingsProviderTableV3 {
#endif
    NATIVE_SETTINGS_PROVIDER_TABLE_SYSTEM_V3 = 0,
    NATIVE_SETTINGS_PROVIDER_TABLE_GLOBAL_V3 = 1,
    NATIVE_SETTINGS_PROVIDER_TABLE_SECURE_V3 = 2,
    NATIVE_SETTINGS_PROVIDER_TABLE_CONFIG_V3 = 3,
};
#ifdef __cplusplus
enum NativeSettingsProviderAppOpModeV3 : int32_t {
#else
enum NativeSettingsProviderAppOpModeV3 {
#endif
    NATIVE_SETTINGS_PROVIDER_APP_OP_ALLOWED_V3 = 0,
    NATIVE_SETTINGS_PROVIDER_APP_OP_IGNORED_V3 = 1,
    NATIVE_SETTINGS_PROVIDER_APP_OP_ERRORED_V3 = 2,
    NATIVE_SETTINGS_PROVIDER_APP_OP_DEFAULT_V3 = 3,
    NATIVE_SETTINGS_PROVIDER_APP_OP_FOREGROUND_V3 = 4,
};
struct NativeSettingsProviderPackageFactsV3 {
    uint32_t struct_size;
    uint32_t target_sdk_version;
    uint32_t uid;
    uint8_t is_system_app;
    uint8_t is_signed_with_platform_key;
    uint8_t is_test_only;
    uint8_t is_instant_app;
    uint8_t is_privileged_app;
    uint8_t is_persistent;
    // Nullable ApplicationInfo. Zero means no package; the other fields are not facts.
    uint8_t is_available;
    uint8_t reserved[1];
};

struct NativeSettingsProviderBootPackageV3 {
    NativeSettingsProviderUtf8ViewV3 name;
    NativeSettingsProviderPackageFactsV3 facts;
};
// One synchronous borrowed Package snapshot. The visitor copies any retained data.
typedef int32_t (*NativeSettingsProviderVisitBootPackagesV3)(void*,
        NativeSettingsProviderUtf8ViewV3, const struct NativeSettingsProviderBootPackageV3*,
        size_t, NativeSettingsProviderErrorBufferV3*);
typedef int32_t (*NativeSettingsProviderVisitSsaidUidsV3)(void*, const uint32_t*, size_t,
        NativeSettingsProviderErrorBufferV3*);

// Same-process IUserRestrictionsListener target. Arrays are borrowed true-key snapshots for the
// duration of on_change only. Success of registration transfers context ownership; failure leaves
// ownership with the caller. The original User registry retains the listener permanently (no
// unregister and no immediate replay). The host pins the same image through invocation/destruction.
struct NativeSettingsProviderRestrictionsCallbackV3 {
    void* context;
    int32_t (*on_change)(void*, int32_t, const NativeSettingsProviderUtf8ViewV3*, size_t,
                         const NativeSettingsProviderUtf8ViewV3*, size_t,
                         NativeSettingsProviderErrorBufferV3*);
    void (*destroy)(void*);
};

struct NativeSettingsProviderBroadcastCallbackV3 {
    void* context;
    int32_t (*on_receive)(void*, NativeSettingsProviderUtf8ViewV3,
                          NativeSettingsProviderUtf8ViewV3, uint8_t,
                          NativeSettingsProviderBytesViewV3, int32_t,
                          NativeSettingsProviderErrorBufferV3*);
    void (*destroy)(void*);
};

// Endpoint-scoped primitive projections. `context` is the exact graph retained by this provider,
// never a lookup registry. Except for the two typed notification callbacks described above,
// callbacks return zero on success and write a stable diagnostic on owner failure. No callback
// may implement Settings policy or reorder a Settings mutation.
// Byte-producing callbacks must fill the complete requested output before returning success.
// notify_content_change is one ContentResolver.notifyChange(uri, null, true, user)-equivalent
// effect for the URI/user already selected by Settings; backup_data_changed is one exact
// BackupManager.dataChanged(package) effect. schedule_main_task posts on the SettingsRegistry's
// distinct synchronous MyHandler on the existing main Looper, not ActivityThread H or a new
// executor/thread. Dependencies and their image remain retained until queued task destruction.
// get_alive_user_ids and get_profile_ids_with_disabled each fill one coherent User-owner snapshot
// in a single callback and return its element count, never a live count/index view. profile_parent
// reports nullable UserInfo as `(parent_id, has_parent)`; Settings applies the no-parent fallback.
struct NativeSettingsProviderDependencyOperationsV3 {
    uint32_t struct_size;
    uint32_t abi_version;
    void* context;
    void (*release_context)(void* context);
    int32_t (*schedule_main_task)(void*, NativeSettingsProviderScheduledTaskV3,
                                  NativeSettingsProviderErrorBufferV3*);
    int32_t (*fill_secure_random)(void*, NativeSettingsProviderMutableBytesV3,
                                  NativeSettingsProviderErrorBufferV3*);
    int32_t (*hmac_sha256)(void*, NativeSettingsProviderBytesViewV3,
                           NativeSettingsProviderBytesViewV3, NativeSettingsProviderMutableBytesV3,
                           NativeSettingsProviderErrorBufferV3*);
    int32_t (*check_permission)(void*, NativeSettingsProviderUtf8ViewV3, int32_t, uint32_t,
                                uint8_t*, NativeSettingsProviderErrorBufferV3*);
    int32_t (*package_belongs_to_uid)(void*, NativeSettingsProviderUtf8ViewV3, uint32_t, uint8_t*,
                                      NativeSettingsProviderErrorBufferV3*);
    int32_t (*get_package_facts)(void*, NativeSettingsProviderUtf8ViewV3, int32_t,
                                 NativeSettingsProviderPackageFactsV3*,
                                 NativeSettingsProviderErrorBufferV3*);
    int32_t (*get_boot_packages)(void*, void*, NativeSettingsProviderVisitBootPackagesV3,
                                NativeSettingsProviderErrorBufferV3*);
    int32_t (*get_ssaid_package_uids)(void*, int32_t, void*, NativeSettingsProviderVisitSsaidUidsV3,
                                    NativeSettingsProviderErrorBufferV3*);
    int32_t (*handle_incoming_user)(void*, int32_t, uint32_t, int32_t, int32_t*,
                                    NativeSettingsProviderErrorBufferV3*);
    int32_t (*current_user_id)(void*, int32_t*, NativeSettingsProviderErrorBufferV3*);
    int32_t (*user_exists)(void*, int32_t, uint8_t*, NativeSettingsProviderErrorBufferV3*);
    int32_t (*is_user_setting_restricted)(void*, NativeSettingsProviderUtf8ViewV3, int32_t,
                                          NativeSettingsProviderUtf8ViewV3, uint8_t, uint32_t,
                                          uint8_t*, NativeSettingsProviderErrorBufferV3*);
    int32_t (*profile_parent)(void*, int32_t, int32_t*, uint8_t*,
                              NativeSettingsProviderErrorBufferV3*);
    int32_t (*get_alive_user_ids)(void*, NativeSettingsProviderMutableUserIdsV3, uint32_t*,
                                  NativeSettingsProviderErrorBufferV3*);
    int32_t (*is_user_running)(void*, int32_t, uint8_t*, NativeSettingsProviderErrorBufferV3*);
    int32_t (*get_profile_ids_with_disabled)(void*, int32_t, NativeSettingsProviderMutableUserIdsV3,
                                             uint32_t*, NativeSettingsProviderErrorBufferV3*);
    int32_t (*is_compat_change_enabled)(void*, uint64_t, uint32_t, uint8_t*,
                                        NativeSettingsProviderErrorBufferV3*);
    int32_t (*note_write_settings_app_op)(void*, uint32_t, NativeSettingsProviderUtf8ViewV3,
                                          NativeSettingsProviderUtf8ViewV3, uint8_t, int32_t*,
                                          NativeSettingsProviderErrorBufferV3*);
    NativeSettingsProviderNotificationResultV3 (*notify_content_change)(
            void*, NativeSettingsProviderUtf8ViewV3, int32_t);
    void* (*report_notification_security)(void*, NativeSettingsProviderUtf8ViewV3, void*);
    int32_t (*backup_data_changed)(void*, NativeSettingsProviderUtf8ViewV3,
                                   NativeSettingsProviderErrorBufferV3*);
    int32_t (*register_user_restrictions_listener)(void*, NativeSettingsProviderRestrictionsCallbackV3,
                                                   NativeSettingsProviderErrorBufferV3*);
    // taken is set to one as soon as the host owns the callback. It may be one on failure:
    // Context retains its receiver after a partial registration, matching the original lifecycle.
    int32_t (*register_user_receiver)(void*, NativeSettingsProviderBroadcastCallbackV3,
                                      const NativeSettingsProviderUtf8ViewV3*, size_t, uint8_t*,
                                      NativeSettingsProviderErrorBufferV3*);
    int32_t (*register_package_monitor)(void*, NativeSettingsProviderBroadcastCallbackV3,
                                        int32_t, uint8_t, uint8_t*, NativeSettingsProviderErrorBufferV3*);
    // Does not return: uncaught native registration failures enter the existing terminal path.
    void (*fail_registration)(void*, NativeSettingsProviderUtf8ViewV3);
    // Actual provider Context Resources: kind 1=getBoolean, 2=getInteger, 3=getString,
    // 4=getFraction(base,parent). The synchronous, exactly-once callback carries u32 data
    // (signed integer / IEEE float bits) plus complete borrowed UTF-8 bytes for strings.
    int32_t (*read_default_resource)(void*, uint32_t kind, uint32_t id, int32_t base,
                                    int32_t parent_base, void* receiver,
                                    void (*receive)(void*, uint32_t, const uint8_t*, size_t),
                                    NativeSettingsProviderErrorBufferV3*);
    // TelephonyManager.getSupportedModemCount against the same provider Context resources.
    int32_t (*supported_modems)(void*, int32_t*, NativeSettingsProviderErrorBufferV3*);
    // Success transfers one original Resources XML cursor; use native_resources_xml_release.
    int32_t (*open_default_xml)(void*, uint32_t, void**, NativeSettingsProviderErrorBufferV3*);
    int32_t (*database_path)(void*, const uint8_t*, size_t, void*,
            void (*)(void*, uint32_t, const uint8_t*, size_t), NativeSettingsProviderErrorBufferV3*);
    int32_t (*string_argument)(void*, uint32_t, const uint8_t*, size_t, void*,
            void (*)(void*, uint32_t, const uint8_t*, size_t), NativeSettingsProviderErrorBufferV3*);
};

struct NativeSettingsProviderConstructRequestV3 {
    uint32_t struct_size;
    uint32_t reserved;
    uint64_t endpoint_id;
    uint32_t max_supported_users;
    uint32_t uid;
    int32_t user_id;
    uint32_t reserved2;
    uint64_t package_generation;
    NativeSettingsProviderUtf8ViewV3 package_name;
    NativeSettingsProviderUtf8ViewV3 process_name;
    NativeSettingsProviderUtf8ViewV3 class_name;
    NativeSettingsProviderUtf8ViewV3 authority;
    const NativeSettingsProviderDependencyOperationsV3* dependencies;
    // Borrowed public ContentProvider override metadata. The existing construct
    // returns its same-DSO table; no private export-transport callback is introduced.
    const void** provider_operations;
    // One original constructor failure, adopted while the same image remains retained.
    void** original_failure;
};
struct NativeSettingsProviderAttachInfoV3 {
    uint32_t struct_size;
    uint32_t reserved;
    uint64_t endpoint_id;
    uint32_t uid;
    int32_t user_id;
    uint64_t package_generation;
    NativeSettingsProviderUtf8ViewV3 package_name;
    NativeSettingsProviderUtf8ViewV3 process_name;
    NativeSettingsProviderUtf8ViewV3 class_name;
    NativeSettingsProviderUtf8ViewV3 authority;
    uint8_t direct_boot_aware;
    uint8_t single_user;
    uint8_t exported;
    uint8_t multiprocess;
};
#ifdef __cplusplus
enum NativeSettingsProviderImageStatusV3 : int32_t {
#else
enum NativeSettingsProviderImageStatusV3 {
#endif
    NATIVE_SETTINGS_PROVIDER_IMAGE_OK_V3 = 0,
    NATIVE_SETTINGS_PROVIDER_IMAGE_INVALID_ARGUMENT_V3 = 1,
    NATIVE_SETTINGS_PROVIDER_IMAGE_OWNER_FAILURE_V3 = 2,
    NATIVE_SETTINGS_PROVIDER_IMAGE_LIFECYCLE_FAILURE_V3 = 3,
};
struct NativeSettingsProviderSystemProcessImageOperationsV3 {
    uint32_t struct_size;
    uint32_t abi_version;
    NativeSettingsProviderUtf8ViewV3 package_name;
    NativeSettingsProviderUtf8ViewV3 process_name;
    NativeSettingsProviderUtf8ViewV3 class_name;
    NativeSettingsProviderUtf8ViewV3 authority;
    int32_t (*construct)(const NativeSettingsProviderConstructRequestV3*, void**,
                         NativeSettingsProviderErrorBufferV3*);
    int32_t (*attach_info)(void*, const NativeSettingsProviderAttachInfoV3*,
                           NativeSettingsProviderErrorBufferV3*);
    // Null succeeds; nonnull transfers one owned original CallbackFailure to the caller.
    void* (*on_create)(void*);
    int32_t (*acknowledge_publication)(void*, uint64_t, NativeSettingsProviderErrorBufferV3*);
    int32_t (*detach)(void*, uint64_t, NativeSettingsProviderErrorBufferV3*);
    int32_t (*start_user)(void*, int32_t, NativeSettingsProviderErrorBufferV3*);
    int32_t (*stop_user)(void*, int32_t, NativeSettingsProviderErrorBufferV3*);
    int32_t (*remove_user)(void*, int32_t, NativeSettingsProviderErrorBufferV3*);
    void (*destroy)(void*);
};

#ifdef __cplusplus
extern "C" {
#endif
__attribute__((visibility("default"))) const NativeSettingsProviderSystemProcessImageOperationsV3*
native_settings_provider_system_process_image_get_v3(void);
#ifdef __cplusplus
}
#endif
