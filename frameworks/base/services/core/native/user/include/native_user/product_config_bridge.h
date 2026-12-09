// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// One framework resource ID retained by UserTypeFactory. `name` is the stable
// "type/entry" resource name and remains valid only for the callback duration.
struct NativeUserNamedResourceId {
    const char* name;
    uint32_t resource_id;
};

// RRO-resolved framework facts used by UserManagerService and UserTypeFactory. All pointers are
// borrowed for the duration of the callback; the Rust User owner copies them immediately.
struct NativeUserFrameworkFacts {
    int32_t multiuser_maximum_users;
    int32_t user_type_package_whitelist_mode;
    bool guest_user_ephemeral;
    bool main_user_permanent_admin;
    bool can_switch_to_headless_system_user;
    const char* const* default_first_user_restrictions;
    size_t default_first_user_restriction_count;
    const struct NativeUserNamedResourceId* built_in_resource_ids;
    size_t built_in_resource_id_count;
};

// One typed, decoded attribute from RRO-resolved config_user_types.xml.
struct NativeUserXmlAttribute {
    const char* name;
    // Raw XML text when present, otherwise the decoded TYPE_STRING value. This keeps
    // XmlPullParser#getAttributeValue() semantics: UserTypeFactory does not resolve arbitrary
    // XML attribute references before parsing its integer/string attributes.
    const char* string_value;
    uint32_t data_type;
    uint32_t data;
    // The original @resource reference, if present. This is exactly what
    // XmlPullParser.getAttributeResourceValue() observes for badge resources.
    uint32_t resource_id;
    // True only for a compiled TYPE_REFERENCE. In particular, @null is a reference with ID 0,
    // whereas an inline/string/missing `res` attribute is not a resource value and must be
    // skipped by UserTypeFactory's setResAttributeArray().
    bool was_reference;
    bool namespaced;
};

enum NativeUserFrameworkEvent {
    NATIVE_USER_FRAMEWORK_FACTS = 1,
    NATIVE_USER_XML_START_ELEMENT = 2,
    NATIVE_USER_XML_END_ELEMENT = 3,
};

typedef bool (*NativeUserProductConfigCallback)(
        void* context, int32_t event_type, const struct NativeUserFrameworkFacts* facts,
        const char* element_name, const struct NativeUserXmlAttribute* attributes,
        size_t attribute_count);

// Reads User's framework resources using Android's AssetManager2. `idmap_paths` is the immutable
// OverlayManager snapshot for target package android, in Android precedence order. The bridge
// neither scans resource-cache nor guesses a product overlay.
// Production reads use the original shared and configured system AssetManager.
#ifdef __ANDROID__
int native_user_read_system_product_config(bool include_debug_user_type_resources,
        NativeUserProductConfigCallback callback, void* context,
        char* error_buffer, size_t error_buffer_size, void** owned_failure);
#endif

int native_user_read_product_config(const void* framework_assets,
                                    bool include_debug_user_type_resources,
                                    NativeUserProductConfigCallback callback, void* context,
                                    char* error_buffer, size_t error_buffer_size);

#ifdef __cplusplus
}
#endif
