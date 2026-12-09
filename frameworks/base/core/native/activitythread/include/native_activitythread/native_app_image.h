// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <cstddef>
#include <cstdint>

// Versioned genuine Android component callbacks of one package's loadable Native image.
// Artifact metadata is read from the standard ELF header/notes, not an APP owner operation.
#define NATIVE_ANDROID_APP_IMAGE_ABI_VERSION_V2 2u
#define NATIVE_ANDROID_APP_IMAGE_ID_SIZE_V2 32u

struct NativeAndroidAppImageUtf8ViewV1 {
    const uint8_t* data;
    size_t size;
};

// Generic envelope used by Provider and Backup domain operation tables. Payload bytes are owned by
// the caller and interpreted only by the selected versioned domain ABI. Request handles are
// borrowed for the synchronous call. Response handles transfer ownership to the caller whenever
// written, including malformed/error responses which the host closes fail-safe.
struct NativeAndroidAppImageDomainRequestV1;
struct NativeAndroidAppImageDomainResponseV1;
using NativeAndroidAppImageDomainDispatchV1 =
        int32_t (*)(void* instance, const NativeAndroidAppImageDomainRequestV1* request,
                    NativeAndroidAppImageDomainResponseV1* response);

struct NativeAndroidAppImageDomainRequestV1 {
    uint32_t struct_size;
    uint32_t operation;
    const uint8_t* payload;
    uint64_t payload_size;
    const int32_t* handles;
    uint32_t handle_count;
    uint32_t reserved;
    // Optional reverse host capability. A component may retain this pair only when its domain
    // operation explicitly grants that lifetime; Provider attach grants it until component destroy.
    void* host_context;
    NativeAndroidAppImageDomainDispatchV1 host_dispatch;
};

struct NativeAndroidAppImageDomainResponseV1 {
    uint32_t struct_size;
    uint32_t reserved;
    uint8_t* payload;
    uint64_t payload_capacity;
    uint64_t payload_size;
    int32_t* handles;
    uint32_t handle_capacity;
    uint32_t handle_count;
    uint8_t* error_buffer;
    uint32_t error_capacity;
    uint32_t error_size;
};

// D03 lifecycle callbacks use a V2 envelope. It deliberately stays distinct from the existing
// Provider/Backup V1 envelope: Service.onBind may transfer one stable NDK Binder strong reference,
// while every other operation must leave binder null. host_context/host_dispatch are narrow
// reverse capabilities owned by ActivityThread; their operation-specific lifetime is documented
// below. No callback may unwind across this boundary.
struct AIBinder;
struct NativeAndroidAppImageLifecycleRequestV2;
struct NativeAndroidAppImageLifecycleResponseV2;
using NativeAndroidAppImageLifecycleDispatchV2 =
        int32_t (*)(void* instance, const NativeAndroidAppImageLifecycleRequestV2* request,
                    NativeAndroidAppImageLifecycleResponseV2* response);
using NativeAndroidAppImageLifecycleHostDispatchV2 = int32_t (*)(
        const void* host_context, const NativeAndroidAppImageLifecycleRequestV2* request,
        NativeAndroidAppImageLifecycleResponseV2* response);

struct NativeAndroidAppImageLifecycleRequestV2 {
    uint32_t struct_size;
    uint32_t operation;
    const uint8_t* payload;
    uint64_t payload_size;
    // Borrowed opaque capability. Host mutation is only through the dispatch implementation's
    // owner-local interior state; an image must not write through this pointer.
    const void* host_context;
    NativeAndroidAppImageLifecycleHostDispatchV2 host_dispatch;
    // Borrowed original selected Application/Context SDK views for this delivery only.
    // A background Runnable must retain the Reference before onReceive returns.
    const void* outer_application_reference;
    const void* receiver_context;
    // Borrowed same-version inward SourceBinding. Its resident owner keeps a weak
    // edge to the original published Application; outgoing work still acquires
    // a strong original source before queue/foreign acceptance.
    const void* source_binding;
};

struct NativeAndroidAppImageLifecycleResponseV2 {
    uint32_t struct_size;
    uint32_t reserved;
    uint8_t* payload;
    uint64_t payload_capacity;
    uint64_t payload_size;
    uint8_t* error_buffer;
    uint32_t error_capacity;
    uint32_t error_size;
    // A transferred AIBinder strong reference. Only SERVICE_ON_BIND may set this field.
    AIBinder* binder;
};

enum NativeAndroidAppImageLifecycleStatusV2 : int32_t {
    NATIVE_ANDROID_APP_IMAGE_LIFECYCLE_OK_V2 = 0,
    NATIVE_ANDROID_APP_IMAGE_LIFECYCLE_ERROR_V2 = 1,
    // An app-image lifecycle callback reached the already-captured API-34 managed exception
    // candidate for its source-equivalent ActivityThread component boundary. The image supplies
    // the exact contextual RuntimeException projection, but must not make or substitute the
    // process Instrumentation decision: ActivityThread revalidates this producer against the
    // retained LoadedApk/image tuple and invokes its concrete Instrumentation owner first. V2 is
    // valid only for the current bind carrier's absent instrumentationName, which selects AOSP's
    // concrete default Instrumentation/false decision. A future non-default instrumentation bind
    // must carry and attach its own generation-bound image endpoint before component publication;
    // it may not reuse this default decision. A private error string, panic marker, or the
    // pre-wrapper component failure is not this outcome. This is not a generic error carrier:
    // `payload` must be exactly the
    // NativeAndroidAppImageParcelableCrashInfoV1 byte grammar below, `error_size` must be zero,
    // and `binder` must be null.  The synchronous ActivityThread caller reports that exact
    // projection through RuntimeInit, after stopProfiling, before entering its existing
    // unconditional kill/exit path.
    // Any malformed, partial, or legacy string-only response is rejected rather than being
    // projected into a crash payload.
    NATIVE_ANDROID_APP_IMAGE_LIFECYCLE_UNCAUGHT_CRASH_V2 = 2,
};

