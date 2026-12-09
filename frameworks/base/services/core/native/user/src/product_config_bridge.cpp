// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_user/product_config_bridge.h"
#include "native_resources/resource_bridge.h"
#ifdef __ANDROID__
#include "native_resources/system_resources.h"
#endif

#include <androidfw/AssetManager2.h>
#include <androidfw/ResourceTypes.h>

#include <cstdio>
#include <memory>
#include <string>
#include <utility>
#include <vector>

namespace {

using android::AssetManager2;
using android::ResStringPool;
using android::Res_value;
using android::ResXMLParser;

struct NamedResource {
    const char* type;
    const char* entry;
    const char* key;
    bool debug_only;
};

// These names are the exact framework symbols referenced by UserTypeFactory's built-in builders.
// IDs are resolved from the actual RRO-composed AssetManager rather than embedded in User code.
constexpr NamedResource kBuiltinUserTypeResources[] = {
        {"drawable", "ic_corp_icon_badge_case", "drawable/ic_corp_icon_badge_case", false},
        {"drawable", "ic_corp_badge_case", "drawable/ic_corp_badge_case", false},
        {"drawable", "ic_corp_badge_no_background", "drawable/ic_corp_badge_no_background", false},
        {"string", "managed_profile_label_badge", "string/managed_profile_label_badge", false},
        {"string", "managed_profile_label_badge_2", "string/managed_profile_label_badge_2", false},
        {"string", "managed_profile_label_badge_3", "string/managed_profile_label_badge_3", false},
        {"color", "profile_badge_1", "color/profile_badge_1", false},
        {"color", "profile_badge_2", "color/profile_badge_2", false},
        {"color", "profile_badge_3", "color/profile_badge_3", false},
        {"color", "profile_badge_1_dark", "color/profile_badge_1_dark", false},
        {"color", "profile_badge_2_dark", "color/profile_badge_2_dark", false},
        {"color", "profile_badge_3_dark", "color/profile_badge_3_dark", false},
        {"drawable", "ic_clone_icon_badge", "drawable/ic_clone_icon_badge", false},
        {"drawable", "ic_clone_badge", "drawable/ic_clone_badge", false},
        {"string", "clone_profile_label_badge", "string/clone_profile_label_badge", false},
        {"color", "system_neutral2_800", "color/system_neutral2_800", false},
        {"color", "system_neutral2_900", "color/system_neutral2_900", false},
        {"drawable", "ic_test_icon_badge_experiment", "drawable/ic_test_icon_badge_experiment", true},
        {"drawable", "ic_test_badge_experiment", "drawable/ic_test_badge_experiment", true},
        {"drawable", "ic_test_badge_no_background", "drawable/ic_test_badge_no_background", true},
};

void SetError(char* buffer, size_t size, const std::string& message) {
    if (buffer != nullptr && size > 0) {
        std::snprintf(buffer, size, "%s", message.c_str());
    }
}

int Fail(char* buffer, size_t size, const std::string& message) {
    SetError(buffer, size, message);
    return -1;
}

bool Resolve(AssetManager2* assets, AssetManager2::SelectedValue* value) {
    return assets->ResolveReference(*value).has_value();
}

bool ReadString(AssetManager2* assets, AssetManager2::SelectedValue value, std::string* output) {
    if (!Resolve(assets, &value) || value.type != Res_value::TYPE_STRING) {
        return false;
    }
    const ResStringPool* pool = assets->GetStringPoolForCookie(value.cookie);
    if (pool == nullptr) {
        return false;
    }
    auto string = pool->string8ObjectAt(value.data);
    if (!string.has_value()) {
        return false;
    }
    output->assign(string->string(), string->length());
    return true;
}

bool ReadNamedInteger(AssetManager2* assets, const char* name, int32_t* output) {
    auto id = assets->GetResourceId(name, "integer", "android");
    if (!id.has_value()) {
        return false;
    }
    auto value = assets->GetResource(*id);
    if (!value.has_value() || !Resolve(assets, &*value) ||
        (value->type < Res_value::TYPE_FIRST_INT || value->type > Res_value::TYPE_LAST_INT)) {
        return false;
    }
    *output = static_cast<int32_t>(value->data);
    return true;
}

bool ReadNamedBoolean(AssetManager2* assets, const char* name, bool* output) {
    auto id = assets->GetResourceId(name, "bool", "android");
    if (!id.has_value()) {
        return false;
    }
    auto value = assets->GetResource(*id);
    if (!value.has_value() || !Resolve(assets, &*value) ||
        (value->type < Res_value::TYPE_FIRST_INT || value->type > Res_value::TYPE_LAST_INT)) {
        return false;
    }
    *output = value->data != 0;
    return true;
}

bool ReadNamedStringArray(AssetManager2* assets, const char* name,
                          std::vector<std::string>* output) {
    auto id = assets->GetResourceId(name, "array", "android");
    if (!id.has_value()) {
        return false;
    }
    auto bag = assets->GetBag(*id);
    if (!bag.has_value()) {
        return false;
    }
    output->clear();
    output->reserve((*bag)->entry_count);
    for (size_t index = 0; index < (*bag)->entry_count; ++index) {
        AssetManager2::SelectedValue value(*bag, (*bag)->entries[index]);
        std::string item;
        if (!ReadString(assets, value, &item)) {
            return false;
        }
        output->push_back(std::move(item));
    }
    return true;
}

bool ReadNamedResourceId(AssetManager2* assets, const NamedResource& resource,
                         uint32_t* output) {
    auto id = assets->GetResourceId(resource.entry, resource.type, "android");
    if (!id.has_value()) {
        return false;
    }
    *output = *id;
    return true;
}


struct UserTypesXml {
    uint32_t resource_id = 0;
    int32_t cookie = -1;
    std::string path;
};

bool ResolveUserTypesXml(AssetManager2* assets, UserTypesXml* xml,
                      std::string* error) {
    auto id = assets->GetResourceId("config_user_types", "xml", "android");
    if (!id.has_value()) {
        *error = "framework has no config_user_types resource";
        return false;
    }
    auto value = assets->GetResource(*id);
    if (!value.has_value() || !Resolve(assets, &*value) || value->type != Res_value::TYPE_STRING) {
        *error = "could not resolve config_user_types resource";
        return false;
    }
    const ResStringPool* pool = assets->GetStringPoolForCookie(value->cookie);
    if (pool == nullptr) {
        *error = "config_user_types has no resource string pool";
        return false;
    }
    auto path = pool->string8ObjectAt(value->data);
    if (!path.has_value()) {
        *error = "config_user_types has an invalid XML path";
        return false;
    }
    xml->resource_id = *id;
    xml->cookie = value->cookie;
    xml->path.assign(path->string(), path->length());
    return true;
}

struct OwnedAttribute {
    std::string name;
    std::string string_value;
    uint32_t data_type = Res_value::TYPE_NULL;
    uint32_t data = 0;
    uint32_t resource_id = 0;
    bool has_string = false;
    bool was_reference = false;
    bool namespaced = false;
};

bool SendXml(NativeCompiledXml* parser, NativeUserProductConfigCallback callback, void* context,
             char* error_buffer, size_t error_buffer_size) {
    auto fail = [&](const char* error) {
        SetError(error_buffer, error_buffer_size, error);
        return false;
    };
    bool saw_element = false;
    for (;;) {
        struct Event {
            int32_t type;
            std::string name;
        } current{};
        if (!native_compiled_xml_next(parser,
                [](void* opaque, int32_t event, uint32_t, const char*, const char* name,
                   const char*) -> bool {
                    auto& current = *static_cast<Event*>(opaque);
                    current.type = event;
                    current.name = name;
                    return true;
                }, &current, error_buffer, error_buffer_size)) return false;
        const int32_t event = current.type;
        if (event == ResXMLParser::END_DOCUMENT) {
            break;
        }
        if (event != ResXMLParser::START_TAG && event != ResXMLParser::END_TAG) {
            continue;
        }
        const std::string& element_name = current.name;
        if (element_name.empty()) {
            return fail("config_user_types element has no valid name");
        }
        saw_element = true;

        std::vector<OwnedAttribute> owned_attributes;
        std::vector<NativeUserXmlAttribute> attributes;
        if (event == ResXMLParser::START_TAG) {
            if (!native_compiled_xml_visit_attributes(parser,
                    [](void* opaque, uint32_t, const char* namespace_uri, const char* name, uint8_t type,
                       uint32_t data, const char* string_value, const char* raw_value) -> bool {
                        if (name == nullptr || *name == '\0') return false;
                        OwnedAttribute attribute;
                        attribute.name = name;
                        attribute.namespaced = namespace_uri != nullptr && *namespace_uri != '\0';
                        attribute.data_type = type;
                        attribute.data = data;
                        attribute.was_reference = type == Res_value::TYPE_REFERENCE;
                        if (attribute.was_reference) attribute.resource_id = data;
                        // XmlBlock.getAttributeValue prefers rawValue; aapt may omit it,
                        // in which case TYPE_STRING comes from the block's typed string pool.
                        const char* text = raw_value != nullptr ? raw_value : string_value;
                        if (text != nullptr) {
                            attribute.string_value = text;
                            attribute.has_string = true;
                        }
                        static_cast<std::vector<OwnedAttribute>*>(opaque)->push_back(
                                std::move(attribute));
                        return true;
                    }, &owned_attributes, error_buffer, error_buffer_size)) return false;
            attributes.reserve(owned_attributes.size());
            for (const OwnedAttribute& attribute : owned_attributes) {
                attributes.push_back(NativeUserXmlAttribute{
                        .name = attribute.name.c_str(),
                        .string_value = attribute.has_string ? attribute.string_value.c_str() : nullptr,
                        .data_type = attribute.data_type,
                        .data = attribute.data,
                        .resource_id = attribute.resource_id,
                        .was_reference = attribute.was_reference,
                        .namespaced = attribute.namespaced,
                });
            }
        }
        const int32_t event_type = event == ResXMLParser::START_TAG
                ? NATIVE_USER_XML_START_ELEMENT
                : NATIVE_USER_XML_END_ELEMENT;
        if (!callback(context, event_type, nullptr, element_name.c_str(), attributes.data(),
                      attributes.size())) {
            return fail("UserTypeFactory rejected framework configuration");
        }
    }
    if (!saw_element) {
        return fail("config_user_types XML has no document element");
    }
    return true;
}

}  // namespace

