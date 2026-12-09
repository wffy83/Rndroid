// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NativeFrameworkResources NativeFrameworkResources;
typedef struct NativePackageResources NativePackageResources;
typedef struct NativeSystemTheme NativeSystemTheme;
typedef struct NativeCompiledXml NativeCompiledXml;
typedef struct NativeXmlBlock NativeXmlBlock;
// ABI-INTEROP: android_content_XmlBlock_nativeGetStringBlock
__attribute__((visibility("default")))
const void* native_compiled_xml_string_block(const NativeCompiledXml* parser);
typedef struct NativeSystemAssetManager NativeSystemAssetManager;

// Original SystemAssets array peers, borrowed only while the original native
// graph remains retained. No pool cache or Rust object layout crosses here.
__attribute__((visibility("default")))
size_t native_framework_assets_apk_count(const NativeFrameworkResources* assets);
__attribute__((visibility("default")))
const void* native_framework_assets_apk_at(const NativeFrameworkResources* assets, size_t index);

typedef bool (*NativeFrameworkResourcesCallback)(
        void* context, const char* module_metadata_package, bool force_system_packages_queryable,
        bool allow_3rd_party_app_on_internal, bool voice_capable, bool sms_capable,
        bool mobile_data_capable, bool use_round_icon, int32_t app_exit_info_history_list_size,
        const char* const* force_queryable_packages, size_t force_queryable_package_count,
        const char* const* cross_profile_apps, size_t cross_profile_app_count,
        const char* const* vendor_cross_profile_apps, size_t vendor_cross_profile_app_count,
        const char* const* sku_disabled_apks, size_t sku_disabled_apk_count,
        const char* const* matching_skus, size_t matching_sku_count,
        const char* const* integrity_rule_provider_packages,
        size_t integrity_rule_provider_package_count, const char* services_extension_package,
        const char* default_text_classifier_package, const char* device_configurator_package,
        const char* device_provisioning_package, const char* default_app_prediction_service,
        const char* incident_report_approver_package, const char* override_component_ui_package,
        const char* retail_demo_package,
        const char* retail_demo_package_signature, const char* recents_component_name,
        const char* system_ui_service_component, const char* system_ambient_audio_intelligence,
        const char* system_ui_intelligence, const char* system_audio_intelligence,
        const char* system_notification_intelligence, const char* system_text_intelligence,
        const char* system_visual_intelligence, const char* default_assistant,
        const char* default_dialer, const char* default_sms, const char* custom_resolver_activity);

typedef bool (*NativeResourceValueCallback)(void* context, int32_t cookie, uint8_t data_type,
                                            uint32_t data, uint32_t resource_id,
                                            uint32_t changing_configurations, uint16_t density,
                                            const char* string_value);
// ABI-INTEROP: NativeGetResourceValue
__attribute__((visibility("default")))
bool native_resource_manager_get_resource_fields(const void* manager, uint32_t id,
        uint16_t density, bool resolve, NativeResourceValueCallback receive, void* output);

typedef bool (*NativeAssetBytesCallback)(void* context, const uint8_t* data, size_t size);

typedef bool (*NativeStringCallback)(void* context, const char* value);

typedef bool (*NativeXmlEventCallback)(void* context, int32_t event, uint32_t line_number,
                                       const char* namespace_uri, const char* name,
                                       const char* text);

typedef bool (*NativeXmlAttributeCallback)(void* context, uint32_t name_resource_id,
                                           const char* namespace_uri, const char* name,
                                           uint8_t data_type, uint32_t data,
                                           const char* string_value, const char* raw_value);

typedef struct NativeStyledResourceValue {
    uint32_t data_type;
    uint32_t data;
    uint32_t cookie;
    uint32_t resource_id;
    uint32_t changing_configurations;
    uint32_t density;
    uint32_t source_resource_id;
} NativeStyledResourceValue;