// Byte grammar carried in a V2 lifecycle response when status is
// NATIVE_ANDROID_APP_IMAGE_LIFECYCLE_UNCAUGHT_CRASH_V2.  This remains inside the existing V2
// payload buffer, so NativeAndroidAppImageLifecycleResponseV2's binary layout is unchanged.
// Every multibyte scalar is little-endian and the stream has no alignment padding or trailing
// bytes:
//
//   u32 schema_version (= 1)
//   OptionalUtf16 exception_handler_class_name
//   OptionalUtf16 exception_class_name
//   OptionalUtf16 exception_message
//   OptionalUtf16 throw_file_name
//   OptionalUtf16 throw_class_name
//   OptionalUtf16 throw_method_name
//   i32 throw_line_number
//   OptionalUtf16 stack_trace
//   OptionalUtf16 crash_tag
//
// OptionalUtf16 is `u8 present`; when present is 1, it is followed by `u32 code_unit_count` and
// exactly that many raw `u16` Java UTF-16 code units.  A present value may contain unpaired
// surrogates and must not be normalized or transcoded.  A non-present value is exactly one zero
// byte with no length field.  For API-34 `new ParcelableCrashInfo(Throwable)`,
// exception_handler_class_name, exception_class_name, throw_class_name, throw_method_name, and
// stack_trace must be present and non-empty; exception_message and throw_file_name may be null;
// crash_tag must be null. exception_message and stack_trace must also preserve CrashInfo's API-34
// sanitizeString result: values through 20 Ki UTF-16 code units are unchanged, while longer
// values retain the first and last 10 Ki around the canonical "\n[TRUNCATED N CHARS]\n" marker.
// This is intentionally a one-way exact-exception outcome, not a general purpose lifecycle
// payload or Throwable/Bundle ABI.
#define NATIVE_ANDROID_APP_IMAGE_PARCELABLE_CRASH_INFO_SCHEMA_V1 1u

#define NATIVE_ANDROID_APP_IMAGE_APPLICATION_INTERFACE_ABI_V7 7u
#define NATIVE_ANDROID_APP_IMAGE_APPLICATION_DOMAIN_V3 UINT64_C(0x4150504c49434154)
struct NativeAndroidAppImageApplicationOperationsV3 {
    uint32_t struct_size;
    uint32_t reserved;
    uint64_t domain;
    // Returns one owned CallbackFailure, or null on success. Status/response are synchronous.
    void* (*dispatch)(void* instance, const NativeAndroidAppImageLifecycleRequestV2* request,
                      NativeAndroidAppImageLifecycleResponseV2* response, int32_t* status);
};

// Public Context.getResources owned SDK result. The API handle is borrowed from this
// exact retained Resources object; null handle also denotes nonnull Resources.mSystem.
struct NativeAndroidAppImageResourcesReferenceV2 {
    const void* data;
    void (*retain)(const void* data);
    void (*release)(const void* data);
    uintptr_t class_identity;
};
struct NativeAndroidAppImageResourcesResultV2 {
    uint32_t struct_size;
    uint32_t present;
    NativeAndroidAppImageResourcesReferenceV2 resources;
    const void* read_handle;
};
struct NativeAndroidAppImageApplicationOperationsV7 {
    NativeAndroidAppImageApplicationOperationsV3 prefix;
    // Success transfers one Resources reference when present=1; present=0 is legal null.
    // Failure returns one owned CallbackFailure. Caller initializes output before calling.
    // This resource-only virtual may run on Binder's instantaneous caller. It
    // reads the same synchronized resource fields, not a main-local facade, with
    // the actual component/image rooted through output/error cleanup and return.
    void* (*get_resources)(void* instance, NativeAndroidAppImageResourcesResultV2* result);
    // Finite immutable declaring constructors of this SAME LoadedApk/image.
    // No Application/main-local instance is passed: the selected original
    // DrawableWrapper constructor runs on its real MODEL caller. The code
    // Reference is an independent source held through result/error/release.
    void* (*create_declared_drawable)(const uint16_t* name, size_t length,
            bool* present, NativeAndroidAppImageResourcesReferenceV2* result);
    // Same LoadedApk's finite View constructors for LayoutInflater.createView.
    // Context/AttributeSet are same-version synchronous SDK loans; success
    // transfers the actual complete View reference when present is true.
    void* (*create_declared_view)(const uint16_t* name, size_t length,
            const void* context, const void* attributes, bool* present,
            NativeAndroidAppImageResourcesReferenceV2* result);

};

enum NativeAndroidAppImageApplicationOperationV2 : uint32_t {
    NATIVE_ANDROID_APP_IMAGE_APPLICATION_ON_CREATE_V2 = 2,
    NATIVE_ANDROID_APP_IMAGE_APPLICATION_ON_TERMINATE_V2 = 4,
    // 5 remains reserved: Application has no package-cache broadcast callback.
    NATIVE_ANDROID_APP_IMAGE_APPLICATION_ON_LOW_MEMORY_V2 = 6,
    NATIVE_ANDROID_APP_IMAGE_APPLICATION_ON_TRIM_MEMORY_V2 = 7,
};

// PermissionController is the sole API-34 Application image which receives an Application
// construction capability. Each operation transfers one strong reference to its exact private
// owner Binder and is accepted exactly once during the synchronous constructor call. Other
// Application images receive no host capability. The image must not retain host_context or
// host_dispatch after its constructor returns.
enum NativeAndroidPermissionControllerApplicationHostOperationV2 : uint32_t {
    NATIVE_ANDROID_PERMISSION_CONTROLLER_HOST_PACKAGE_V2 = 1,
    NATIVE_ANDROID_PERMISSION_CONTROLLER_HOST_PERMISSION_BACKEND_V2 = 2,
    NATIVE_ANDROID_PERMISSION_CONTROLLER_HOST_PERMISSION_MANAGER_V2 = 3,
    NATIVE_ANDROID_PERMISSION_CONTROLLER_HOST_APP_OPS_V2 = 4,
    NATIVE_ANDROID_PERMISSION_CONTROLLER_HOST_ROLE_V2 = 5,
};

