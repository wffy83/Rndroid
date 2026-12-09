// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stddef.h>
#include <stdint.h>

struct AIBinder;

#define NATIVE_STATS_COMPANION_IMAGE_ABI_V1 1u
#define NATIVE_STATS_COMPANION_IMAGE_ENTRY_V1 \
    "native_stats_companion_service_image_get_v1"

enum NativeStatsCompanionImageResultV1 {
    NATIVE_STATS_COMPANION_IMAGE_OK_V1 = 0,
    NATIVE_STATS_COMPANION_IMAGE_INVALID_ARGUMENT_V1 = 1,
    NATIVE_STATS_COMPANION_IMAGE_HOST_FAILURE_V1 = 2,
    NATIVE_STATS_COMPANION_IMAGE_LIFECYCLE_FAILURE_V1 = 3,
};

enum NativeStatsCompanionReceiverKindV1 {
    NATIVE_STATS_COMPANION_PACKAGE_RECEIVER_V1 = 1,
    NATIVE_STATS_COMPANION_USER_RECEIVER_V1 = 2,
    NATIVE_STATS_COMPANION_SHUTDOWN_RECEIVER_V1 = 3,
};

typedef struct NativeStatsCompanionUtf8ViewV1 {
    const uint8_t* data;
    size_t size;
} NativeStatsCompanionUtf8ViewV1;

typedef struct NativeStatsCompanionBytesViewV1 {
    const uint8_t* data;
    size_t size;
} NativeStatsCompanionBytesViewV1;

typedef struct NativeStatsCompanionErrorBufferV1 {
    uint8_t* data;
    size_t capacity;
    size_t size;
} NativeStatsCompanionErrorBufferV1;

// A complete synchronous Binder result. request_size_present is false unless the originating
// proxy captured the actual request size; unknown integer codes remain unmodified. A host output
// message is an owned lease valid until release_message(message_context), which the image invokes
// exactly once after copying it. An image input to is_remote_aidl_exception is borrowed and sets
// both ownership fields to null. For an operation returning a non-OK host code together with a
// nonzero exception_code, the complete Binder status is authoritative and must not be replaced by
// the host diagnostic code.
typedef struct NativeStatsCompanionBinderStatusV1 {
    int32_t exception_code;
    int32_t transaction_error;
    int32_t service_specific_error;
    int32_t request_size;
    uint8_t request_size_present;
    uint8_t reserved[3];
    NativeStatsCompanionUtf8ViewV1 message;
    void* message_context;
    void (*release_message)(void* message_context);
    // Nullable, one owned shared CallbackFailure; output only. Metadata remains diagnostic.
    void* failure;
} NativeStatsCompanionBinderStatusV1;

// One original LocalException clone; the host releases object exactly once after borrowing.
typedef struct NativeStatsCompanionOriginalExceptionV1 {
    void* object;
    const void* readout;
    void (*retain)(void* object);
    void (*release)(void* object);
} NativeStatsCompanionOriginalExceptionV1;

// Stats owns the actual Status. capture_binder_failure consumes this on every result; it never
// reconstructs a Throwable from the scalar status or diagnostic emitted by describe.
typedef struct NativeStatsCompanionOwnedBinderFailureV1 {
    void* context;
    void (*describe)(const void* context, void* output,
                     void (*emit)(void* output, const uint8_t* text, size_t size));
    void (*destroy)(void* context);
    uint8_t (*acquire_local_exception)(
            const void* context, NativeStatsCompanionOriginalExceptionV1* exception);
} NativeStatsCompanionOwnedBinderFailureV1;

// Every schedule operation consumes this task on every result. run is invoked at most once and
// destroy exactly once, after run or synchronously when the target rejects the task.
typedef struct NativeStatsCompanionTaskV1 {
    void* context;
    // Null success, otherwise transfers one owned shared CallbackFailure to the Host Handler.
    void* (*run)(void* context);
    void (*destroy)(void* context);
} NativeStatsCompanionTaskV1;

// Runs on the original supplied Handler. Null success or one owned CallbackFailure.
// Shared AlarmManager ListenerWrapper alone owns dispatch and finally acknowledgement.
typedef struct NativeStatsCompanionAlarmCallbackV1 {
    void* context;
    void* (*on_alarm)(void* context);
    void (*destroy)(void* context);
} NativeStatsCompanionAlarmCallbackV1;