// Mirrors the fields passed by API-34 ResourcesImpl to AssetManager.setConfiguration. The
// explicit layout_direction replaces only Configuration.SCREENLAYOUT_LAYOUTDIR_MASK in
// screen_layout; round/not-round remains in screen_layout bits 8..9.
typedef struct NativeResourcesConfiguration {
    int32_t mcc;
    int32_t mnc;
    const char* bcp47_locale;
    int32_t orientation;
    int32_t touchscreen;
    int32_t density_dpi;
    int32_t keyboard;
    int32_t keyboard_hidden;
    int32_t navigation;
    int32_t screen_width_px;
    int32_t screen_height_px;
    int32_t smallest_screen_width_dp;
    int32_t screen_width_dp;
    int32_t screen_height_dp;
    int32_t screen_layout;
    int32_t layout_direction;
    int32_t ui_mode;
    int32_t color_mode;
    int32_t grammatical_gender;
    int32_t sdk_version;
} NativeResourcesConfiguration;

// Internal borrowed AssetManager2 reads. The original Rust owner must hold its manager lock
// for the whole synchronous call. No function retains the borrowed manager or callback pointers.
// 0 success, 1 Resources.NotFound, 2 invalid bridge/callback input.
int32_t native_resource_manager_get_resource(const void* manager, uint32_t resource_id,
        uint16_t density_override, bool resolve_references, NativeResourceValueCallback callback,
        void* context, char* error_buffer, size_t error_buffer_size);
uint32_t native_resource_manager_named_identifier(const void* manager, const char* name,
        const char* type, const char* package);
int32_t native_resource_manager_open_non_asset_fd(const void* manager, int32_t cookie,
        const char* path, int32_t* descriptor, int64_t* offset, int64_t* length);
bool native_resource_manager_read_asset(const void* manager, int32_t cookie, const char* path,
        NativeAssetBytesCallback callback, void* context, char* error_buffer, size_t error_buffer_size);
bool native_resource_manager_get_string(const void* manager, int32_t cookie, uint32_t string_index,
        NativeStringCallback callback, void* context, char* error_buffer, size_t error_buffer_size);
bool native_resource_manager_resource_name(const void* manager, uint32_t id,
        NativeStringCallback callback, void* context, char* error_buffer, size_t error_buffer_size);
NativeXmlBlock* native_resource_manager_open_system_xml_block(const void* manager,
        const NativeFrameworkResources* framework, int32_t cookie, const char* path,
        char* error_buffer, size_t error_buffer_size, int32_t* failure_kind);
NativeXmlBlock* native_package_resources_open_xml_block(const NativePackageResources* resources,
        int32_t cookie, const char* path, char* error_buffer, size_t error_buffer_size,
        int32_t* failure_kind);
NativeCompiledXml* native_xml_block_new_parser(const NativeXmlBlock* block,
        uint32_t source_resource_id, char* error_buffer, size_t error_buffer_size);
void native_xml_block_destroy(NativeXmlBlock* block);
bool native_resource_manager_retrieve_attributes(void* manager, NativeCompiledXml* xml,
        const uint32_t* requested_attributes, size_t requested_attribute_count,
        NativeStyledResourceValue* output_values, char* error_buffer, size_t error_buffer_size);
// Existing Theme attribute resolver: null base values preserve obtainStyledAttributes(null),
// nonnull same-length values select original ResolveAttrs. All input storage is borrowed.
bool native_resource_theme_apply_style_null(void* theme, uint32_t def_style_attribute,
        uint32_t def_style_resource, const uint32_t* base_values, size_t base_value_count,
        const uint32_t* requested_attributes, size_t requested_attribute_count,
        NativeStyledResourceValue* output_values, char* error_buffer, size_t error_buffer_size);
bool native_resource_manager_get_array(const void* manager, uint32_t resource_id,
        NativeResourceValueCallback callback, void* context, char* error_buffer, size_t error_buffer_size);
bool native_package_resources_retrieve_attributes(NativePackageResources* resources, NativeCompiledXml* xml,
        const uint32_t* requested_attributes, size_t requested_attribute_count,
        NativeStyledResourceValue* output_values, char* error_buffer, size_t error_buffer_size);