#define NATIVE_ANDROID_APP_IMAGE_SERVICE_INTERFACE_ABI_V4 4u
#define NATIVE_ANDROID_APP_IMAGE_SERVICE_DOMAIN_V3 UINT64_C(0x5345525649434520)

// Service ABI4 keeps the ABI3 two-callback table and V2 request/response envelopes, and
// requires operation 13's original constructor fields before Service.attach. The typed
// callback returns the actual failure through the shared Handler/Thread owner, not a String.
// `status` is a borrowed, writable LifecycleStatusV2 output for this synchronous call.
// Null return means no typed failure; status/response retain the V2 result contract. Non-null
// transfers exactly one owned libnative_handler_runtime failure reference: status must be ERROR,
// payload_size must be zero, and binder must be null. The host adopts that original reference
// (CallbackFailure::from_owned_handle) and releases it through the allocating shared owner,
// including on malformed-response paths. C++ consumers use native_handler_runtime_failure_release
// from native_handler/runtime.h. No caller may infer a Throwable class, recapture its stack, or
// substitute error_buffer/ParcelableCrashInfo for that original failure. Callbacks cannot unwind.
using NativeAndroidAppImageServiceLifecycleDispatchV3 = void* (*)(
        void* instance, const NativeAndroidAppImageLifecycleRequestV2* request,
        NativeAndroidAppImageLifecycleResponseV2* response, int32_t* status);

struct NativeAndroidAppImageServiceOperationsV3 {
    uint32_t struct_size;
    uint32_t reserved;
    uint64_t domain;
    // Diagnostic dispatcher prefix, still validated as image-owned. The actual Service
    // lifecycle path requires dispatch_typed below; ActivityThread loads only ABI4 components.
    NativeAndroidAppImageLifecycleDispatchV2 dispatch;
    NativeAndroidAppImageServiceLifecycleDispatchV3 dispatch_typed;
};

enum NativeAndroidAppImageServiceOperationV2 : uint32_t {
    NATIVE_ANDROID_APP_IMAGE_SERVICE_ON_CREATE_V2 = 1,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_ON_START_COMMAND_V2 = 2,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_ON_TASK_REMOVED_V2 = 3,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_ON_BIND_V2 = 4,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_ON_REBIND_V2 = 5,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_ON_UNBIND_V2 = 6,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_ON_DESTROY_V2 = 7,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_ON_TIMEOUT_V2 = 8,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_ON_LOW_MEMORY_V2 = 9,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_ON_TRIM_MEMORY_V2 = 10,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_OBJECT_TO_STRING_V2 = 11,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_IDENTITY_HASH_CODE_V2 = 12,
    // Synchronously borrows the existing ServiceConstructorRequest SDK projection;
    // receive returns the concrete class/simple name and nullable original IME superclass.
    NATIVE_ANDROID_APP_IMAGE_SERVICE_CONSTRUCTOR_FIELDS_V4 = 13,
};

enum NativeAndroidAppImageServiceHostOperationV2 : uint32_t {
    NATIVE_ANDROID_APP_IMAGE_SERVICE_HOST_START_FOREGROUND_V2 = 1,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_HOST_START_FOREGROUND_WITH_TYPE_V2 = 2,
    NATIVE_ANDROID_APP_IMAGE_SERVICE_HOST_STOP_FOREGROUND_V2 = 3,
};

#define NATIVE_ANDROID_APP_IMAGE_RECEIVER_INTERFACE_ABI_V2 2u
#define NATIVE_ANDROID_APP_IMAGE_RECEIVER_DOMAIN_V2 UINT64_C(0x5245434549564552)
struct NativeAndroidAppImageReceiverOperationsV2 {
    uint32_t struct_size;
    uint32_t reserved;
    uint64_t domain;
    // The same owned CallbackFailure contract as Application/Service, no string error carrier.
    NativeAndroidAppImageServiceLifecycleDispatchV3 dispatch;
};

enum NativeAndroidAppImageReceiverOperationV2 : uint32_t {
    NATIVE_ANDROID_APP_IMAGE_RECEIVER_ON_RECEIVE_V2 = 1,
};

enum NativeAndroidAppImageReceiverHostOperationV2 : uint32_t {
    NATIVE_ANDROID_APP_IMAGE_RECEIVER_HOST_GET_RESULT_V2 = 1,
    NATIVE_ANDROID_APP_IMAGE_RECEIVER_HOST_SET_RESULT_V2 = 2,
    NATIVE_ANDROID_APP_IMAGE_RECEIVER_HOST_ABORT_V2 = 3,
    NATIVE_ANDROID_APP_IMAGE_RECEIVER_HOST_CLEAR_ABORT_V2 = 4,
    NATIVE_ANDROID_APP_IMAGE_RECEIVER_HOST_GO_ASYNC_V2 = 5,
    NATIVE_ANDROID_APP_IMAGE_RECEIVER_HOST_FINISH_V2 = 6,
    NATIVE_ANDROID_APP_IMAGE_RECEIVER_HOST_RELEASE_V2 = 7,
};

// Activity has its own same-cohort typed contract, not the Service reverse-host envelope.
// Every Reference below is borrowed for the synchronous call unless a result transfers it.
// Only its allocating SDK owner interprets data; a paired handle never substitutes for a lease.
#define NATIVE_ANDROID_APP_IMAGE_ACTIVITY_INTERFACE_ABI_V6 6u
// Result-only field-support contract: requests and the operations table remain V4.
// V5 selects constructor-issued relative Fields only after full host/Rust validation.
#define NATIVE_ANDROID_APP_IMAGE_ACTIVITY_INTERFACE_ABI_V7 7u
#define NATIVE_ANDROID_APP_IMAGE_ACTIVITY_DOMAIN_V2 UINT64_C(0x4143544956495459)
using NativeAndroidAppImageObjectReferenceV2 = NativeAndroidAppImageResourcesReferenceV2;
struct NativeAndroidAppImageThemeSdkViewV2 {
    NativeAndroidAppImageObjectReferenceV2 object;
    const void* handle;
};
struct NativeAndroidAppImageXmlParserSdkViewV2 {
    NativeAndroidAppImageObjectReferenceV2 object;
    // Borrowed same Cursor, including the shared closed state. No cross-thread promise.
    void* handle;
};
// Original constructor Context plus that SAME allocating owner's class facet.
// The resident owner validates the pair; no APP interprets a Framework layout.
struct NativeAndroidViewConstructorContextV1;
using NativeAndroidComponentRootV1 = void* (*)(const void*, bool, bool*,
        NativeAndroidAppImageObjectReferenceV2*);