static int ReadProductFacts(AssetManager2& assets,
                           bool include_debug_user_type_resources,
                           NativeUserProductConfigCallback callback,
                           void* context, char* error_buffer,
                           size_t error_buffer_size, UserTypesXml* xml) {
    if (callback == nullptr) {
        return Fail(error_buffer, error_buffer_size, "invalid User framework bridge arguments");
    }

    std::string error;

    NativeUserFrameworkFacts facts{};
    if (!ReadNamedInteger(&assets, "config_multiuserMaximumUsers", &facts.multiuser_maximum_users) ||
        !ReadNamedInteger(&assets, "config_userTypePackageWhitelistMode",
                          &facts.user_type_package_whitelist_mode) ||
        !ReadNamedBoolean(&assets, "config_guestUserEphemeral", &facts.guest_user_ephemeral) ||
        !ReadNamedBoolean(&assets, "config_isMainUserPermanentAdmin",
                          &facts.main_user_permanent_admin) ||
        !ReadNamedBoolean(&assets, "config_canSwitchToHeadlessSystemUser",
                          &facts.can_switch_to_headless_system_user)) {
        return Fail(error_buffer, error_buffer_size,
                    "failed to resolve required UserManager framework configuration");
    }

    std::vector<std::string> first_user_restrictions;
    if (!ReadNamedStringArray(&assets, "config_defaultFirstUserRestrictions",
                              &first_user_restrictions)) {
        return Fail(error_buffer, error_buffer_size,
                    "failed to resolve config_defaultFirstUserRestrictions");
    }
    std::vector<const char*> restriction_pointers;
    restriction_pointers.reserve(first_user_restrictions.size());
    for (const std::string& restriction : first_user_restrictions) {
        restriction_pointers.push_back(restriction.c_str());
    }

    std::vector<NativeUserNamedResourceId> resource_ids;
    resource_ids.reserve(sizeof(kBuiltinUserTypeResources) / sizeof(kBuiltinUserTypeResources[0]));
    for (const NamedResource& resource : kBuiltinUserTypeResources) {
        if (resource.debug_only && !include_debug_user_type_resources) {
            continue;
        }
        uint32_t resource_id = 0;
        if (!ReadNamedResourceId(&assets, resource, &resource_id)) {
            return Fail(error_buffer, error_buffer_size,
                        std::string("failed to resolve UserTypeFactory resource ") + resource.key);
        }
        resource_ids.push_back(NativeUserNamedResourceId{
                .name = resource.key,
                .resource_id = resource_id,
        });
    }
    facts.default_first_user_restrictions = restriction_pointers.data();
    facts.default_first_user_restriction_count = restriction_pointers.size();
    facts.built_in_resource_ids = resource_ids.data();
    facts.built_in_resource_id_count = resource_ids.size();
    if (!callback(context, NATIVE_USER_FRAMEWORK_FACTS, &facts, nullptr, nullptr, 0)) {
        return Fail(error_buffer, error_buffer_size, "User owner rejected framework facts");
    }

    if (xml != nullptr && !ResolveUserTypesXml(&assets, xml, &error)) {
        return Fail(error_buffer, error_buffer_size, error);
    }
    return 0;
}