// Creates the one framework resource graph and reads its boot configuration from the exact same
// AssetManager2 generation. `idmap_paths` are ordered immutable framework overlays. The returned
// owner must be destroyed with native_framework_resources_destroy.
NativeFrameworkResources* native_framework_assets_open(
        const char* framework_res_apk, char* error_buffer, size_t error_buffer_size);
// Retains the same immutable graph; the returned handle uses native_framework_resources_destroy.
NativeFrameworkResources* native_framework_assets_retain(const NativeFrameworkResources* assets);
// AssetManager's sentinel constructor and setApkAssets(..., false), without Resources config.
NativeSystemAssetManager* native_framework_assets_create_system_manager(
        const NativeFrameworkResources* assets, char* error_buffer, size_t error_buffer_size);
void native_framework_assets_destroy_system_manager(NativeSystemAssetManager* manager);
// The Rust AssetManager owner holds its lock during configuration and each borrowed read.
bool native_framework_assets_configure_system_manager(
        NativeSystemAssetManager* manager, const NativeResourcesConfiguration* configuration,
        char* error_buffer, size_t error_buffer_size);
bool native_framework_assets_with_system_manager(
        NativeSystemAssetManager* manager, bool (*callback)(void*, void*), void* context);
NativeFrameworkResources* native_framework_assets_read_system_config(
        NativeSystemAssetManager* manager, NativeFrameworkResourcesCallback callback,
        void* context, char* error_buffer, size_t error_buffer_size);
NativeFrameworkResources* native_framework_assets_with_overlays(
        const NativeFrameworkResources* base, const char* const* idmap_paths, size_t idmap_path_count,
        char* error_buffer, size_t error_buffer_size);
bool native_framework_assets_apply_to_manager(
        const NativeFrameworkResources* resources, void* asset_manager,
        char* error_buffer, size_t error_buffer_size);
NativeFrameworkResources* native_framework_resources_read_config(
        const NativeFrameworkResources* resources,
        NativeFrameworkResourcesCallback callback, void* context, char* error_buffer,
        size_t error_buffer_size);

void native_framework_resources_destroy(NativeFrameworkResources* resources);

// True only while every framework APK/idmap retained by this exact generation is current.
bool native_framework_resources_is_up_to_date(const NativeFrameworkResources* resources);

// AssetManager.Builder's no-loader build: system assets followed by already accepted user
// ApkAssets in order. Handles are borrowed synchronously and retained, not reopened.
NativePackageResources* native_package_resources_from_assets(
        const NativeFrameworkResources* framework, const void* const* assets, size_t count,
        char* error_buffer, size_t error_buffer_size);

// Configures that same AssetManager after ResourcesManager has obtained config/display inputs.
bool native_package_resources_configure(NativePackageResources* resources,
        const NativeResourcesConfiguration* configuration, char* error_buffer, size_t capacity);

// Creates a new immutable configuration generation while sharing the exact loaded asset graph.
NativePackageResources* native_package_resources_reconfigure(
        const NativePackageResources* resources, const NativeResourcesConfiguration* configuration,
        char* error_buffer, size_t error_buffer_size);

// Mirrors ApkAssets.isUpToDate across every loaded framework/package/idmap asset.
bool native_package_resources_is_up_to_date(const NativePackageResources* resources);

void native_package_resources_destroy(NativePackageResources* resources);

// Borrow only while holding this ResourcesImpl's AssetManager lock. Never retain the pointer.
void* native_package_resources_borrow_manager(NativePackageResources* resources);

// Original NativeGetLocales language boundary, called under the original
// AssetManager Java/native monitors. The receiver copies each borrowed String.
void native_resource_manager_locales(const void* manager,
        void (*receive)(void*, const uint16_t*, size_t), void* output);

// Live Resources.Theme primitives. The caller holds the exact AssetManager lock and retains
// its owner for the native Theme lifetime. ApplyStyle ignores failure as in the original JNI.
// Public Resources.Theme#setTo implementation slot, returned only with this same Theme.
// Both manager/theme pairs are synchronous borrows; the slot never retains or releases them.
// Hold source AssetManager first, then destination only if distinct (same manager locked once).
typedef void (*NativeResourceThemeSetTo)(void* destination_manager, void* destination_theme,
                                        void* source_manager, const void* source_theme);