using NativeAndroidContextClassReceiveV1 = void* (*)(void*, const uint16_t*, size_t, bool,
        const NativeAndroidAppImageObjectReferenceV2*, NativeAndroidComponentRootV1,
        const NativeAndroidAppImageObjectReferenceV2*, size_t);
struct NativeAndroidViewConstructorContextV1 {
    NativeAndroidAppImageObjectReferenceV2 projection;
    NativeAndroidAppImageObjectReferenceV2 object;
    void* (*class_metadata)(const NativeAndroidViewConstructorContextV1*, void*,
                            NativeAndroidContextClassReceiveV1);
};
struct NativeAndroidAppImageActivityLifecycleRequestV2 {
    uint32_t struct_size;
    uint32_t operation;
    const NativeAndroidAppImageObjectReferenceV2* state;
    const NativeAndroidAppImageObjectReferenceV2* persistent_state;
    bool persistent_overload;
    // Actual derived Activity/component/image, not its constructor-only base.
    const NativeAndroidAppImageObjectReferenceV2* activity;
};
struct NativeAndroidAppImageActivityThemeResultV2 {
    uint32_t struct_size;
    uint32_t present;
    NativeAndroidAppImageObjectReferenceV2 theme;
    const void* theme_handle;
};
struct NativeAndroidAppImageActivityViewResultV2 {
    uint32_t struct_size;
    uint32_t present;
    NativeAndroidAppImageObjectReferenceV2 view;
};
struct NativeAndroidAppImageActivityReferenceResultV2 {
    uint32_t struct_size;
    uint32_t present;
    // One owned object lease. Only its allocating owner may interpret data.
    NativeAndroidAppImageObjectReferenceV2 reference;
};
using NativeAndroidAppImageEmitUtf16V2 = void (*)(void*, const uint16_t*, size_t);

