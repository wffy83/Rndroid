// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include "native_package/manifest_bridge.h"

#include <androidfw/ApkAssets.h>
#include <androidfw/AssetManager2.h>
#include <androidfw/ResourceTypes.h>
#include <utils/String8.h>

#include <cstdio>
#include <memory>
#include <string>
#include <utility>
#include <vector>

namespace {

using android::ApkAssets;
using android::Asset;
using android::AssetManager2;
using android::Res_value;
using android::ResStringPool;
using android::ResXMLParser;
using android::ResXMLTree;
using android::String8;

void SetError(char* buffer, size_t size, const std::string& message) {
    if (buffer == nullptr || size == 0) {
        return;
    }
    std::snprintf(buffer, size, "%s", message.c_str());
}

std::string Utf8(const char16_t* value, size_t length) {
    if (value == nullptr) {
        return {};
    }
    const String8 converted(value, length);
    return std::string(converted.c_str(), converted.size());
}

struct OwnedAttribute {
    std::string namespace_uri;
    std::string name;
    std::string string_value;
    uint32_t data_type = Res_value::TYPE_NULL;
    uint32_t data = 0;
    uint32_t reference_id = 0;
    int32_t asset_cookie = -1;
    uint32_t resolved_resource_id = 0;
    bool has_string = false;
    bool resolved = false;
    bool was_reference = false;
    bool has_string_array = false;
    std::vector<std::string> string_array_values;
    std::vector<const char*> string_array_pointers;
};

bool ReadStringArray(const AssetManager2& assets, const android::ResolvedBag& bag,
                     std::vector<std::string>* output) {
    output->clear();
    output->reserve(bag.entry_count);
    for (size_t index = 0; index < bag.entry_count; ++index) {
        AssetManager2::SelectedValue value(&bag, bag.entries[index]);
        if (!assets.ResolveReference(value).has_value() || value.type != Res_value::TYPE_STRING) {
            return false;
        }
        const ResStringPool* pool = assets.GetStringPoolForCookie(value.cookie);
        if (pool == nullptr) {
            return false;
        }
        auto string = pool->string8At(value.data);
        if (!string.has_value()) {
            return false;
        }
        output->emplace_back(string->data(), string->size());
    }
    return true;
}

bool ResolveAttribute(const ResXMLTree& tree, size_t index, const AssetManager2& assets,
                      OwnedAttribute* output) {
    size_t length = 0;
    const char16_t* namespace_uri = tree.getAttributeNamespace(index, &length);
    output->namespace_uri = Utf8(namespace_uri, length);
    const char16_t* name = tree.getAttributeName(index, &length);
    output->name = Utf8(name, length);

    Res_value value{};
    // ResXMLParser returns the string-pool block/cookie on success, not status_t NO_ERROR.
    if (tree.getAttributeValue(index, &value) < 0) {
        return false;
    }
    output->data_type = value.dataType;
    output->data = value.data;
    output->was_reference = value.dataType == Res_value::TYPE_REFERENCE;
    output->reference_id = output->was_reference ? value.data : 0;

    // RetrieveAttributes treats @null as undefined TYPE_NULL, not unresolved reference zero.
    if (output->was_reference && value.data == 0) {
        output->data_type = Res_value::TYPE_NULL;
        output->data = Res_value::DATA_NULL_UNDEFINED;
        output->resolved = true;
        return true;
    }

    if (output->was_reference) {
        auto bag = assets.GetBag(value.data);
        if (bag.has_value()) {
            // Keep the original reference for styles and other complex resources.
            // String arrays carry their values separately for manifest consumers.
            output->has_string_array = ReadStringArray(assets, **bag, &output->string_array_values);
            return true;
        }
    }

    if (value.dataType == Res_value::TYPE_STRING) {
        const char16_t* string_value = tree.getAttributeStringValue(index, &length);
        output->string_value = Utf8(string_value, length);
        output->has_string = true;
        output->resolved = true;
        return true;
    }

    if (value.dataType != Res_value::TYPE_REFERENCE) {
        output->resolved = value.dataType != Res_value::TYPE_ATTRIBUTE;
        return true;
    }

    auto selected = assets.GetResource(value.data);
    if (!selected.has_value()) {
        return true;
    }
    if (!assets.ResolveReference(*selected).has_value()) {
        return true;
    }
    output->data_type = selected->type;
    output->data = selected->data;
    output->resolved = true;
    output->asset_cookie = selected->cookie == android::kInvalidCookie
            ? -1 : static_cast<int32_t>(selected->cookie) + 1;
    output->resolved_resource_id = selected->resid;
    // Resolution may itself reach @null; RetrieveAttributes normalizes after resolution.
    if (selected->type == Res_value::TYPE_REFERENCE && selected->data == 0) {
        output->data_type = Res_value::TYPE_NULL;
        output->data = Res_value::DATA_NULL_UNDEFINED;
        output->asset_cookie = -1;
    }
    if (selected->type == Res_value::TYPE_STRING) {
        const ResStringPool* pool = assets.GetStringPoolForCookie(selected->cookie);
        if (pool == nullptr) {
            output->resolved = false;
            return true;
        }
        auto string = pool->string8At(selected->data);
        if (!string.has_value()) {
            output->resolved = false;
            return true;
        }
        output->string_value.assign(string->data(), string->size());
        output->has_string = true;
    }
    return true;
}

bool AddApk(const char* path, android::package_property_t flags,
            std::vector<std::unique_ptr<ApkAssets>>* owned, std::vector<const ApkAssets*>* raw,
            std::string* error) {
    auto apk = ApkAssets::Load(path, flags);
    if (apk == nullptr) {
        *error = std::string("could not load APK ") + path;
        return false;
    }
    raw->push_back(apk.get());
    owned->push_back(std::move(apk));
    return true;
}

} // namespace