// Native CopyValue scalar fields. The Rust owner clears mString between data
// and resource_id; the native read neither fetches nor flattens the string pool.
typedef struct NativeThemeAttributeFields {
    uint32_t data_type;
    int32_t asset_cookie;
    uint32_t data;
    uint32_t resource_id;
    uint32_t changing_configurations;
    uint16_t density;
} NativeThemeAttributeFields;
// Original NativeThemeGetAttributeValue on this same Theme and AssetManager.
// Success alone initializes output; StringBlock runs after this native borrow returns.
typedef bool (*NativeThemeAttributeValue)(void* manager, void* theme, uint32_t attribute,
                                         bool resolve_references,
                                         NativeThemeAttributeFields* output);
// The name API emits exactly once under its original manager locks. present=false is the
// real Resources name lookup null; the original Rust Resources owner constructs NotFound.
typedef void (*NativeThemeNameReceiver)(void* context, const uint16_t* text, size_t length,
                                       bool present);
typedef void (*NativeThemeName)(void* manager, uint32_t resource_id,
                               NativeThemeNameReceiver emit, void* context);
// Complete Theme.toString API. Callbacks borrow its original Theme/Assets synchronously;
// they never retain manager or query_context. with_manager encloses one query in the original
// Java/native AssetManager locks, not an entire toString or a transferred lock guard.
typedef uint32_t (*NativeThemeAppliedStyle)(void* theme_context);
typedef bool (*NativeThemeStringQuery)(void* query_context, void* manager);
typedef void* (*NativeThemeWithManager)(void* theme_context, void* query_context,
                                      NativeThemeStringQuery query);
typedef void* (*NativeThemeAppendThemes)(void* theme_context, NativeThemeNameReceiver emit,
                                       void* output_context);
typedef bool (*NativeThemeToString)(void* theme_context, NativeThemeAppliedStyle applied_style,
                                   NativeThemeWithManager with_manager,
                                   NativeThemeAppendThemes append_themes,
                                   NativeThemeNameReceiver emit, void* output_context,
                                   uint32_t* missing_id, void** callback_failure);
typedef struct NativeThemeDiagnosticFacts {
    NativeThemeToString to_string;
    NativeThemeName name;
} NativeThemeDiagnosticFacts;
// out_set_to is required writable storage. Success writes the resident slot; failure writes null.
// out_diagnostic is likewise required and receives null fields on constructor failure.
void* native_resource_theme_create(void* manager, NativeResourceThemeSetTo* out_set_to,
                                  NativeThemeDiagnosticFacts* out_diagnostic,
                                  NativeThemeAttributeValue* out_attribute_value);
void native_resource_theme_destroy(void* theme);
void native_resource_theme_apply(void* manager, void* theme, uint32_t style, bool force);
void native_resource_theme_rebase(void* manager, void* theme, const uint32_t* styles,
                                 const uint8_t* force, size_t count);

// Creates an API-34 Theme on a configuration-bound package AssetManager2 and applies styles in
// order. The returned theme owns a distinct AssetManager2 view but shares the immutable asset
// graph.
NativeSystemTheme* native_system_theme_create(const NativePackageResources* resources,
                                              const uint32_t* style_resource_ids,
                                              const uint8_t* force, size_t style_count,
                                              char* error_buffer, size_t error_buffer_size);

void native_system_theme_destroy(NativeSystemTheme* theme);

int32_t native_package_resources_get_resource(const NativePackageResources* resources,
                                           uint32_t resource_id, uint16_t density_override,
                                           bool resolve_references,
                                           NativeResourceValueCallback callback, void* context,
                                           char* error_buffer, size_t error_buffer_size);

bool native_system_theme_resolve_attribute(const NativeSystemTheme* theme, uint32_t attribute_id,
                                           NativeResourceValueCallback callback, void* context,
                                           char* error_buffer, size_t error_buffer_size);

bool native_package_resources_read_asset(const NativePackageResources* resources, int32_t cookie,
                                         const char* path, NativeAssetBytesCallback callback,
                                         void* context, char* error_buffer,
                                         size_t error_buffer_size);