// All callbacks return NULL on success or one owned original CallbackFailure.
// A failed getter may have written an owned result: release it with the image still rooted.
struct NativeAndroidActivityInflationV1 {
    uint32_t struct_size;
    uint32_t version;
    NativeAndroidAppImageObjectReferenceV2 instance;
    bool inherited_resources;
    bool inherited_theme;
    bool inherited_apply_theme;
    bool inherited_legacy;
    void* (*factory)(const void*, const NativeAndroidAppImageObjectReferenceV2*, const uint16_t*, size_t,
                      const void*, const NativeAndroidAppImageXmlParserSdkViewV2*, bool*,
                      NativeAndroidAppImageObjectReferenceV2*);
    void* (*declared)(const void*, const uint16_t*, size_t, const void*,
                       const NativeAndroidAppImageXmlParserSdkViewV2*,
                       const NativeAndroidAppImageObjectReferenceV2*, bool*, bool*,
                       NativeAndroidAppImageObjectReferenceV2*);
};
struct NativeAndroidAppImageActivityOperationsV4 {
    uint32_t struct_size;
    uint32_t reserved;
    uint64_t domain;
    void* (*dispatch)(void*, const NativeAndroidAppImageActivityLifecycleRequestV2*);
    void* (*on_configuration_changed)(void*, const NativeAndroidAppImageObjectReferenceV2*);
    void* (*on_picture_in_picture_mode_changed)(void*, bool,
                                               const NativeAndroidAppImageObjectReferenceV2*);
    void* (*on_multi_window_mode_changed)(void*, bool,
                                         const NativeAndroidAppImageObjectReferenceV2*);
    void* (*on_apply_theme_resource)(void*, const NativeAndroidAppImageThemeSdkViewV2*,
                                     uint32_t, bool);
    void* (*on_window_attributes_changed)(void*, const NativeAndroidAppImageObjectReferenceV2*);
    void* (*on_create_view)(void*, const NativeAndroidAppImageObjectReferenceV2*,
                            const uint16_t*, size_t,
                            const NativeAndroidViewConstructorContextV1*,
                            const NativeAndroidAppImageXmlParserSdkViewV2*,
                            NativeAndroidAppImageActivityViewResultV2*);
    void* (*object_to_string)(void*, bool*, void*, NativeAndroidAppImageEmitUtf16V2);
    void* (*get_theme)(void*, NativeAndroidAppImageActivityThemeResultV2*);
    // Resource-only getter may run on Binder's instantaneous caller as in the
    // original Context API. The provider uses its live resource fields, not its
    // main-local component facade; caller retains component/image through return.
    void* (*get_resources)(void*, NativeAndroidAppImageResourcesResultV2*);
    void* (*on_create_view_legacy)(void*, const uint16_t*, size_t,
                                   const NativeAndroidAppImageObjectReferenceV2*,
                                   const NativeAndroidAppImageXmlParserSdkViewV2*,
                                   NativeAndroidAppImageActivityViewResultV2*);
    void* (*attach_base_context)(void*, const NativeAndroidAppImageObjectReferenceV2*);
    void* (*on_title_changed)(void*, const uint16_t*, size_t, int32_t);
    void* (*on_top_resumed_activity_changed)(void*, bool);
    void* (*is_finishing)(void*, bool*);
    void* (*is_destroyed)(void*, bool*);
    void* (*on_content_changed)(void*);
    void* (*get_window_manager)(void*, NativeAndroidAppImageActivityReferenceResultV2*);
    void* (*get_base_context)(void*, NativeAndroidAppImageActivityReferenceResultV2*);
    void* (*on_create_description)(void*, NativeAndroidAppImageActivityReferenceResultV2*);
    void* (*get_window)(void*, NativeAndroidAppImageActivityReferenceResultV2*);
    void* (*on_window_focus_changed)(void*, bool);
    // Synchronous loans of the original Menu and MenuItem SDK references.
    void* (*panel_content)(void*, bool, int32_t, const void*,
                          const NativeAndroidAppImageObjectReferenceV2*, bool*);
    void* (*options_item)(void*, const NativeAndroidAppImageObjectReferenceV2*, bool*);
    void* (*on_navigate_up)(void*, bool*);
    // Optional finite declaring-image constructor metadata at createView AFTER
    // Factory2 null. It is not the Activity.onCreateView virtual callback above.
    void* (*create_declared_view)(void*, const uint16_t*, size_t,
                                  const NativeAndroidViewConstructorContextV1*,
                                  const NativeAndroidAppImageXmlParserSdkViewV2*,
                                  NativeAndroidAppImageActivityViewResultV2*);
    void* (*create_declared_fragment)(void*, const uint16_t*, size_t,
                                      const NativeAndroidViewConstructorContextV1*,
                                      NativeAndroidAppImageActivityViewResultV2*);
    void* (*inflation)(void*, NativeAndroidActivityInflationV1*);
    // Same synchronous borrowed Frame MotionEvent; never a libinput or APP-owned copy.
    void* (*dispatch_touch_event)(void*, const void*, bool*);
    void* (*on_touch_event)(void*, const void*, bool*);
    void* (*on_user_interaction)(void*);
    void* (*finish)(void*);
    // Original Activity ComponentCallbacks2 virtual, with the signed trim level.
    void* (*on_trim_memory)(void*, int32_t);
    // Optional Activity overrides. Null selects the inherited Framework implementation.
    // Key callbacks synchronously borrow the same Framework KeyEvent used by the Window.
    void* (*dispatch_key_event)(void*, const void*, bool*);
    void* (*dispatch_key_shortcut_event)(void*, const void*, bool*);
    void* (*on_key_shortcut)(void*, int32_t, const void*, bool*);
    void* (*on_key_down)(void*, const void*, bool*);
    void* (*on_key_up)(void*, const void*, bool*);
    void* (*on_back_pressed)(void*);
    // Instrumentation's Intent copy stays live through this callback and failure readout.
    void* (*on_new_intent)(void*, const NativeAndroidAppImageObjectReferenceV2*);
    // Original Activity retention runs on MAIN and transfers its nullable owned object.
    void* (*retain_non_configuration_instance)(void*, NativeAndroidAppImageActivityReferenceResultV2*);
    // Synchronous loan of the same ActionMode and its inward Activity link.
    void* (*action_mode_started)(void*, const NativeAndroidAppImageObjectReferenceV2*,
                                 const NativeAndroidAppImageObjectReferenceV2*);
    void* (*action_mode_finished)(void*, const NativeAndroidAppImageObjectReferenceV2*);
    // ContextMenu, opaque View transport and optional ContextMenuInfo, on the Activity Looper.
    void* (*create_context_menu)(void*, const NativeAndroidAppImageObjectReferenceV2*, const void*,
                                 const NativeAndroidAppImageObjectReferenceV2*);
    void* (*context_item)(void*, const NativeAndroidAppImageObjectReferenceV2*, bool*);
    // Original options/context close. An options panel with a custom view may have no Menu.
    void* (*menu_closed)(void*, bool, const NativeAndroidAppImageObjectReferenceV2*);
    void* (*panel_menu)(void*, bool, int32_t, const NativeAndroidAppImageObjectReferenceV2*, bool*);
    void* (*create_panel_view)(void*, int32_t, NativeAndroidAppImageActivityViewResultV2*);
    void* (*options_menu)(void*, bool, const NativeAndroidAppImageObjectReferenceV2*, bool*);
    struct ResolvedMenuClick {
        size_t index;
        bool needs_activity;
    };
    // Optional class metadata. Only invocation of an Activity method takes its instance.
    struct MenuOperations {
        void* (*lookup_click)(const uint16_t*, size_t, bool*, ResolvedMenuClick*);
        void* (*invoke_click)(const void*, size_t, const NativeAndroidAppImageObjectReferenceV2*, bool*);
        using Constructor = void* (*)(const uint16_t*, size_t, const void*, bool*,
                                       NativeAndroidAppImageObjectReferenceV2*);
        Constructor construct_view;
        Constructor construct_provider;
    } menu;
    void* (*action_mode_starting)(void*, const void*, bool*,
                                 NativeAndroidAppImageObjectReferenceV2*);
};
// Keep the exact callback table length paired with activity/src/image_abi.rs.
static_assert(sizeof(NativeAndroidAppImageActivityOperationsV4) == 16 + 54 * sizeof(void*));

enum NativeAndroidAppImageActivityOperationV2 : uint32_t {
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_CREATE_V2 = 1,
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_START_V2 = 2,
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_RESUME_V2 = 3,
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_PAUSE_V2 = 4,
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_STOP_V2 = 5,
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_DESTROY_V2 = 6,
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_POST_CREATE_V2 = 7,
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_POST_RESUME_V2 = 8,
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_STATE_NOT_SAVED_V2 = 9,
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_ENTER_ANIMATION_COMPLETE_V2 = 10,
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_ATTACHED_TO_WINDOW_V2 = 11,
    NATIVE_ANDROID_APP_IMAGE_ACTIVITY_ON_DETACHED_FROM_WINDOW_V2 = 12,
};