extern "C" int32_t native_package_decode_manifest(const char* framework_res_apk,
                                                  const void* const* system_apks,
                                                  size_t system_apk_count, int32_t resources_sdk,
                                                  const char* base_apk, const char* manifest_apk,
                                                  NativePackageManifestCallback callback,
                                                  void* context, char* error_buffer,
                                                  size_t error_buffer_size) {
    if (base_apk == nullptr || base_apk[0] == '\0' || manifest_apk == nullptr ||
        manifest_apk[0] == '\0' || callback == nullptr) {
        SetError(error_buffer, error_buffer_size, "invalid manifest decoder arguments");
        return -1;
    }

    std::vector<std::unique_ptr<ApkAssets>> owned;
    std::vector<const ApkAssets*> raw;
    std::string error;
#if defined(__ANDROID__)
    (void)framework_res_apk;
    // AssetManager.setApkAssets prepends the original process-shared system
    // array. The Rust caller retains that graph through this manager's destruction.
    if (system_apks == nullptr || system_apk_count == 0) {
        SetError(error_buffer, error_buffer_size, "missing original system ApkAssets");
        return -1;
    }
    for (size_t index = 0; index < system_apk_count; ++index) {
        if (system_apks[index] == nullptr) {
            SetError(error_buffer, error_buffer_size, "null original system ApkAssets element");
            return -1;
        }
        raw.push_back(static_cast<const ApkAssets*>(system_apks[index]));
    }
#else
    (void)system_apks;
    (void)system_apk_count;
    if (framework_res_apk != nullptr && framework_res_apk[0] != '\0' &&
        !AddApk(framework_res_apk, android::PROPERTY_SYSTEM, &owned, &raw, &error)) {
        SetError(error_buffer, error_buffer_size, error);
        return -1;
    }
#endif
    if (!AddApk(base_apk, 0U, &owned, &raw, &error)) {
        SetError(error_buffer, error_buffer_size, error);
        return -1;
    }
    if (std::string(base_apk) != manifest_apk && !AddApk(manifest_apk, 0U, &owned, &raw, &error)) {
        SetError(error_buffer, error_buffer_size, error);
        return -1;
    }

    AssetManager2 assets;
    // DefaultSplitAssetLoader's default configuration with RESOURCES_SDK_INT.
    // Configuration remains private to this parsing AssetManager.
    android::ResTable_config configuration{};
    configuration.sdkVersion = static_cast<uint16_t>(resources_sdk);
    assets.SetConfiguration(configuration);
    if (!assets.SetApkAssets(raw)) {
        SetError(error_buffer, error_buffer_size, "could not construct manifest AssetManager");
        return -1;
    }
    const android::ApkAssetsCookie manifest_cookie = static_cast<int32_t>(raw.size() - 1);
    std::unique_ptr<Asset> manifest =
            assets.OpenNonAsset("AndroidManifest.xml", manifest_cookie, Asset::ACCESS_BUFFER);
    if (manifest == nullptr) {
        SetError(error_buffer, error_buffer_size, "APK has no AndroidManifest.xml");
        return -1;
    }

    // NativeOpenXmlAsset: compiled XML references use the same APK-cookie mapping as
    // AssetManager2 (including shared-library APKs such as the reference WebView).
    ResXMLTree tree(assets.GetDynamicRefTableForCookie(manifest_cookie));
    if (tree.setTo(manifest->getBuffer(true), manifest->getLength(), false) != android::NO_ERROR) {
        SetError(error_buffer, error_buffer_size, "compiled AndroidManifest.xml is invalid");
        return -1;
    }

    bool saw_element = false;
    for (;;) {
        const ResXMLParser::event_code_t event = tree.next();
        if (event == ResXMLParser::END_DOCUMENT) {
            break;
        }
        if (event == ResXMLParser::BAD_DOCUMENT) {
            SetError(error_buffer, error_buffer_size, "compiled AndroidManifest.xml is truncated");
            return -1;
        }
        if (event != ResXMLParser::START_TAG && event != ResXMLParser::END_TAG) {
            continue;
        }

        size_t name_length = 0;
        const char16_t* element_name_utf16 = tree.getElementName(&name_length);
        const std::string element_name = Utf8(element_name_utf16, name_length);
        if (element_name.empty()) {
            SetError(error_buffer, error_buffer_size, "manifest element has no valid name");
            return -1;
        }
        saw_element = true;

        std::vector<OwnedAttribute> owned_attributes;
        std::vector<NativePackageManifestAttribute> attributes;
        if (event == ResXMLParser::START_TAG) {
            const size_t count = tree.getAttributeCount();
            owned_attributes.reserve(count);
            for (size_t index = 0; index < count; ++index) {
                OwnedAttribute attribute;
                if (!ResolveAttribute(tree, index, assets, &attribute)) {
                    SetError(error_buffer, error_buffer_size,
                             "manifest contains an invalid compiled attribute");
                    return -1;
                }
                owned_attributes.push_back(std::move(attribute));
            }
            attributes.reserve(count);
            for (OwnedAttribute& attribute : owned_attributes) {
                if (attribute.has_string_array) {
                    attribute.string_array_pointers.clear();
                    attribute.string_array_pointers.reserve(attribute.string_array_values.size());
                    for (const std::string& value : attribute.string_array_values) {
                        attribute.string_array_pointers.push_back(value.c_str());
                    }
                }
                attributes.push_back(NativePackageManifestAttribute{
                        .namespace_uri = attribute.namespace_uri.c_str(),
                        .name = attribute.name.c_str(),
                        .string_value =
                                attribute.has_string ? attribute.string_value.c_str() : nullptr,
                        .data_type = attribute.data_type,
                        .data = attribute.data,
                        .reference_id = attribute.reference_id,
                        .resolved = attribute.resolved,
                        .was_reference = attribute.was_reference,
                        .string_array_values = attribute.has_string_array
                                ? attribute.string_array_pointers.data()
                                : nullptr,
                        .string_array_value_count = attribute.string_array_pointers.size(),
                        .string_array_resolved = attribute.has_string_array,
                        .asset_cookie = attribute.asset_cookie,
                        .resolved_resource_id = attribute.resolved_resource_id,
                });
            }
        }

        const int32_t callback_event = event == ResXMLParser::START_TAG
                ? NATIVE_PACKAGE_MANIFEST_START_ELEMENT
                : NATIVE_PACKAGE_MANIFEST_END_ELEMENT;
        if (!callback(context, callback_event, element_name.c_str(), attributes.data(),
                      attributes.size())) {
            SetError(error_buffer, error_buffer_size, "manifest consumer rejected decoded XML");
            return -1;
        }
    }
    if (!saw_element) {
        SetError(error_buffer, error_buffer_size, "AndroidManifest.xml has no document element");
        return -1;
    }
    return 0;
}