typedef struct NativeStatsCompanionBroadcastDeliveryV1 {
    NativeStatsCompanionUtf8ViewV1 action;
    uint32_t intent_flags;
    uint8_t package_name_present;
    uint8_t reserved[3];
    NativeStatsCompanionUtf8ViewV1 package_name;
    NativeStatsCompanionBytesViewV1 owner_payload;
} NativeStatsCompanionBroadcastDeliveryV1;

typedef struct NativeStatsCompanionBroadcastCallbackV1 {
    void* context;
    int32_t (*on_receive)(void* context,
                          const NativeStatsCompanionBroadcastDeliveryV1* delivery,
                          NativeStatsCompanionErrorBufferV1* error, void** failure);
    void (*destroy)(void* context);
} NativeStatsCompanionBroadcastCallbackV1;

typedef struct NativeStatsCompanionReceiverSpecV1 {
    uint32_t kind;
    const NativeStatsCompanionUtf8ViewV1* actions;
    size_t action_count;
    uint8_t package_data_scheme;
    uint8_t reserved[3];
    int32_t user_id;
    uint32_t flags;
} NativeStatsCompanionReceiverSpecV1;

typedef struct NativeStatsCompanionDeviceConfigPropertyV1 {
    NativeStatsCompanionUtf8ViewV1 name;
    uint8_t value_present;
    uint8_t reserved[7];
    NativeStatsCompanionUtf8ViewV1 value;
} NativeStatsCompanionDeviceConfigPropertyV1;

typedef struct NativeStatsCompanionDeviceConfigCallbackV1 {
    void* context;
    int32_t (*on_properties)(
            void* context, NativeStatsCompanionUtf8ViewV1 namespace_name,
            uint64_t generation, const NativeStatsCompanionDeviceConfigPropertyV1* properties,
            size_t property_count, NativeStatsCompanionErrorBufferV1* error, void** failure);
    void (*destroy)(void* context);
    // Borrowed input: host retains before DeviceConfig may keep it on registration failure.
    void (*retain)(void* context);
} NativeStatsCompanionDeviceConfigCallbackV1;

typedef int32_t (*NativeStatsCompanionVisitDeviceConfigPropertiesV1)(
        void* context, NativeStatsCompanionUtf8ViewV1 namespace_name, uint64_t generation,
        const NativeStatsCompanionDeviceConfigPropertyV1* properties, size_t property_count,
        NativeStatsCompanionErrorBufferV1* error);

typedef struct NativeStatsCompanionBroadcastRequestV1 {
    NativeStatsCompanionUtf8ViewV1 action;
    uint32_t intent_flags;
    int32_t user_id;
    const NativeStatsCompanionUtf8ViewV1* required_permissions;
    size_t required_permission_count;
} NativeStatsCompanionBroadcastRequestV1;

typedef struct NativeStatsCompanionPackageInfoV1 {
    NativeStatsCompanionUtf8ViewV1 package_name;
    int32_t uid;
    int64_t version_code;
    uint8_t version_name_present;
    uint8_t reserved[7];
    NativeStatsCompanionUtf8ViewV1 version_name;
    NativeStatsCompanionUtf8ViewV1 installer_package_name;
    NativeStatsCompanionBytesViewV1 signing_certificate_blob;
} NativeStatsCompanionPackageInfoV1;

typedef int32_t (*NativeStatsCompanionVisitUsersV1)(
        void* context, const int32_t* users, size_t count,
        NativeStatsCompanionErrorBufferV1* error);
typedef int32_t (*NativeStatsCompanionVisitPackagesV1)(
        void* context, const NativeStatsCompanionPackageInfoV1* packages, size_t count,
        NativeStatsCompanionErrorBufferV1* error);