// D03 V2 ordered payload schema uses the fixed-width grammar described below.
// Factory Application payload: u32 schema(5), process/package strings,
// u32 uid/user, i32 targetSdk, system/debuggable/persistent/isolated/sdkSandbox/restricted bools,
// i64[] disabled changes, then Storage (package,u32 uid/user,u64 package/storage generations,
// data/CE/DE path bytes, storage bools and current data-path facts), then selected Application
// class/nullable factory (ActivityThread encode_application/encode_data_paths are authoritative).
// Construction returns the Application V5 operations table and its retained shared base;
// Framework calls the shared owner's final attach before provider startup/onCreate.
// TRIM is i32; other Application payloads are empty and every successful response is empty.
//
// Service factory payload: u32 schema(2), component package/class, package,u32 definingUid,
// process,i32 targetSdk,u32 flags/type,optional permission, exported/instant/persistent bools.
// The factory may retain its Service host capability until destroy. START/TASK payload is schema,
// taskRemoved,startId,flags,optional structural Intent,owner bytes. START returns i32. BIND,
// REBIND and UNBIND carry schema plus structural Intent; BIND returns only the optional transferred
// Binder and UNBIND returns bool. TIMEOUT/TRIM carry i32. Host foreground operations carry
// (i32 id,bytes notification[,u32 type]) or u32 stop flags and return empty.
// ABI4 CONSTRUCTOR_FIELDS borrows the existing repr(C) ServiceConstructorRequest from the
// Service Context SDK, not wire bytes. Its receive/output and class-name views must not
// escape the synchronous call; Frame retains the returned original superclass reference.
//
// Receiver factory payload is schema, component/package/uid/process/targetSdk/permission and the
// exported/visible/instant/priority/persistent facts. ON_RECEIVE carries schema, structural Intent,
// owner bytes, result(code,optional data,bytes,abort), delivery bools, sending user, optional uid
// and optional package. GET/SET_RESULT use the result tuple. GO_ASYNC transfers the supplied
// host_context beyond callback return; FINISH performs Binder completion and RELEASE relinquishes
// the capability. RELEASE is valid only after ON_RECEIVE returns and must be called exactly once.

// Provider/Backup V1 and lifecycle V2 payloads use this wire grammar: unsigned/signed fixed-width
// integers are
// little-endian; bool is one byte and only 0/1 are valid; bytes/string is uint32 length followed
// by bytes (strings are UTF-8 without NUL); optional values start with bool; collections start
// with uint32 count. No pointer, size_t, C++ object, Rust object, enum layout, or unwind crosses
// this ABI. One request/response payload is bounded to 1 MiB; Provider/Backup additionally allow
// at most four descriptors.
#define NATIVE_ANDROID_APP_IMAGE_DOMAIN_MAX_PAYLOAD_SIZE_V1 (1024u * 1024u)
#define NATIVE_ANDROID_APP_IMAGE_DOMAIN_MAX_HANDLES_V1 4u

enum NativeAndroidAppImageProviderStatusV1 : int32_t {
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_OK_V1 = 0,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_ERROR_V1 = 1,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_CONTENT_ERROR_V1 = 2,
    // Only ATTACH/ON_CREATE/ON_LOW_MEMORY/ON_TRIM_MEMORY may return this. payload is the exact
    // NativeAndroidAppImageParcelableCrashInfoV1 grammar above, error/handles are empty, and the
    // ATTACH/ON_CREATE is the exact contextual candidate for the process Instrumentation decision;
    // LOW_MEMORY/TRIM_MEMORY is the direct uncaught projection because those ActivityThread paths
    // have no Instrumentation catch. Endpoint Binder operations must use CONTENT_ERROR/ERROR and
    // never this status.
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_UNCAUGHT_CRASH_V1 = 3,
};

enum NativeAndroidAppImageProviderOperationV1 : uint32_t {
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_ATTACH_V1 = 1,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_ON_LOW_MEMORY_V1 = 3,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_ON_TRIM_MEMORY_V1 = 4,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_ENDPOINT_ID_V1 = 5,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_IS_ALIVE_V1 = 6,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_QUERY_V1 = 7,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_CALL_V1 = 8,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_MUTATE_V1 = 9,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_OPEN_FILE_V1 = 10,
};

enum NativeAndroidAppImageProviderHostOperationV1 : uint32_t {
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_HOST_GET_FILES_DIR_V1 = 1,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_HOST_GET_CACHE_DIR_V1 = 2,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_HOST_RESOLVE_XML_METADATA_V1 = 3,
    NATIVE_ANDROID_APP_IMAGE_PROVIDER_HOST_ACTIVITY_LOW_RAM_V1 = 4,
};

// Synchronous, borrowed sink for GET_CACHE_DIR and RESOLVE_XML_METADATA. state: 0 missing ProviderInfo,
// 1 null XML, 2 owned original Resources parser. Adopt/release parser exactly once through the
// shared Resources C client, even if a later transport response fails. No callback may unwind.
struct NativeAndroidAppImageProviderXmlReceiverV1 {
    uint32_t struct_size;
    uint32_t reserved;
    void* context;
    void (*receive)(void* context, uint32_t state, void* owned_parser);
    // Transfer one shared Handler CallbackFailure lease, released by that owner's C client.
    // Stage: 1 getCacheDir, 2 first PM getter, 3 resolveContentProvider, 4 second PM getter,
    // 5 loadXmlMetaData/getXml. Stage describes position, not an exception type.
    // Required for both operations; receive may be null only for GET_CACHE_DIR.
    void (*receive_failure)(void* context, uint32_t stage, void* owned_failure);
};

#define NATIVE_ANDROID_APP_IMAGE_PROVIDER_INTERFACE_ABI_V1 1u
#define NATIVE_ANDROID_APP_IMAGE_PROVIDER_DOMAIN_V1 UINT64_C(0x50524f5649444552)
struct NativeAndroidAppImageProviderOperationsV1 {
    uint32_t struct_size;
    uint32_t reserved;
    uint64_t domain;
    // Null is success; otherwise transfer one owned shared Handler CallbackFailure lease.
    void* (*dispatch)(void* instance, const NativeAndroidAppImageDomainRequestV1* request,
                      NativeAndroidAppImageDomainResponseV1* response, int32_t* status);
};