extern "C" int32_t native_package_read_overlayable_actor(
        const char* target_apk, const char* overlayable_name,
        NativePackageOverlayableActorCallback callback, void* context, char* error_buffer,
        size_t error_buffer_size) {
    if (target_apk == nullptr || target_apk[0] == '\0' ||
        (overlayable_name != nullptr && (overlayable_name[0] == '\0' || callback == nullptr))) {
        SetError(error_buffer, error_buffer_size, "invalid overlayable actor arguments");
        return -1;
    }

    std::vector<std::unique_ptr<ApkAssets>> owned;
    std::vector<const ApkAssets*> raw;
    std::string error;
    if (!AddApk(target_apk, 0U, &owned, &raw, &error)) {
        SetError(error_buffer, error_buffer_size, error);
        return -1;
    }
    const auto& packages = owned[0]->GetLoadedArsc()->GetPackages();
    if (packages.size() != 1U) {
        SetError(error_buffer, error_buffer_size,
                 "target APK does not contain exactly one resource package");
        return -1;
    }
    const auto& overlayables = packages[0]->GetOverlayableMap();
    if (overlayable_name == nullptr) {
        return overlayables.empty() ? 0 : 1;
    }
    const auto found = overlayables.find(overlayable_name);
    if (found == overlayables.end()) {
        return 0;
    }
    if (!callback(context, found->second.c_str())) {
        SetError(error_buffer, error_buffer_size, "overlayable actor callback rejected value");
        return -1;
    }
    return 1;
}