extern "C" int native_user_read_product_config(const void* framework_assets,
        bool include_debug_user_type_resources, NativeUserProductConfigCallback callback,
        void* context, char* error_buffer, size_t error_buffer_size) {
    AssetManager2 assets;
    if (!native_framework_assets_apply_to_manager(
            static_cast<const NativeFrameworkResources*>(framework_assets), &assets,
            error_buffer, error_buffer_size)) return -1;
    UserTypesXml xml;
    if (ReadProductFacts(assets, include_debug_user_type_resources, callback, context,
                         error_buffer, error_buffer_size, &xml) != 0) return -1;
    // Explicit-asset fixtures use the same Core XML implementation, not the production cache.
    int32_t failure_kind = 0;
    std::unique_ptr<NativeXmlBlock, decltype(&native_xml_block_destroy)> block(
            native_resource_manager_open_system_xml_block(&assets,
                    static_cast<const NativeFrameworkResources*>(framework_assets),
                    xml.cookie, xml.path.c_str(), error_buffer, error_buffer_size, &failure_kind),
            native_xml_block_destroy);
    if (!block) return failure_kind == 1 ? -3 : -1;
    std::unique_ptr<NativeCompiledXml, decltype(&native_compiled_xml_destroy)> parser(
            native_xml_block_new_parser(block.get(), xml.resource_id,
                                       error_buffer, error_buffer_size),
            native_compiled_xml_destroy);
    if (!parser) return -1;
    return SendXml(parser.get(), callback, context, error_buffer, error_buffer_size) ? 0 : -2;
}

#ifdef __ANDROID__
extern "C" int native_user_read_system_product_config(
        bool include_debug_user_type_resources, NativeUserProductConfigCallback callback,
        void* context, char* error_buffer, size_t error_buffer_size, void** owned_failure) {
    struct Read {
        bool debug;
        NativeUserProductConfigCallback callback;
        void* context;
        char* error;
        size_t capacity;
    } read{include_debug_user_type_resources, callback, context, error_buffer, error_buffer_size};
    // Only immutable User facts cross this callback. Production XML is opened by User's Rust
    // consumer through the classified Resources.getXml interface after this borrow ends.
    if (!native_system_resources_with_manager([](void* opaque, void* manager) -> bool {
        auto& read = *static_cast<Read*>(opaque);
        return ReadProductFacts(*static_cast<AssetManager2*>(manager), read.debug, read.callback,
                               read.context, read.error, read.capacity, nullptr) == 0;
    }, &read, error_buffer, error_buffer_size, owned_failure)) return -1;
    return 0;
}
#endif