// Provider V1 ordered payload schema (names describe the corresponding Native Rust carrier):
//
// ATTACH request:
//   Context { string package_name, string process_name, u32 uid, u32 user_id,
//     u64 package_generation, u64 resources_package_generation, optional<string> split_name,
//     optional<string> attribution_tag, bool direct_boot_aware,
//     Storage { string package_name, u32 uid, u32 user_id, u64 package_generation,
//       u64 storage_generation, bytes data_dir, bytes credential_data_dir, bytes device_data_dir,
//       bool default_to_device, bool app_data_allowed, bool paths_verified, bool ce_unlocked,
//       bool ce_prepared, bool de_prepared } },
//   ProviderInfo in declaration order: u64 package_generation; package/class/process strings;
//     optional split; string[] attribution_tags; declared authority string + string[] segments;
//     optional registered authority + string[] segments; i32 user_id; u32 uid; the 13 bools from
//     installed through visible_to_instant_apps; optional read/write permission; grant/force bool;
//     permission-pattern[] {string pattern,i32 kind}; path-permission[]
//     {string pattern,i32 kind,optional read,optional write}; multiprocess bool; i32 init_order;
//     u32 provider_flags; single_user/syncable/system/updated_system/safe_mode bools;
//     i32 target_sdk; u32 application_flags/private_flags; provider/application metadata maps;
//     optional LoadedPackage {u64 storage_generation,string base_code_path,map<string,string>
//       split_code_paths,bool shared_uid,string data_dir,string credential_data_dir,
//       string device_data_dir,bool default_to_device,bool app_data_allowed,bool paths_verified,
//       bool ce_unlocked,bool ce_prepared,bool de_prepared};
//     ProcessSeed {string package,string process,u32 uid,u32 user,string runtime_path,
//       i32 target_sdk,bool persistent,bool debuggable,bool profileable,bool system_app,
//       i32 gwp_asan,i32 memtag,i32 native_heap_zero_initialized,string[] denied_permissions,
//       string se_info}.
//   Metadata value = u32 tag then string/bool/i32/u32 (tags 0..4: string, bool, integer,
//     float-bits, resource). Response is empty. ATTACH includes the original virtual onCreate
//     call inside base attachInfo; its boolean result is ignored, not a readiness check.
//     Overrides preserve their work before/after super. No separate ON_CREATE operation exists.
// LOW_MEMORY response: empty. TRIM request: i32 level, response empty.
// ENDPOINT_ID response: u64 nonzero identity. IS_ALIVE response: bool.
// Attribution = i32 pid,u32 uid,string package,optional<string> tag.
// ContentValue tag 0 null, 1 string, 2 i64, 3 IEEE754 u64 bits, 4 bool, 5 bytes.
// Arguments/Values = map<string,ContentValue>.
// QUERY request: Attribution,string URI,optional<string[]> projection,optional<Arguments> args.
// QUERY response: optional {string[] columns, row[] where row=ContentValue[],u64 generation}.
// CALL request: Attribution,string authority,string method,optional string argument,
//   optional Arguments extras. Response: optional {optional Arguments values,u64 generation}.
// MUTATE request: Attribution,u32 kind(0 insert/1 update/2 delete),string URI,Values,
//   optional Arguments. Response: i32 affected_rows,optional string inserted_uri,u64 generation.
// OPEN_FILE request: Attribution,string URI,string mode. Success is empty payload plus exactly one
// transferred descriptor. Other successful operations return no descriptors.
// CONTENT_ERROR response payload begins with u32 tag: 0 invalid-uri(string), 1 attribution,
// 2 invalid-user(i32), 3 not-found(string,i32), 4 not-ready(string,i32), 5 dead,
// 6 permission(string), 7 operation(string). ERROR uses only UTF-8 error_buffer.
// ATTACH grants host_context/host_dispatch until component destroy. Reverse requests:
// GET_FILES_DIR with u32 storage kind (0 default/1 credential/2 device); response is string
// package,u32 uid,u32 user,u64 package generation,u32 resolved kind,bool receipt-present,
// optional receipt {u64 storage generation,bool CE-unlocked,bool prepared},bytes path.
// A path-only LoadedApk has no receipt; absence is never encoded as a zero generation or fake flags.
// GET_CACHE_DIR (operation 2): same u32 storage kind; response is bytes path only, after the
// original ContextImpl cache-directory creation, permissions and inode-xattr effects.
// host_context points to the same borrowed ProviderXmlReceiverV1 described below.
// RESOLVE_XML_METADATA (operation 3): payload string authority,string metadata key; no handles;
// host_context points to a borrowed ProviderXmlReceiverV1, host_dispatch is null. Executes
// GET_META_DATA then the second cached PM getter and loadXmlMetaData, with resourceId fallback0.
// Success invokes receive once and returns empty payload. A producer failure transfers its
// retained lease through receive_failure before ERROR; the APP must release it even if response
// writing fails. Unknown String-only Host errors use ERROR without inventing a Throwable.
// ACTIVITY_LOW_RAM (operation 4): empty request/no capabilities. Response bool manager-present,
// then (if present) bool isLowRamDevice. Uses the same Provider Context CachedServiceFetcher and
// original Framework instance query, without acquiring AMS Binder or opening any database.

enum NativeAndroidAppImageBackupAgentOperationV1 : uint32_t {
    NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_ON_CREATE_V1 = 1,
    NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_ON_BACKUP_V1 = 2,
    NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_ON_FULL_BACKUP_V1 = 3,
    NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_ON_QUOTA_EXCEEDED_V1 = 4,
    NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_ON_RESTORE_V1 = 5,
    NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_ON_RESTORE_FILE_V1 = 6,
    NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_ON_RESTORE_FINISHED_V1 = 7,
    NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_ON_DESTROY_V1 = 8,
};

enum NativeAndroidAppImageBackupAgentStatusV1 : int32_t {
    NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_OK_V1 = 0,
    NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_ERROR_V1 = 1,
};

#define NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_INTERFACE_ABI_V1 1u
#define NATIVE_ANDROID_APP_IMAGE_BACKUP_AGENT_DOMAIN_V1 UINT64_C(0x4241434b55504147)
struct NativeAndroidAppImageBackupAgentOperationsV1 {
    uint32_t struct_size;
    uint32_t reserved;
    uint64_t domain;
    NativeAndroidAppImageDomainDispatchV1 dispatch;
};