bool native_package_resources_get_string(const NativePackageResources* resources, int32_t cookie,
                                         uint32_t string_index, NativeStringCallback callback,
                                         void* context, char* error_buffer,
                                         size_t error_buffer_size);

// Resolves android:string/config_icon_mask from this exact configured package/framework/idmap
// graph. Missing resources, unresolved references, non-string values, and empty/NUL-containing
// path data fail closed.
bool native_package_resources_get_config_icon_mask(const NativePackageResources* resources,
                                                   NativeStringCallback callback, void* context,
                                                   char* error_buffer, size_t error_buffer_size);

// ApkAssets.openXml path: one APK, no resource generation or dynamic-reference table.
// The returned XML tree owns its copied bytes and uses native_compiled_xml_destroy for release.
NativeCompiledXml* native_apk_assets_open_compiled_xml(
        const char* apk_path, const char* xml_path, bool* apk_loaded,
        char* error_buffer, size_t error_buffer_size);
NativeCompiledXml* native_apk_assets_open_compiled_xml_fd(
        int fd, const char* debug_name, const char* xml_path, bool* apk_loaded,
        char* error_buffer, size_t error_buffer_size);

void native_compiled_xml_destroy(NativeCompiledXml* xml);

// ABI-INTEROP: android_content_XmlBlock_nativeCreate
// Copies bytes into the original ResXMLTree; null is malformed binary XML.
NativeXmlBlock* native_xml_block_create(const uint8_t* data, size_t length);
// ABI-INTEROP: android_content_XmlBlock_nativeGetStringBlock
// Acquires the same block independently of the parser's close/destroy boundary.
NativeXmlBlock* native_compiled_xml_acquire_block(const NativeCompiledXml* parser);

// Resources.getAttributeSetSourceResId on the same XmlBlock.Parser; null parse state is zero.
uint32_t native_compiled_xml_source_resource_id(const NativeCompiledXml* xml);
// ABI-INTEROP: android_content_XmlBlock_nativeGetLineNumber
int32_t native_compiled_xml_line_number(const NativeCompiledXml* xml);

// Original XmlBlock native accessors; the Rust owner checks null parse state.
int32_t native_compiled_xml_attribute_count(const NativeCompiledXml* xml);
int32_t native_compiled_xml_attribute_namespace(const NativeCompiledXml* xml, int32_t index);
int32_t native_compiled_xml_attribute_name(const NativeCompiledXml* xml, int32_t index);
int32_t native_compiled_xml_attribute_resource(const NativeCompiledXml* xml, int32_t index);
int32_t native_compiled_xml_id_attribute(const NativeCompiledXml* xml);
int32_t native_compiled_xml_class_attribute(const NativeCompiledXml* xml);
int32_t native_compiled_xml_style_attribute(const NativeCompiledXml* xml);

// Complete original AttributeSet.getPositionDescription operation. False is only the
// native parser's null-document fact; its owner constructs the original NPE at that point.
bool native_compiled_xml_position_description(const NativeCompiledXml* xml, void* context,
        void (*receive)(void*, const uint16_t*, size_t));

// 1: event, -1: XmlPullParserException (BAD_DOCUMENT), 0: bridge/callback failure.
int32_t native_compiled_xml_next(NativeCompiledXml* xml, NativeXmlEventCallback callback,
                              void* context, char* error_buffer, size_t error_buffer_size);

bool native_compiled_xml_visit_attributes(const NativeCompiledXml* xml,
                                          NativeXmlAttributeCallback callback, void* context,
                                          char* error_buffer, size_t error_buffer_size);

bool native_system_theme_apply_style_to_xml(NativeSystemTheme* theme, NativeCompiledXml* xml,
                                            uint32_t def_style_attribute,
                                            uint32_t def_style_resource,
                                            const uint32_t* requested_attributes,
                                            size_t requested_attribute_count,
                                            NativeStyledResourceValue* output_values,
                                            char* error_buffer, size_t error_buffer_size);

#ifdef __cplusplus
}
#endif