// One host-owned lease retains the actual system Context and ActivityThread. The image never
// interprets context. Every callback is a narrow forwarding operation to those original owners.
typedef struct NativeStatsCompanionHostOperationsV1 {
    uint32_t struct_size;
    uint32_t abi_version;
    void* context;
    void (*release)(void* context);

    int32_t (*enforce_calling_or_self_permission)(
            void* context, NativeStatsCompanionUtf8ViewV1 permission,
            uint8_t message_present, NativeStatsCompanionUtf8ViewV1 message,
            NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    int32_t (*check_permission)(
            void* context, NativeStatsCompanionUtf8ViewV1 permission, int32_t pid, int32_t uid,
            int32_t* result, NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);

    int32_t (*create_handler_thread)(
            void* context, NativeStatsCompanionUtf8ViewV1 name, int32_t priority,
            void** handler, NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    int32_t (*schedule_handler)(
            void* context, void* handler, NativeStatsCompanionTaskV1 task,
            NativeStatsCompanionErrorBufferV1* error);
    int32_t (*quit_handler)(
            void* context, void* handler, uint8_t safely,
            NativeStatsCompanionErrorBufferV1* error);
    void (*release_handler)(void* context, void* handler);
    int32_t (*schedule_context_main)(
            void* context, NativeStatsCompanionTaskV1 task,
            NativeStatsCompanionErrorBufferV1* error);
    uint64_t (*elapsed_realtime_millis)(void* context);

    // Called exactly once during Companion construction, before its HandlerThread is started.
    // A successful null handle preserves Context.getSystemService(ALARM_SERVICE) == null.
    int32_t (*get_alarm_manager)(
            void* context, void** alarm_manager, NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    void (*release_alarm_manager)(void* context, void* alarm_manager);
    // Listener construction is local and never performs another Context/service lookup.
    int32_t (*create_alarm_listener)(
            void* context, NativeStatsCompanionAlarmCallbackV1 callback, void** listener,
            NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    int32_t (*set_exact_elapsed_realtime_alarm)(
            void* context, void* alarm_manager, void* listener, void* handler,
            int64_t trigger_millis,
            NativeStatsCompanionUtf8ViewV1 listener_tag,
            NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    int32_t (*cancel_alarm)(
            void* context, void* alarm_manager, void* listener,
            NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    void (*release_alarm_listener)(void* context, void* listener);

    int32_t (*create_partial_wake_lock)(
            void* context, NativeStatsCompanionUtf8ViewV1 tag, void** wake_lock,
            NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    int32_t (*acquire_wake_lock)(
            void* context, void* wake_lock, NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    int32_t (*release_wake_lock)(
            void* context, void* wake_lock, NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    void (*destroy_wake_lock)(void* context, void* wake_lock);

    int32_t (*visit_user_handles)(
            void* context, uint8_t exclude_dying, void* visitor_context,
            NativeStatsCompanionVisitUsersV1 visitor,
            NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    int32_t (*visit_uid_map_packages)(
            void* context, const int32_t* users, size_t user_count, void* visitor_context,
            NativeStatsCompanionVisitPackagesV1 visitor,
            NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    int32_t (*visit_package_info)(
            void* context, NativeStatsCompanionUtf8ViewV1 package_name, int32_t uid,
            void* visitor_context, NativeStatsCompanionVisitPackagesV1 visitor,
            NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);

    // Calling register_receiver transfers one callback reference to the host, even on error.
    // Context retains it once a dispatcher is created; registration failure does not undo that.
    // release_receiver drops only the facade; explicit unregister and queued dispatcher lifetime
    // determine the final callback release. The image must not destroy the transferred reference.
    int32_t (*register_receiver)(
            void* context, const NativeStatsCompanionReceiverSpecV1* spec,
            NativeStatsCompanionBroadcastCallbackV1 callback, void** receiver,
            NativeStatsCompanionBinderStatusV1* status, NativeStatsCompanionErrorBufferV1* error);
    int32_t (*unregister_receiver)(
            void* context, void* receiver, NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    void (*release_receiver)(void* context, void* receiver);
    int32_t (*send_broadcast)(
            void* context, const NativeStatsCompanionBroadcastRequestV1* request,
            NativeStatsCompanionBinderStatusV1* status, NativeStatsCompanionErrorBufferV1* error);

    // DeviceConfig remains the real Settings client in the host image. Successful registration
    // transfers callback ownership to registration; failure leaves it with the image.
    int32_t (*register_device_config_listener)(
            void* context, NativeStatsCompanionUtf8ViewV1 namespace_name,
            NativeStatsCompanionUtf8ViewV1 calling_package,
            NativeStatsCompanionDeviceConfigCallbackV1 callback, void** registration,
            NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);
    void (*release_device_config_listener)(void* context, void* registration);
    int32_t (*read_device_config_properties)(
            void* context, NativeStatsCompanionUtf8ViewV1 namespace_name,
            NativeStatsCompanionUtf8ViewV1 calling_package, void* visitor_context,
            NativeStatsCompanionVisitDeviceConfigPropertiesV1 visitor,
            NativeStatsCompanionBinderStatusV1* status,
            NativeStatsCompanionErrorBufferV1* error);

    // Runs the original system_server MessageDigest SHA-256 operation through the platform's
    // single mature crypto owner. On success the host writes exactly 32 bytes to output. On
    // failure it leaves output unspecified, returns a nonzero host result, and may write a UTF-8
    // diagnostic to error; this operation has no Binder status.
    int32_t (*sha256)(
            void* context, NativeStatsCompanionBytesViewV1 input, uint8_t output[32],
            NativeStatsCompanionErrorBufferV1* error);

    // Exact shared Framework Binder attachment; it consumes local_context on every result and
    // calls local_release exactly once when the per-Binder interface lease ends.
    int32_t (*attach_stats_manager_local_interface)(
            void* context, struct AIBinder* binder, NativeStatsCompanionUtf8ViewV1 descriptor,
            void* local_context, const void* table, void (*local_release)(void*),
            NativeStatsCompanionErrorBufferV1* error);
    int64_t (*clear_calling_identity)(void* context);
    void (*restore_calling_identity)(void* context, int64_t token);
    int32_t (*calling_pid)(void* context);
    int32_t (*calling_uid)(void* context);
    uint8_t (*is_remote_aidl_exception)(
            void* context, const NativeStatsCompanionBinderStatusV1* status);
    void* (*capture_binder_failure)(
            void* context, NativeStatsCompanionOwnedBinderFailureV1 failure);
    // clone returns a distinct owned Runtime handle; it does not mutate the input lease.
    void* (*clone_failure)(void* context, void* failure);
    void (*release_failure)(void* context, void* failure);
    // Original Thread() constructor; consumes task on success and failure, never starts it.
    int32_t (*create_thread)(void* context, NativeStatsCompanionTaskV1 task, void** thread,
            NativeStatsCompanionBinderStatusV1* status, NativeStatsCompanionErrorBufferV1* error);
    int32_t (*start_thread)(void* context, void* thread,
            NativeStatsCompanionBinderStatusV1* status, NativeStatsCompanionErrorBufferV1* error);
    void (*release_thread)(void* context, void* thread);
} NativeStatsCompanionHostOperationsV1;

typedef struct NativeStatsCompanionImageOperationsV1 {
    uint32_t struct_size;
    uint32_t abi_version;
    NativeStatsCompanionUtf8ViewV1 apex_name;
    NativeStatsCompanionUtf8ViewV1 lifecycle_class_name;
    // Lifecycle construction retains only the original Context/ActivityThread host lease. On
    // success construct takes ownership of it; on failure the caller retains it. Concrete
    // StatsCompanion/StatsManager construction remains at the start of on_start, matching API 34.
    // All later calls are synchronous; destroy releases the lease exactly once.
    int32_t (*construct)(
            const NativeStatsCompanionHostOperationsV1* host, void** instance,
            NativeStatsCompanionErrorBufferV1* error);
    // on_start owns concrete construction and the original two-publication try/catch order inside
    // the APEX image. Construction errors escape; publication errors are logged and consumed.
    int32_t (*on_start)(void* instance, NativeStatsCompanionErrorBufferV1* error, void** failure);
    int32_t (*on_boot_phase)(
            void* instance, int32_t phase, NativeStatsCompanionErrorBufferV1* error,
            void** failure);
    void (*destroy)(void* instance);
} NativeStatsCompanionImageOperationsV1;

#ifdef __cplusplus
extern "C" {
#endif

__attribute__((visibility("default"))) const NativeStatsCompanionImageOperationsV1*
native_stats_companion_service_image_get_v1(void);

#ifdef __cplusplus
}
#endif