// BackupAgent V1 ordered payload/descriptor schema. Every descriptor is borrowed synchronously;
// every response has no descriptors. ON_CREATE: string package,string process,u32 uid,i32 target
// user,i32 instantiated user,i32 mode(0..3),u32 destination(0 cloud/1 transfer),bool restricted.
// ON_BACKUP: i64 quota,i32 flags; handles old-state,data,new-state. ON_FULL_BACKUP: u32 output
// mode(0 stream/1 measure),i64 quota,i32 flags; stream has one data handle and empty response;
// measure has no handle and returns i64 measured bytes. QUOTA: i64 used,i64 quota. RESTORE: u64
// source version,string[] excluded keys; handles data,new-state. RESTORE_FILE: u64 size,i32 type,
// string domain,string path,u64 mode,u64 modified seconds; one data handle. RESTORE_FINISHED and
// DESTROY have empty request/response. Nonzero status uses only UTF-8 error_buffer.

enum NativeAndroidAppImageStatusV2 : int32_t {
    NATIVE_ANDROID_APP_IMAGE_OK_V2 = 0,
    NATIVE_ANDROID_APP_IMAGE_INVALID_ARGUMENT_V2 = 1,
    NATIVE_ANDROID_APP_IMAGE_COMPONENT_NOT_FOUND_V2 = 2,
    NATIVE_ANDROID_APP_IMAGE_CONSTRUCTION_FAILED_V2 = 3,
    NATIVE_ANDROID_APP_IMAGE_INTERFACE_ABI_MISMATCH_V2 = 4,
};

// The returned component is opaque to the image ABI.  Provider and Backup adapters validate the
// domain-owned operations ABI before wrapping it in their Rust owner type. Only a verified
// stateless BroadcastReceiver may have both instance and destructor null. An Application
// transfers its separate original Framework base lease in application_base; Framework takes it
// exactly once. Every owned instance/base is released once, including rejection paths.
struct NativeAndroidAppImageComponentV2 {
    uint32_t struct_size;
    uint32_t interface_abi_version;
    uint32_t interface_struct_size;
    uint32_t reserved;
    void* instance;
    const void* operations;
    void (*destroy_instance)(void* instance);
    NativeAndroidAppImageObjectReferenceV2 application_base;
};

struct NativeAndroidAppImageFactoryRequestV2 {
    uint32_t struct_size;
    uint32_t reserved;
    // Empty only for Application. Service/Receiver use the fully expanded manifest class name.
    NativeAndroidAppImageUtf8ViewV1 class_name;
    // Fixed-width V2 payload described below; borrowed for the synchronous constructor call.
    const uint8_t* payload;
    uint64_t payload_size;
    // Service construction grants this pair until component destroy. PermissionController's
    // Application construction receives a separate exact-once Binder capability only for the
    // synchronous constructor call. Other constructors receive null and must not retain a reverse
    // capability.
    const void* host_context;
    NativeAndroidAppImageLifecycleHostDispatchV2 host_dispatch;
    // Same-cohort null-initialized owned CallbackFailure output. An original
    // constructor Throwable is transferred once with CONSTRUCTION_FAILED; it
    // is not a diagnostic string or a retained reverse host capability.
    void** original_failure;
};

struct NativeAndroidAppImageProviderRequestV1 {
    uint32_t struct_size;
    uint32_t reserved;
    NativeAndroidAppImageUtf8ViewV1 class_name;
    // Empty is the base package. The callee must not retain either request view.
    NativeAndroidAppImageUtf8ViewV1 split_name;
    // Same-cohort borrowed, null-initialized constructor failure output. The APP
    // transfers its original owned CF here, not a diagnostic or deferred attach failure.
    void** original_failure;
};

struct NativeAndroidAppImageBackupAgentRequestV1 {
    uint32_t struct_size;
    uint32_t reserved;
    // Empty means the framework-selected package agent for the request; it is not permission to
    // substitute a default factory or an object from another package image.
    NativeAndroidAppImageUtf8ViewV1 declared_agent_name;
};

using NativeAndroidInstantiateApplicationV2 = NativeAndroidAppImageStatusV2 (*)(
        const NativeAndroidAppImageFactoryRequestV2* request,
        NativeAndroidAppImageComponentV2* out_component);

using NativeAndroidInstantiateServiceV2 = NativeAndroidAppImageStatusV2 (*)(
        const NativeAndroidAppImageFactoryRequestV2* request,
        NativeAndroidAppImageComponentV2* out_component);

using NativeAndroidInstantiateReceiverV2 = NativeAndroidAppImageStatusV2 (*)(
        const NativeAndroidAppImageFactoryRequestV2* request,
        NativeAndroidAppImageComponentV2* out_component);

struct NativeAndroidAppImageActivityFactoryRequestV2 {
    uint32_t struct_size;
    uint32_t interface_abi_version;
    NativeAndroidAppImageUtf8ViewV1 class_name;
    const uint8_t* payload;
    uint64_t payload_size;
};
struct NativeAndroidAppImageActivityFactoryResultV2 {
    uint32_t struct_size;
    uint32_t base_present;
    NativeAndroidAppImageComponentV2 component;
    // One separately owned lease from this derived constructor's actual Activity() call.
    // Rejected partial outputs are released before the image-host lease is retired.
    NativeAndroidAppImageObjectReferenceV2 base;
    // Synchronously borrowed immutable image metadata for the concrete returned component.
    // The host validates a nonempty aligned readable UTF16 range; Frame copies it before either
    // owned output or its external image root is released. No requested-name fallback.
    const uint16_t* actual_class_name;
    size_t actual_class_name_length;
};
using NativeAndroidInstantiateActivityV2 = void* (*)(
        const NativeAndroidAppImageActivityFactoryRequestV2* request,
        NativeAndroidAppImageActivityFactoryResultV2* out_result);

using NativeAndroidInstantiateProviderV2 = NativeAndroidAppImageStatusV2 (*)(
        const NativeAndroidAppImageProviderRequestV1* request,
        NativeAndroidAppImageComponentV2* out_component);

using NativeAndroidInstantiateBackupAgentV2 = NativeAndroidAppImageStatusV2 (*)(
        const NativeAndroidAppImageBackupAgentRequestV1* request,
        NativeAndroidAppImageComponentV2* out_component);
