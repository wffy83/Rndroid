// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#define ATRACE_TAG ATRACE_TAG_RESOURCES
#include "native_resources/resource_bridge.h"
#include "native_resources_manager/apk_assets.h"
#include <android-base/unique_fd.h>
#include <android-base/logging.h>
#include <android-base/stringprintf.h>
#include <fcntl.h>

#include <androidfw/ApkAssets.h>
#include <androidfw/Asset.h>
#include <androidfw/AssetManager2.h>
#include <androidfw/AttributeResolution.h>
#include <androidfw/LoadedArsc.h>
#include <androidfw/ResourceTypes.h>
#include <androidfw/ResourceUtils.h>
#include <utils/String8.h>
#include <utils/String16.h>
#include <utils/Trace.h>

#include <cstdint>
#include <cstdio>
#include <cstring>
#include <limits>
#include <memory>
#include <string>
#include <utility>
#include <vector>

struct FrameworkAssetGraph {
    std::vector<std::shared_ptr<android::ApkAssets>> owned_assets;
    std::vector<const android::ApkAssets*> assets;
};

struct NativeFrameworkResources {
    std::shared_ptr<const FrameworkAssetGraph> graph;
};

struct NativeSystemAssetManager {
    // ApkAssets must outlive the manager referring to them.
    std::shared_ptr<const FrameworkAssetGraph> graph;
    android::AssetManager2 asset_manager;
};

struct PackageAssetGraph {
    std::shared_ptr<const FrameworkAssetGraph> framework;
    std::vector<std::shared_ptr<android::ApkAssets>> owned_package_assets;
    std::vector<const android::ApkAssets*> assets;
};

struct NativePackageResources {
    // Declared before AssetManager2 so the manager is destroyed first.
    std::shared_ptr<const PackageAssetGraph> graph;
    android::AssetManager2 asset_manager;
};

struct NativeSystemTheme {
    std::shared_ptr<const PackageAssetGraph> graph;
    android::AssetManager2 asset_manager;
    std::unique_ptr<android::Theme> theme;
};

#if defined(__ANDROID__)
// ABI-INTEROP: android_content_XmlBlock_nativeGetStringBlock
extern "C" void* native_xml_block_string_block_create(void* pool);
// ABI-INTEROP: android_content_XmlBlock_nativeGetStringBlock
extern "C" void native_xml_block_string_block_destroy(void* block);
#endif

struct XmlBlockData {
    // Holding table (reverse C++ destruction order):
    // graph/system_graph/apk_assets / independent native asset ownership / dynamic
    // references and source assets / last block, parser or original Cursor loan.
    // tree / owned ResXMLTree, including its copied bytes and pool / after strings.
    // strings / same original mStrings Arc, borrowing tree's pool / before tree.
    std::shared_ptr<const PackageAssetGraph> graph;
    std::shared_ptr<const FrameworkAssetGraph> system_graph;
    std::unique_ptr<android::ApkAssets> apk_assets;
    std::unique_ptr<android::ResXMLTree> tree;
#if defined(__ANDROID__)
    // One logical XmlBlock has one final mStrings. All its Parser shells share
    // this same member; no native-address cache/registry and no pool ownership.
    // Member destruction precedes tree destruction (reverse declaration order).
    std::unique_ptr<void, decltype(&native_xml_block_string_block_destroy)> strings{
            nullptr, native_xml_block_string_block_destroy};
#endif
};

struct NativeXmlBlock {
    // Independently retained immutable block; neither a parser nor another pool.
    std::shared_ptr<const XmlBlockData> data;
};

struct NativeCompiledXml {
    // Every parser retains the same immutable block; the cache never owns a shared cursor.
    std::shared_ptr<const XmlBlockData> block;
    std::unique_ptr<android::ResXMLParser> parser;
};

namespace {

using android::ApkAssets;
using android::AssetManager2;
using android::Res_value;
using android::ResStringPool;
using android::ResXMLParser;

int Fail(char* buffer, size_t size, const std::string& message) {
    if (buffer != nullptr && size > 0) {
        std::snprintf(buffer, size, "%s", message.c_str());
    }
    return -1;
}

template <typename T>
T* FailPointer(char* buffer, size_t size, const std::string& message) {
    Fail(buffer, size, message);
    return nullptr;
}

bool SetAssets(AssetManager2* asset_manager, const std::vector<const ApkAssets*>& assets,
               char* error_buffer, size_t error_buffer_size) {
    if (!asset_manager->SetApkAssets(assets)) {
        Fail(error_buffer, error_buffer_size, "failed to configure resource AssetManager2");
        return false;
    }
    return true;
}

bool ApplyConfiguration(AssetManager2* asset_manager, const NativeResourcesConfiguration& input,
                        char* error_buffer, size_t error_buffer_size) {
    if (input.bcp47_locale == nullptr || input.layout_direction < 0 || input.layout_direction > 2) {
        Fail(error_buffer, error_buffer_size, "invalid Resources configuration");
        return false;
    }

    android::ResTable_config configuration;
    std::memset(&configuration, 0, sizeof(configuration));
    configuration.mcc = static_cast<uint16_t>(input.mcc);
    configuration.mnc = static_cast<uint16_t>(input.mnc);
    configuration.orientation = static_cast<uint8_t>(input.orientation);
    configuration.touchscreen = static_cast<uint8_t>(input.touchscreen);
    configuration.density = static_cast<uint16_t>(input.density_dpi);
    configuration.keyboard = static_cast<uint8_t>(input.keyboard);
    configuration.inputFlags = static_cast<uint8_t>(input.keyboard_hidden);
    configuration.navigation = static_cast<uint8_t>(input.navigation);
    configuration.screenWidth = static_cast<uint16_t>(input.screen_width_px);
    configuration.screenHeight = static_cast<uint16_t>(input.screen_height_px);
    configuration.smallestScreenWidthDp = static_cast<uint16_t>(input.smallest_screen_width_dp);
    configuration.screenWidthDp = static_cast<uint16_t>(input.screen_width_dp);
    configuration.screenHeightDp = static_cast<uint16_t>(input.screen_height_dp);
    configuration.screenLayout = static_cast<uint8_t>(input.screen_layout);
    configuration.screenLayout = static_cast<uint8_t>(
            (configuration.screenLayout & ~android::ResTable_config::MASK_LAYOUTDIR) |
            (input.layout_direction << android::ResTable_config::SHIFT_LAYOUTDIR));
    configuration.screenLayout2 = static_cast<uint8_t>((input.screen_layout & 0x300) >> 8);
    configuration.uiMode = static_cast<uint8_t>(input.ui_mode);
    configuration.colorMode = static_cast<uint8_t>(input.color_mode);
    configuration.grammaticalInflection = static_cast<uint8_t>(input.grammatical_gender);
    configuration.sdkVersion = static_cast<uint16_t>(input.sdk_version);
    configuration.setBcp47Locale(input.bcp47_locale);
    asset_manager->SetConfiguration(configuration);
    return true;
}

std::shared_ptr<ApkAssets> Share(std::unique_ptr<ApkAssets> assets) {
    return std::shared_ptr<ApkAssets>(std::move(assets));
}

int32_t ToExternalCookie(android::ApkAssetsCookie cookie) {
    return cookie == android::kInvalidCookie ? -1 : cookie;
}

bool ReportValue(const AssetManager2& asset_manager, const AssetManager2::SelectedValue& value,
                 NativeResourceValueCallback callback, void* context, char* error_buffer,
                 size_t error_buffer_size) {
    const char* string_value = nullptr;
    android::String8 string_storage;
    if (value.type == Res_value::TYPE_STRING) {
        const ResStringPool* pool = asset_manager.GetStringPoolForCookie(value.cookie);
        if (pool == nullptr) {
            Fail(error_buffer, error_buffer_size, "resource string cookie has no string pool");
            return false;
        }
        auto string = pool->string8ObjectAt(value.data);
        if (!string.has_value()) {
            Fail(error_buffer, error_buffer_size, "resource string index is invalid");
            return false;
        }
        string_storage.setTo(string->string(), string->length());
        string_value = string_storage.c_str();
    }
    if (!callback(context, ToExternalCookie(value.cookie), value.type, value.data, value.resid,
                  value.flags, value.config.density, string_value)) {
        Fail(error_buffer, error_buffer_size, "resource value callback rejected value");
        return false;
    }
    return true;
}

// Borrow pool bytes or temporary storage through the synchronous callback.
// A missing string is distinct from an empty one.
const char* ReadXmlString(const ResStringPool& pool, int32_t id, android::String8& storage) {
    if (id < 0) return nullptr;
    const auto value = pool.string8ViewAt(id, storage);
    return value.has_value() ? value->data() : nullptr;
}

bool Resolve(const AssetManager2* assets, AssetManager2::SelectedValue* value) {
    return assets->ResolveReference(*value).has_value();
}

bool ReadString(const AssetManager2* assets, AssetManager2::SelectedValue value,
                std::string* output) {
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

bool ReadNamedString(const AssetManager2* assets, const char* name, std::string* output) {
    auto id = assets->GetResourceId(name, "string", "android");
    if (!id.has_value()) {
        return false;
    }
    auto value = assets->GetResource(*id);
    return value.has_value() && ReadString(assets, *value, output);
}

bool ReadNamedBoolean(AssetManager2* assets, const char* name, bool* output) {
    auto id = assets->GetResourceId(name, "bool", "android");
    if (!id.has_value()) {
        return false;
    }
    auto value = assets->GetResource(*id);
    if (!value.has_value() || !Resolve(assets, &*value) ||
        value->type != Res_value::TYPE_INT_BOOLEAN) {
        return false;
    }
    *output = value->data != 0;
    return true;
}

bool ReadNamedInteger(AssetManager2* assets, const char* name, int32_t* output) {
    auto id = assets->GetResourceId(name, "integer", "android");
    if (!id.has_value()) {
        return false;
    }
    auto value = assets->GetResource(*id);
    if (!value.has_value() || !Resolve(assets, &*value) ||
        value->type < Res_value::TYPE_FIRST_INT || value->type > Res_value::TYPE_LAST_INT) {
        return false;
    }
    // Resources.getInteger() returns TypedValue.data as Java's signed 32-bit int.
    *output = static_cast<int32_t>(value->data);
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

} // namespace

extern "C" NativeFrameworkResources* native_framework_assets_open(
        const char* framework_res_apk, char* error_buffer, size_t error_buffer_size) {
    if (framework_res_apk == nullptr) {
        return FailPointer<NativeFrameworkResources>(error_buffer, error_buffer_size, "null framework APK");
    }
    auto graph = std::make_shared<FrameworkAssetGraph>();
    auto framework = ApkAssets::Load(framework_res_apk, android::PROPERTY_SYSTEM);
    if (framework == nullptr) {
        return FailPointer<
                NativeFrameworkResources>(error_buffer, error_buffer_size,
                                          std::string("failed to load framework resources: ") +
                                                  framework_res_apk);
    }
    graph->owned_assets.push_back(Share(std::move(framework)));
    graph->assets.push_back(graph->owned_assets.front().get());
    return new NativeFrameworkResources{std::move(graph)};
}

extern "C" NativeFrameworkResources* native_framework_assets_with_overlays(
        const NativeFrameworkResources* base, const char* const* idmap_paths, size_t idmap_path_count,
        char* error_buffer, size_t error_buffer_size) {
    if (base == nullptr || base->graph == nullptr || (idmap_path_count > 0 && idmap_paths == nullptr)) {
        return FailPointer<NativeFrameworkResources>(error_buffer, error_buffer_size, "invalid framework assets");
    }
    auto graph = std::make_shared<FrameworkAssetGraph>();
    // Retain the already loaded framework ApkAssets, not another mmap/resource-table load.
    graph->owned_assets = base->graph->owned_assets;
    for (size_t index = 0; index < idmap_path_count; ++index) {
        if (idmap_paths[index] == nullptr) {
            return FailPointer<NativeFrameworkResources>(error_buffer, error_buffer_size,
                                                         "null framework overlay idmap path");
        }
        auto overlay = ApkAssets::LoadOverlay(idmap_paths[index], android::PROPERTY_SYSTEM);
        if (overlay == nullptr) {
            return FailPointer<
                    NativeFrameworkResources>(error_buffer, error_buffer_size,
                                              std::string(
                                                      "failed to load framework overlay idmap: ") +
                                                      idmap_paths[index]);
        }
        graph->owned_assets.push_back(Share(std::move(overlay)));
    }

    graph->assets.reserve(graph->owned_assets.size());
    for (const auto& asset : graph->owned_assets) {
        graph->assets.push_back(asset.get());
    }
    return new NativeFrameworkResources{std::move(graph)};
}

extern "C" NativeFrameworkResources* native_framework_assets_retain(
        const NativeFrameworkResources* assets) {
    if (assets == nullptr || assets->graph == nullptr) return nullptr;
    return new NativeFrameworkResources{assets->graph};
}

// ABI-INTEROP: NativeSetApkAssets
extern "C" size_t native_framework_assets_apk_count(const NativeFrameworkResources* assets) {
    return assets->graph->assets.size();
}
// ABI-INTEROP: NativeSetApkAssets
extern "C" const void* native_framework_assets_apk_at(
        const NativeFrameworkResources* assets, size_t index) {
    return assets->graph->assets[index];
}

// ABI-INTEROP: ApkAssets::Load
extern "C" void* native_framework_assets_alias_base(const void* assets) {
    const auto* framework = static_cast<const NativeFrameworkResources*>(assets);
    if (framework == nullptr || framework->graph == nullptr ||
        framework->graph->owned_assets.empty()) {
        return nullptr;
    }
    auto alias = ApkAssets::AliasSystemApk(framework->graph->owned_assets.front());
    return alias ? new NativeApkAssetsHandle(std::move(alias)) : nullptr;
}

extern "C" NativeSystemAssetManager* native_framework_assets_create_system_manager(
        const NativeFrameworkResources* assets, char* error_buffer, size_t error_buffer_size) {
    if (assets == nullptr || assets->graph == nullptr) {
        return FailPointer<NativeSystemAssetManager>(error_buffer, error_buffer_size,
                                                     "invalid system ApkAssets");
    }
    auto result = std::make_unique<NativeSystemAssetManager>();
    result->graph = assets->graph;
    if (!result->asset_manager.SetApkAssets(result->graph->assets, false)) {
        return FailPointer<NativeSystemAssetManager>(error_buffer, error_buffer_size,
                                                     "failed to configure system AssetManager2");
    }
    return result.release();
}

extern "C" void native_framework_assets_destroy_system_manager(NativeSystemAssetManager* manager) {
    delete manager;
}

extern "C" bool native_framework_assets_configure_system_manager(
        NativeSystemAssetManager* manager, const NativeResourcesConfiguration* configuration,
        char* error_buffer, size_t error_buffer_size) {
    if (manager == nullptr || configuration == nullptr) {
        Fail(error_buffer, error_buffer_size, "invalid system AssetManager configuration");
        return false;
    }
    return ApplyConfiguration(&manager->asset_manager, *configuration, error_buffer, error_buffer_size);
}

extern "C" bool native_framework_assets_with_system_manager(
        NativeSystemAssetManager* manager, bool (*callback)(void*, void*), void* context) {
    return manager != nullptr && callback != nullptr && callback(context, &manager->asset_manager);
}

extern "C" bool native_framework_assets_apply_to_manager(
        const NativeFrameworkResources* resources, void* asset_manager,
        char* error_buffer, size_t error_buffer_size) {
    if (resources == nullptr || resources->graph == nullptr || asset_manager == nullptr) {
        Fail(error_buffer, error_buffer_size, "invalid framework asset consumer");
        return false;
    }
    // The caller keeps resources alive until its synchronous AssetManager2 work finishes.
    return SetAssets(static_cast<AssetManager2*>(asset_manager), resources->graph->assets,
                     error_buffer, error_buffer_size);
}

static NativeFrameworkResources* ReadFrameworkConfig(
        const NativeFrameworkResources* resources,
        AssetManager2& asset_manager,
        NativeFrameworkResourcesCallback callback, void* context, char* error_buffer,
        size_t error_buffer_size) {
    if (resources == nullptr || resources->graph == nullptr || callback == nullptr) {
        return FailPointer<NativeFrameworkResources>(error_buffer, error_buffer_size, "invalid framework config reader");
    }
    auto graph = resources->graph;
    std::string module_metadata_package;
    bool force_system_packages_queryable = false;
    bool allow_3rd_party_app_on_internal = false;
    bool voice_capable = false;
    bool sms_capable = false;
    bool mobile_data_capable = false;
    bool use_round_icon = false;
    int32_t app_exit_info_history_list_size = 0;
    std::vector<std::string> force_queryable_packages;
    std::vector<std::string> cross_profile_apps;
    std::vector<std::string> vendor_cross_profile_apps;
    std::vector<std::string> sku_disabled_apks;
    std::vector<std::string> matching_skus;
    std::vector<std::string> integrity_rule_provider_packages;
    std::string services_extension_package;
    std::string default_text_classifier_package;
    std::string device_configurator_package;
    std::string device_provisioning_package;
    std::string default_app_prediction_service;
    std::string incident_report_approver_package;
    std::string override_component_ui_package;
    std::string retail_demo_package;
    std::string retail_demo_package_signature;
    std::string recents_component_name;
    std::string system_ui_service_component;
    std::string system_ambient_audio_intelligence;
    std::string system_ui_intelligence;
    std::string system_audio_intelligence;
    std::string system_notification_intelligence;
    std::string system_text_intelligence;
    std::string system_visual_intelligence;
    std::string default_assistant;
    std::string default_dialer;
    std::string default_sms;
    std::string custom_resolver_activity;
    if (!ReadNamedString(&asset_manager, "config_defaultModuleMetadataProvider",
                         &module_metadata_package)) {
        return FailPointer<
                NativeFrameworkResources>(error_buffer, error_buffer_size,
                                          "failed to resolve config_defaultModuleMetadataProvider");
    }
    if (!ReadNamedBoolean(&asset_manager, "config_forceSystemPackagesQueryable",
                          &force_system_packages_queryable)) {
        return FailPointer<
                NativeFrameworkResources>(error_buffer, error_buffer_size,
                                          "failed to resolve config_forceSystemPackagesQueryable");
    }
    if (!ReadNamedBoolean(&asset_manager, "config_allow3rdPartyAppOnInternal",
                          &allow_3rd_party_app_on_internal)) {
        return FailPointer<
                NativeFrameworkResources>(error_buffer, error_buffer_size,
                                          "failed to resolve config_allow3rdPartyAppOnInternal as "
                                          "a boolean");
    }
    if (!ReadNamedBoolean(&asset_manager, "config_voice_capable", &voice_capable) ||
        !ReadNamedBoolean(&asset_manager, "config_sms_capable", &sms_capable) ||
        !ReadNamedBoolean(&asset_manager, "config_mobile_data_capable", &mobile_data_capable)) {
        return FailPointer<NativeFrameworkResources>(error_buffer, error_buffer_size,
                                                     "failed to resolve TelephonyManager "
                                                     "capability resources as booleans");
    }
    if (!ReadNamedBoolean(&asset_manager, "config_useRoundIcon", &use_round_icon)) {
        return FailPointer<NativeFrameworkResources>(error_buffer, error_buffer_size,
                                                     "failed to resolve config_useRoundIcon");
    }
    if (!ReadNamedInteger(&asset_manager, "config_app_exit_info_history_list_size",
                          &app_exit_info_history_list_size)) {
        return FailPointer<
                NativeFrameworkResources>(error_buffer, error_buffer_size,
                                          "failed to resolve "
                                          "config_app_exit_info_history_list_size as an integer");
    }
    if (!ReadNamedStringArray(&asset_manager, "config_forceQueryablePackages",
                              &force_queryable_packages)) {
        return FailPointer<
                NativeFrameworkResources>(error_buffer, error_buffer_size,
                                          "failed to resolve config_forceQueryablePackages");
    }
    if (!ReadNamedStringArray(&asset_manager, "cross_profile_apps", &cross_profile_apps) ||
        !ReadNamedStringArray(&asset_manager, "vendor_cross_profile_apps",
                              &vendor_cross_profile_apps)) {
        return FailPointer<
                NativeFrameworkResources>(error_buffer, error_buffer_size,
                                          "failed to resolve CrossProfileApps package arrays");
    }
    if (!ReadNamedStringArray(&asset_manager, "config_disableApksUnlessMatchedSku_apk_list",
                              &sku_disabled_apks) ||
        !ReadNamedStringArray(&asset_manager, "config_disableApkUnlessMatchedSku_skus_list",
                              &matching_skus)) {
        return FailPointer<NativeFrameworkResources>(error_buffer, error_buffer_size,
                                                     "failed to resolve PackageManager SKU "
                                                     "application arrays");
    }
    if (!ReadNamedStringArray(&asset_manager, "config_integrityRuleProviderPackages",
                              &integrity_rule_provider_packages)) {
        return FailPointer<
                NativeFrameworkResources>(error_buffer, error_buffer_size,
                                          "failed to resolve config_integrityRuleProviderPackages");
    }
    if (!ReadNamedString(&asset_manager, "config_deviceProvisioningPackage",
                         &device_provisioning_package)) {
        return FailPointer<
                NativeFrameworkResources>(error_buffer, error_buffer_size,
                                          "failed to resolve config_deviceProvisioningPackage as a "
                                          "string");
    }
    if (!ReadNamedString(&asset_manager, "config_servicesExtensionPackage",
                         &services_extension_package) ||
        !ReadNamedString(&asset_manager, "config_defaultTextClassifierPackage",
                         &default_text_classifier_package) ||
        !ReadNamedString(&asset_manager, "config_deviceConfiguratorPackageName",
                         &device_configurator_package) ||
        !ReadNamedString(&asset_manager, "config_defaultAppPredictionService",
                         &default_app_prediction_service) ||
        !ReadNamedString(&asset_manager, "config_incidentReportApproverPackage",
                         &incident_report_approver_package) ||
        !ReadNamedString(&asset_manager, "config_overrideComponentUiPackage",
                         &override_component_ui_package) ||
        !ReadNamedString(&asset_manager, "config_retailDemoPackage", &retail_demo_package) ||
        !ReadNamedString(&asset_manager, "config_retailDemoPackageSignature",
                         &retail_demo_package_signature) ||
        !ReadNamedString(&asset_manager, "config_recentsComponentName", &recents_component_name) ||
        !ReadNamedString(&asset_manager, "config_systemUIServiceComponent",
                         &system_ui_service_component) ||
        !ReadNamedString(&asset_manager, "config_systemAmbientAudioIntelligence",
                         &system_ambient_audio_intelligence) ||
        !ReadNamedString(&asset_manager, "config_systemUiIntelligence", &system_ui_intelligence) ||
        !ReadNamedString(&asset_manager, "config_systemAudioIntelligence",
                         &system_audio_intelligence) ||
        !ReadNamedString(&asset_manager, "config_systemNotificationIntelligence",
                         &system_notification_intelligence) ||
        !ReadNamedString(&asset_manager, "config_systemTextIntelligence",
                         &system_text_intelligence) ||
        !ReadNamedString(&asset_manager, "config_systemVisualIntelligence",
                         &system_visual_intelligence) ||
        !ReadNamedString(&asset_manager, "config_defaultAssistant", &default_assistant) ||
        !ReadNamedString(&asset_manager, "config_defaultDialer", &default_dialer) ||
        !ReadNamedString(&asset_manager, "config_defaultSms", &default_sms) ||
        !ReadNamedString(&asset_manager, "config_customResolverActivity", &custom_resolver_activity)) {
        return FailPointer<
                NativeFrameworkResources>(error_buffer, error_buffer_size,
                                          "failed to resolve framework resource snapshot");
    }

    std::vector<const char*> package_pointers;
    package_pointers.reserve(force_queryable_packages.size());
    for (const std::string& package : force_queryable_packages) {
        package_pointers.push_back(package.c_str());
    }
    std::vector<const char*> cross_profile_app_pointers;
    cross_profile_app_pointers.reserve(cross_profile_apps.size());
    for (const std::string& package : cross_profile_apps) {
        cross_profile_app_pointers.push_back(package.c_str());
    }
    std::vector<const char*> vendor_cross_profile_app_pointers;
    vendor_cross_profile_app_pointers.reserve(vendor_cross_profile_apps.size());
    for (const std::string& package : vendor_cross_profile_apps) {
        vendor_cross_profile_app_pointers.push_back(package.c_str());
    }
    std::vector<const char*> sku_disabled_apk_pointers;
    sku_disabled_apk_pointers.reserve(sku_disabled_apks.size());
    for (const std::string& package : sku_disabled_apks) {
        sku_disabled_apk_pointers.push_back(package.c_str());
    }
    std::vector<const char*> matching_sku_pointers;
    matching_sku_pointers.reserve(matching_skus.size());
    for (const std::string& sku : matching_skus) {
        matching_sku_pointers.push_back(sku.c_str());
    }
    std::vector<const char*> integrity_provider_pointers;
    integrity_provider_pointers.reserve(integrity_rule_provider_packages.size());
    for (const std::string& package : integrity_rule_provider_packages) {
        integrity_provider_pointers.push_back(package.c_str());
    }
    if (!callback(context, module_metadata_package.c_str(), force_system_packages_queryable,
                  allow_3rd_party_app_on_internal, voice_capable, sms_capable, mobile_data_capable,
                  use_round_icon, app_exit_info_history_list_size, package_pointers.data(),
                  package_pointers.size(),
                  cross_profile_app_pointers.data(), cross_profile_app_pointers.size(),
                  vendor_cross_profile_app_pointers.data(),
                  vendor_cross_profile_app_pointers.size(), sku_disabled_apk_pointers.data(),
                  sku_disabled_apk_pointers.size(), matching_sku_pointers.data(),
                  matching_sku_pointers.size(), integrity_provider_pointers.data(),
                  integrity_provider_pointers.size(), services_extension_package.c_str(),
                  default_text_classifier_package.c_str(), device_configurator_package.c_str(),
                  device_provisioning_package.c_str(), default_app_prediction_service.c_str(),
                  incident_report_approver_package.c_str(), override_component_ui_package.c_str(),
                  retail_demo_package.c_str(),
                  retail_demo_package_signature.c_str(), recents_component_name.c_str(),
                  system_ui_service_component.c_str(), system_ambient_audio_intelligence.c_str(),
                  system_ui_intelligence.c_str(), system_audio_intelligence.c_str(),
                  system_notification_intelligence.c_str(), system_text_intelligence.c_str(),
                  system_visual_intelligence.c_str(), default_assistant.c_str(),
                  default_dialer.c_str(), default_sms.c_str(), custom_resolver_activity.c_str())) {
        return FailPointer<NativeFrameworkResources>(error_buffer, error_buffer_size,
                                                     "framework config callback rejected values");
    }
    return new NativeFrameworkResources{std::move(graph)};
}

extern "C" NativeFrameworkResources* native_framework_resources_read_config(
        const NativeFrameworkResources* resources, NativeFrameworkResourcesCallback callback,
        void* context, char* error_buffer, size_t error_buffer_size) {
    if (resources == nullptr || resources->graph == nullptr) {
        return FailPointer<NativeFrameworkResources>(error_buffer, error_buffer_size,
                                                     "invalid framework config reader");
    }
    AssetManager2 asset_manager;
    if (!SetAssets(&asset_manager, resources->graph->assets, error_buffer, error_buffer_size)) {
        return nullptr;
    }
    return ReadFrameworkConfig(resources, asset_manager, callback, context,
                               error_buffer, error_buffer_size);
}

extern "C" NativeFrameworkResources* native_framework_assets_read_system_config(
        NativeSystemAssetManager* manager, NativeFrameworkResourcesCallback callback,
        void* context, char* error_buffer, size_t error_buffer_size) {
    if (manager == nullptr) {
        return FailPointer<NativeFrameworkResources>(error_buffer, error_buffer_size,
                                                     "invalid system AssetManager reader");
    }
    const NativeFrameworkResources resources{manager->graph};
    return ReadFrameworkConfig(&resources, manager->asset_manager, callback, context,
                               error_buffer, error_buffer_size);
}

extern "C" void native_framework_resources_destroy(NativeFrameworkResources* resources) {
    delete resources;
}

extern "C" bool native_framework_resources_is_up_to_date(
        const NativeFrameworkResources* resources) {
    if (resources == nullptr || resources->graph == nullptr) {
        return false;
    }
    for (const ApkAssets* assets : resources->graph->assets) {
        if (assets == nullptr || !assets->IsUpToDate()) {
            return false;
        }
    }
    return true;
}

extern "C" NativePackageResources* native_package_resources_from_assets(
        const NativeFrameworkResources* framework, const void* const* assets, size_t count,
        char* error_buffer, size_t capacity) {
    if (framework == nullptr || framework->graph == nullptr || (count != 0 && assets == nullptr)) {
        return FailPointer<NativePackageResources>(error_buffer, capacity, "invalid AssetManager builder inputs");
    }
    auto graph = std::make_shared<PackageAssetGraph>();
    graph->framework = framework->graph;
    graph->assets = graph->framework->assets;
    for (size_t index = 0; index < count; ++index) {
        if (assets[index] == nullptr) {
            return FailPointer<NativePackageResources>(error_buffer, capacity, "null builder ApkAssets");
        }
        const auto& owner = *static_cast<const NativeApkAssetsHandle*>(assets[index]);
        graph->owned_package_assets.push_back(owner);
        graph->assets.push_back(owner.get());
    }
    auto result = std::make_unique<NativePackageResources>();
    result->graph = std::move(graph);
    // AssetManager.Builder calls nativeSetApkAssets(..., false), once, before configuration.
    if (!result->asset_manager.SetApkAssets(result->graph->assets, false)) {
        return FailPointer<NativePackageResources>(error_buffer, capacity, "failed to configure resource AssetManager2");
    }
    return result.release();
}

extern "C" bool native_package_resources_configure(NativePackageResources* resources,
        const NativeResourcesConfiguration* configuration, char* error_buffer, size_t capacity) {
    if (resources == nullptr || configuration == nullptr) {
        Fail(error_buffer, capacity, "invalid package configuration inputs");
        return false;
    }
    return ApplyConfiguration(&resources->asset_manager, *configuration, error_buffer, capacity);
}

extern "C" NativePackageResources* native_package_resources_reconfigure(
        const NativePackageResources* resources, const NativeResourcesConfiguration* configuration,
        char* error_buffer, size_t error_buffer_size) {
    if (resources == nullptr || resources->graph == nullptr || configuration == nullptr) {
        return FailPointer<
                NativePackageResources>(error_buffer, error_buffer_size,
                                        "invalid package resources reconfiguration arguments");
    }
    auto result = std::make_unique<NativePackageResources>();
    result->graph = resources->graph;
    if (!SetAssets(&result->asset_manager, result->graph->assets, error_buffer,
                   error_buffer_size) ||
        !ApplyConfiguration(&result->asset_manager, *configuration, error_buffer,
                            error_buffer_size)) {
        return nullptr;
    }
    return result.release();
}

extern "C" bool native_package_resources_is_up_to_date(const NativePackageResources* resources) {
    if (resources == nullptr || resources->graph == nullptr) {
        return false;
    }
    for (const ApkAssets* assets : resources->graph->assets) {
        if (assets == nullptr || !assets->IsUpToDate()) {
            return false;
        }
    }
    return true;
}

extern "C" void native_package_resources_destroy(NativePackageResources* resources) {
    delete resources;
}

extern "C" void* native_package_resources_borrow_manager(NativePackageResources* resources) {
    return resources == nullptr ? nullptr : &resources->asset_manager;
}

#pragma GCC visibility push(hidden)
// Theme resource names preserve the original JNI nullable UTF-16 result. The original
// Rust ResourcesImpl/Theme caller owns NotFound and catches it only at getTheme's boundary.
static void EmitThemeUtf8(const char* text, NativeThemeNameReceiver emit, void* context) {
    if (text == nullptr) {
        emit(context, nullptr, 0, false);
        return;
    }
    const android::String16 units(text);
    emit(context, reinterpret_cast<const uint16_t*>(units.string()), units.size(), true);
}

// API: M:android.content.res.Resources#getResourceName(int)
extern "C" void native_resource_theme_diagnostic_name(
        void* manager, uint32_t id, NativeThemeNameReceiver emit, void* context) {
    const auto name = static_cast<android::AssetManager2*>(manager)->GetResourceName(id);
    if (!name.has_value()) {
        emit(context, nullptr, 0, false);
        return;
    }
    const std::string text = android::ToFormattedResourceString(*name);
    EmitThemeUtf8(text.c_str(), emit, context);
}

namespace {
// Private implementation records of the *complete* API below, never independent getter
// exports or a caller-selected operation. Their borrowed address expires before each query
// returns through the original manager monitor callback.
struct ThemeStringQuery {
    enum class Part { Package, Type, Entry, Parent } part;
    uint32_t id;
    uint32_t parent = 0;
    std::u16string text;
    ThemeStringQuery(Part part, uint32_t id) : part(part), id(id) {}
};

static void AppendThemeUtf8(std::u16string& output, const char* text) {
    const android::String16 units(text);
    output.append(reinterpret_cast<const char16_t*>(units.string()), units.size());
}

static bool ReadThemeStringQuery(void* context, void* manager) {
    auto& query = *static_cast<ThemeStringQuery*>(context);
    auto* assets = static_cast<android::AssetManager2*>(manager);
    if (query.part == ThemeStringQuery::Part::Parent) {
        query.parent = assets->GetParentThemeResourceId(query.id).value_or(0);
        return true;
    }
    const auto name = assets->GetResourceName(query.id);
    if (!name.has_value()) return false;
    switch (query.part) {
        case ThemeStringQuery::Part::Package:
            if (name->package == nullptr) return false;
            AppendThemeUtf8(query.text, name->package);
            break;
        case ThemeStringQuery::Part::Type:
            if (name->type != nullptr) AppendThemeUtf8(query.text, name->type);
            else if (name->type16 != nullptr)
                query.text.append(reinterpret_cast<const char16_t*>(name->type16), name->type_len);
            else return false;
            break;
        case ThemeStringQuery::Part::Entry:
            if (name->entry != nullptr) AppendThemeUtf8(query.text, name->entry);
            else if (name->entry16 != nullptr)
                query.text.append(reinterpret_cast<const char16_t*>(name->entry16), name->entry_len);
            else return false;
            break;
        case ThemeStringQuery::Part::Parent: break;
    }
    return true;
}

static void AppendThemeArray(void* context, const uint16_t* text, size_t length, bool present) {
    auto& output = *static_cast<std::u16string*>(context);
    if (present) {
        if (length != 0) output.append(reinterpret_cast<const char16_t*>(text), length);
    } else output.append(u"null");
}
}  // namespace

// API: M:java.lang.Object#toString()
// Complete Resources.Theme override, Resources.java1970-1995. The parent query is private
// inside this whole API; no parent getter or generic command slot crosses an owner boundary.
extern "C" bool native_resource_theme_to_string(
        void* context, NativeThemeAppliedStyle applied_style, NativeThemeWithManager with_manager,
        NativeThemeAppendThemes append_themes, NativeThemeNameReceiver emit, void* output_context,
        uint32_t* missing_id, void** callback_failure) {
    *missing_id = 0;
    *callback_failure = nullptr;
    std::u16string output(u"{InheritanceMap=[");
    uint32_t id = applied_style(context);  // Original short Theme.mLock, no key snapshot here.
    size_t index = 0;
    while (static_cast<int32_t>(id) > 0) {
        if (index > 100) { output.append(u",..."); break; }
        if (index != 0) output.append(u", ");
        char hex[16];
        std::snprintf(hex, sizeof(hex), "id=0x%x", id);
        AppendThemeUtf8(output, hex);
        for (const auto part : {ThemeStringQuery::Part::Package, ThemeStringQuery::Part::Type,
                                ThemeStringQuery::Part::Entry}) {
            ThemeStringQuery query{part, id};
            bool present = false;
            struct Invocation { ThemeStringQuery* query; bool* present; } invocation{&query, &present};
            auto read = [](void* borrowed, void* manager) -> bool {
                auto& invocation = *static_cast<Invocation*>(borrowed);
                *invocation.present = ReadThemeStringQuery(invocation.query, manager);
                return true;  // Missing resource name is not a Native manager failure.
            };
            *callback_failure = with_manager(context, &invocation, read);
            if (*callback_failure != nullptr) return false;
            if (!present) { *missing_id = id; return false; }
            output.append(query.text);
            if (part == ThemeStringQuery::Part::Package) output.append(u":");
            else if (part == ThemeStringQuery::Part::Type) output.append(u"/");
        }
        ++index;
        ThemeStringQuery parent{ThemeStringQuery::Part::Parent, id};
        *callback_failure = with_manager(context, &parent, ReadThemeStringQuery);
        if (*callback_failure != nullptr) return false;
        id = parent.parent;
    }
    output.append(u"], Themes=");
    // Only now does getTheme acquire the original Theme.mLock and read live reverse ThemeKey
    // names. Rust preserves its NotFound-only index-hex fallback under that same monitor.
    *callback_failure = append_themes(context, AppendThemeArray, &output);
    if (*callback_failure != nullptr) return false;
    output.append(u"}");
    emit(output_context, reinterpret_cast<const uint16_t*>(output.data()), output.size(), true);
    return true;
}

// API: M:android.content.res.Resources.Theme#setTo(android.content.res.Resources.Theme)
extern "C" void native_resource_theme_set_to(
        void* destination_manager, void* destination_theme, void* source_manager,
        const void* source_theme) {
    auto* destination = static_cast<android::Theme*>(destination_theme);
    const auto* source = static_cast<const android::Theme*>(source_theme);
    // The exact source AssetManager lock is held first by the original Rust owner.
    CHECK(source->GetAssetManager() == static_cast<android::AssetManager2*>(source_manager));
    if (destination_manager != source_manager) {
        // Different manager: its exact lock is held second. Same manager is locked once.
        CHECK(destination->GetAssetManager() ==
              static_cast<android::AssetManager2*>(destination_manager));
    }
    // NativeThemeCopy ignores SetTo's expected result; do not invent an error protocol.
    (void)destination->SetTo(*source);
}
#pragma GCC visibility pop

static bool GetThemeAttributeValue(void* manager, void* theme, uint32_t attribute,
                                   bool resolve_references, NativeThemeAttributeFields* output) {
    auto* assets = static_cast<android::AssetManager2*>(manager);
    auto* original = static_cast<android::Theme*>(theme);
    CHECK(original->GetAssetManager() == assets);
    auto value = original->GetAttribute(attribute);
    if (!value.has_value()) return false;
    if (resolve_references && !assets->ResolveReference(*value).has_value()) return false;
    // NativeThemeGetAttributeValue/CopyValue does not read or flatten the String pool.
    const int32_t cookie = value->cookie == android::kInvalidCookie
            ? -1 : static_cast<int32_t>(value->cookie + 1);
    *output = NativeThemeAttributeFields{value->type, cookie, value->data, value->resid,
                                       value->flags, value->config.density};
    return true;
}

extern "C" void* native_resource_theme_create(
        void* manager, NativeResourceThemeSetTo* out_set_to,
        NativeThemeDiagnosticFacts* out_diagnostic,
        NativeThemeAttributeValue* out_attribute_value) {
    auto* theme = static_cast<android::AssetManager2*>(manager)->NewTheme().release();
    // Same-version caller supplies valid output storage. No Theme lease transfers via the slot.
    *out_set_to = theme == nullptr ? nullptr : native_resource_theme_set_to;
    *out_diagnostic = theme == nullptr ? NativeThemeDiagnosticFacts{} : NativeThemeDiagnosticFacts{
            native_resource_theme_to_string, native_resource_theme_diagnostic_name};
    *out_attribute_value = theme == nullptr ? nullptr : GetThemeAttributeValue;
    return theme;
}

extern "C" void native_resource_theme_destroy(void* theme) {
    delete static_cast<android::Theme*>(theme);
}

extern "C" uint32_t native_resource_theme_changing_configurations(void* theme) {
    return static_cast<android::Theme*>(theme)->GetChangingConfigurations();
}

extern "C" void native_resource_theme_apply(void* manager, void* theme, uint32_t style, bool force) {
    auto* value = static_cast<android::Theme*>(theme);
    CHECK(value->GetAssetManager() == static_cast<android::AssetManager2*>(manager));
    // API 34 NativeThemeApplyStyle explicitly ignores failure; CTS expects no exception.
    (void)value->ApplyStyle(style, force);
}

extern "C" void native_resource_theme_rebase(void* manager, void* theme,
        const uint32_t* styles, const uint8_t* force, size_t count) {
    static_cast<android::Theme*>(theme)->Rebase(static_cast<android::AssetManager2*>(manager),
                                               styles, force, count);
}

extern "C" NativeSystemTheme* native_system_theme_create(const NativePackageResources* resources,
                                                         const uint32_t* style_resource_ids,
                                                         const uint8_t* force, size_t style_count,
                                                         char* error_buffer,
                                                         size_t error_buffer_size) {
    if (resources == nullptr || resources->graph == nullptr ||
        (style_count > 0 && (style_resource_ids == nullptr || force == nullptr))) {
        return FailPointer<NativeSystemTheme>(error_buffer, error_buffer_size,
                                              "invalid system theme bridge arguments");
    }
    auto result = std::make_unique<NativeSystemTheme>();
    result->graph = resources->graph;
    if (!SetAssets(&result->asset_manager, result->graph->assets, error_buffer,
                   error_buffer_size)) {
        return nullptr;
    }
    result->asset_manager.SetConfiguration(resources->asset_manager.GetConfiguration());
    result->theme = result->asset_manager.NewTheme();
    if (result->theme == nullptr) {
        return FailPointer<NativeSystemTheme>(error_buffer, error_buffer_size,
                                              "failed to create AssetManager2 theme");
    }
    for (size_t index = 0; index < style_count; ++index) {
        if (style_resource_ids[index] == 0) {
            return FailPointer<NativeSystemTheme>(error_buffer, error_buffer_size,
                                                  "system theme contains a null style resource");
        }
        auto applied = result->theme->ApplyStyle(style_resource_ids[index], force[index] != 0);
        if (!applied.has_value()) {
            return FailPointer<NativeSystemTheme>(
                    error_buffer, error_buffer_size,
                    std::string("failed to apply system theme style 0x") + [&]() {
                        char id[9];
                        std::snprintf(id, sizeof(id), "%08x", style_resource_ids[index]);
                        return std::string(id);
                    }());
        }
    }
    return result.release();
}

extern "C" void native_system_theme_destroy(NativeSystemTheme* theme) {
    delete theme;
}

// ABI-INTEROP: NativeGetLocales
extern "C" void native_resource_manager_locales(const void* manager,
        void (*receive)(void*, const uint16_t*, size_t), void* output) {
    const auto* assets = static_cast<const android::AssetManager2*>(manager);
    const auto locales = assets->GetResourceLocales(false /*exclude_system*/,
            true /*merge_equivalent_languages*/);
    // Resource locale names are the mature engine's BCP-47 ASCII language tags.
    // String16 therefore has the same units as original NewStringUTF; iteration
    // remains the original std::set order, without a new Rust sort/filter/cache.
    for (const auto& locale : locales) {
        const android::String16 text(locale.c_str());
        receive(output, reinterpret_cast<const uint16_t*>(text.string()), text.size());
    }
}

extern "C" uint32_t native_resource_manager_named_identifier(
        const void* manager, const char* name, const char* type, const char* package) {
    const auto& assets = *static_cast<const AssetManager2*>(manager);
    auto id = assets.GetResourceId(name, type, package);
    return id.has_value() ? id.value() : 0;
}

extern "C" int32_t native_resource_manager_get_resource(
        const void* manager, uint32_t resource_id, uint16_t density_override,
        bool resolve_references, NativeResourceValueCallback callback, void* context,
        char* error_buffer, size_t error_buffer_size) {
    if (manager == nullptr || callback == nullptr) {
        Fail(error_buffer, error_buffer_size, "invalid resource lookup arguments");
        return 2;
    }
    const auto& assets = *static_cast<const AssetManager2*>(manager);
    auto value = assets.GetResource(resource_id, false, density_override);
    if (!value.has_value()) {
        Fail(error_buffer, error_buffer_size, "resource identifier was not found");
        return 1;
    }
    if (resolve_references &&
        !assets.ResolveReference(value.value()).has_value()) {
        Fail(error_buffer, error_buffer_size, "resource reference could not be resolved");
        return 1;
    }
    return ReportValue(assets, value.value(), callback, context, error_buffer,
                       error_buffer_size) ? 0 : 2;
}

// ABI-INTEROP: NativeGetResourceValue
extern "C" bool native_resource_manager_get_resource_fields(const void* manager,
        uint32_t id, uint16_t density, bool resolve,
        NativeResourceValueCallback receive, void* output) {
    const auto& assets = *static_cast<const AssetManager2*>(manager);
    auto value = assets.GetResource(id, false /*may_be_bag*/, density);
    if (!value.has_value()) return false;
    if (resolve && !assets.ResolveReference(value.value()).has_value()) return false;
    const auto& selected = value.value();
    // NativeGetResourceValue copies these fields and clears mString BEFORE
    // Java's StringBlock lookup. Never eagerly read/flatten the pool here.
    return receive(output, ToExternalCookie(selected.cookie), selected.type,
            selected.data, selected.resid, selected.flags, selected.config.density, nullptr);
}

extern "C" int32_t native_package_resources_get_resource(
        const NativePackageResources* resources, uint32_t resource_id, uint16_t density_override,
        bool resolve_references, NativeResourceValueCallback callback, void* context,
        char* error_buffer, size_t error_buffer_size) {
    return native_resource_manager_get_resource(resources ? &resources->asset_manager : nullptr,
            resource_id, density_override, resolve_references, callback, context,
            error_buffer, error_buffer_size);
}

extern "C" bool native_system_theme_resolve_attribute(const NativeSystemTheme* theme,
                                                      uint32_t attribute_id,
                                                      NativeResourceValueCallback callback,
                                                      void* context, char* error_buffer,
                                                      size_t error_buffer_size) {
    if (theme == nullptr || theme->theme == nullptr || callback == nullptr || attribute_id == 0) {
        Fail(error_buffer, error_buffer_size, "invalid theme attribute lookup arguments");
        return false;
    }
    auto value = theme->theme->GetAttribute(attribute_id);
    if (!value.has_value()) {
        Fail(error_buffer, error_buffer_size, "theme attribute was not found");
        return false;
    }
    if (!theme->asset_manager.ResolveReference(value.value()).has_value()) {
        Fail(error_buffer, error_buffer_size, "theme attribute reference could not be resolved");
        return false;
    }
    return ReportValue(theme->asset_manager, value.value(), callback, context, error_buffer,
                       error_buffer_size);
}

// Original AssetManager native open and fd-return language boundary. The Rust
// caller keeps the original AssetManager monitor across PFD/AFD construction.
// ABI-INTEROP: NativeOpenNonAssetFd, ReturnParcelFileDescriptor
extern "C" int32_t native_resource_manager_open_non_asset_fd(
        const void* manager, int32_t cookie, const char* path,
        int32_t* descriptor, int64_t* offset, int64_t* length) {
    if (manager == nullptr || path == nullptr || descriptor == nullptr ||
            offset == nullptr || length == nullptr) return -1;
    ATRACE_NAME(android::base::StringPrintf("AssetManager::OpenNonAssetFd(%s)", path).c_str());
    const auto* assets = static_cast<const AssetManager2*>(manager);
    std::unique_ptr<android::Asset> asset = cookie >= 0
            ? assets->OpenNonAsset(path, cookie, android::Asset::ACCESS_RANDOM)
            : assets->OpenNonAsset(path, android::Asset::ACCESS_RANDOM);
    if (!asset) return 1;
    off64_t start_offset, asset_length;
    int fd = asset->openFileDescriptor(&start_offset, &asset_length);
    asset.reset();
    if (fd < 0) return 2;
    *descriptor = fd;
    *offset = start_offset;
    *length = asset_length;
    return 0;
}

// ABI-INTEROP: NativeOpenNonAsset
extern "C" void* native_resource_manager_open_non_asset(
        const void* manager, int32_t cookie, const char* path) {
    if (manager == nullptr || path == nullptr) return nullptr;
    ATRACE_NAME(android::base::StringPrintf("AssetManager::OpenNonAsset(%s)", path).c_str());
    const auto* assets = static_cast<const AssetManager2*>(manager);
    auto asset = cookie >= 0 ? assets->OpenNonAsset(path, cookie, android::Asset::ACCESS_STREAMING)
                            : assets->OpenNonAsset(path, android::Asset::ACCESS_STREAMING);
    return asset.release();
}
// ABI-INTEROP: NativeAssetGetLength
extern "C" int64_t native_resource_manager_asset_length(const void* asset) {
    return static_cast<const android::Asset*>(asset)->getLength();
}
// ABI-INTEROP: NativeAssetGetRemainingLength
extern "C" int64_t native_resource_manager_asset_remaining_length(const void* asset) {
    return static_cast<const android::Asset*>(asset)->getRemainingLength();
}
// ABI-INTEROP: NativeAssetDestroy
extern "C" void native_resource_manager_asset_destroy(void* asset) {
    delete static_cast<android::Asset*>(asset);
}
// ABI-INTEROP: NativeAssetRead
extern "C" int64_t native_resource_manager_asset_read(void* asset, void* buffer, size_t length) {
    return static_cast<android::Asset*>(asset)->read(buffer, length);
}

extern "C" bool native_resource_manager_read_asset(const void* manager,
                                                    int32_t cookie, const char* path,
                                                    NativeAssetBytesCallback callback,
                                                    void* context, char* error_buffer,
                                                    size_t error_buffer_size) {
    if (manager == nullptr || cookie < 0 || path == nullptr || callback == nullptr) {
        Fail(error_buffer, error_buffer_size, "invalid resource asset read arguments");
        return false;
    }
    auto asset = static_cast<const AssetManager2*>(manager)->OpenNonAsset(path, cookie, android::Asset::ACCESS_BUFFER);
    if (asset == nullptr) {
        Fail(error_buffer, error_buffer_size,
             std::string("failed to open resource asset: ") + path);
        return false;
    }
    const auto buffer = asset->getIncFsBuffer(true);
    const size_t length = asset->getLength();
    if (!buffer.convert<uint8_t>().verify(length)) {
        Fail(error_buffer, error_buffer_size,
             "resource asset is not fully present in incremental storage");
        return false;
    }
    if (!callback(context, buffer.convert<uint8_t>().unsafe_ptr(), length)) {
        Fail(error_buffer, error_buffer_size, "resource asset callback rejected bytes");
        return false;
    }
    return true;
}

extern "C" bool native_resource_manager_get_string(const void* manager,
                                                    int32_t cookie, uint32_t string_index,
                                                    NativeStringCallback callback, void* context,
                                                    char* error_buffer, size_t error_buffer_size) {
    if (manager == nullptr || cookie < 0 || callback == nullptr) {
        Fail(error_buffer, error_buffer_size, "invalid resource string lookup arguments");
        return false;
    }
    const ResStringPool* pool = static_cast<const AssetManager2*>(manager)->GetStringPoolForCookie(cookie);
    if (pool == nullptr) {
        Fail(error_buffer, error_buffer_size, "resource string cookie has no string pool");
        return false;
    }
    auto string = pool->string8ObjectAt(string_index);
    if (!string.has_value()) {
        Fail(error_buffer, error_buffer_size, "resource string index is invalid");
        return false;
    }
    android::String8 storage(string->string(), string->length());
    if (!callback(context, storage.c_str())) {
        Fail(error_buffer, error_buffer_size, "resource string callback rejected value");
        return false;
    }
    return true;
}

extern "C" bool native_package_resources_read_asset(const NativePackageResources* resources,
        int32_t cookie, const char* path, NativeAssetBytesCallback callback, void* context,
        char* error_buffer, size_t error_buffer_size) {
    return native_resource_manager_read_asset(resources ? &resources->asset_manager : nullptr,
            cookie, path, callback, context, error_buffer, error_buffer_size);
}

extern "C" bool native_package_resources_get_string(const NativePackageResources* resources,
        int32_t cookie, uint32_t string_index, NativeStringCallback callback, void* context,
        char* error_buffer, size_t error_buffer_size) {
    return native_resource_manager_get_string(resources ? &resources->asset_manager : nullptr,
            cookie, string_index, callback, context, error_buffer, error_buffer_size);
}

extern "C" bool native_package_resources_get_config_icon_mask(
        const NativePackageResources* resources, NativeStringCallback callback, void* context,
        char* error_buffer, size_t error_buffer_size) {
    if (resources == nullptr || callback == nullptr) {
        Fail(error_buffer, error_buffer_size, "invalid config_icon_mask lookup arguments");
        return false;
    }
    std::string mask;
    if (!ReadNamedString(&resources->asset_manager, "config_icon_mask", &mask)) {
        Fail(error_buffer, error_buffer_size,
             "failed to resolve android:string/config_icon_mask as a string");
        return false;
    }
    if (mask.empty() || mask.find('\0') != std::string::npos) {
        Fail(error_buffer, error_buffer_size,
             "android:string/config_icon_mask is empty or contains NUL");
        return false;
    }
    if (!callback(context, mask.c_str())) {
        Fail(error_buffer, error_buffer_size, "config_icon_mask callback rejected value");
        return false;
    }
    return true;
}

extern "C" bool native_resource_manager_resource_name(const void* manager, uint32_t id,
        NativeStringCallback callback, void* context, char* error_buffer, size_t error_buffer_size) {
    if (manager == nullptr || callback == nullptr) {
        Fail(error_buffer, error_buffer_size, "invalid resource name arguments");
        return false;
    }
    auto name = static_cast<const AssetManager2*>(manager)->GetResourceName(id);
    if (!name.has_value()) {
        Fail(error_buffer, error_buffer_size, "resource name not found");
        return false;
    }
    const std::string formatted = android::ToFormattedResourceString(name.value());
    if (!callback(context, formatted.c_str())) {
        Fail(error_buffer, error_buffer_size, "resource name callback rejected value");
        return false;
    }
    return true;
}

static NativeCompiledXml* NewXmlParser(std::shared_ptr<const XmlBlockData> block,
                                      uint32_t source_resource_id) {
    auto result = std::make_unique<NativeCompiledXml>();
    result->block = std::move(block);
    result->parser = std::make_unique<ResXMLParser>(*result->block->tree);
    result->parser->setSourceResourceId(source_resource_id);
    result->parser->restart();
    return result.release();
}

// ABI-INTEROP: android_content_XmlBlock_nativeCreate
// The byte-array and actual asset paths use the same mature copied-tree owner.
// Failed setTo retires the partially constructed tree, including its buffer.
static std::shared_ptr<XmlBlockData> CopyXmlBlock(const void* data, size_t length,
        std::shared_ptr<const android::DynamicRefTable> dynamic_refs = nullptr) {
    auto result = std::make_shared<XmlBlockData>();
    result->tree = std::make_unique<android::ResXMLTree>(std::move(dynamic_refs));
    if (result->tree->setTo(data, length, true) != android::NO_ERROR) return nullptr;
#if defined(__ANDROID__)
    result->strings.reset(native_xml_block_string_block_create(
            const_cast<android::ResStringPool*>(&result->tree->getStrings())));
#endif
    return result;
}

// ABI-INTEROP: android_content_XmlBlock_nativeCreate
extern "C" NativeXmlBlock* native_xml_block_create(const uint8_t* data, size_t length) {
    auto block = CopyXmlBlock(data, length);
    return block == nullptr ? nullptr : new NativeXmlBlock{std::move(block)};
}

static NativeCompiledXml* OpenApkXml(std::unique_ptr<ApkAssets> apk, const char* xml_path,
                                    char* error_buffer, size_t error_buffer_size) {
    if (apk == nullptr) {
        return FailPointer<NativeCompiledXml>(error_buffer, error_buffer_size,
                                              "failed to load XML source APK");
    }
    auto asset = apk->GetAssetsProvider()->Open(xml_path, android::Asset::ACCESS_RANDOM);
    if (asset == nullptr) {
        return FailPointer<NativeCompiledXml>(error_buffer, error_buffer_size,
                                              "APK XML file not found");
    }
    const auto buffer = asset->getIncFsBuffer(true);
    const size_t length = asset->getLength();
    if (!buffer.convert<uint8_t>().verify(length)) {
        return FailPointer<NativeCompiledXml>(error_buffer, error_buffer_size,
                                              "APK XML file is not fully present in incremental storage");
    }
    // Matches ApkAssets.NativeOpenXml: references have no AssetManager context at this boundary.
    auto result = CopyXmlBlock(buffer.unsafe_ptr(), length);
    if (result == nullptr) {
        return FailPointer<NativeCompiledXml>(error_buffer, error_buffer_size,
                                              "corrupt APK XML binary file");
    }
    result->apk_assets = std::move(apk);
    // setTo(copyData=true) makes the tree independent of both temporary asset allocations.
    return NewXmlParser(std::move(result), 0);
}

extern "C" NativeCompiledXml* native_apk_assets_open_compiled_xml(
        const char* apk_path, const char* xml_path, bool* apk_loaded,
        char* error_buffer, size_t error_buffer_size) {
    if (apk_loaded != nullptr) *apk_loaded = false;
    if (apk_path == nullptr || xml_path == nullptr || apk_loaded == nullptr) {
        return FailPointer<NativeCompiledXml>(error_buffer, error_buffer_size,
                                              "invalid ApkAssets XML arguments");
    }
    auto apk = ApkAssets::Load(apk_path);
    *apk_loaded = apk != nullptr;
    return OpenApkXml(std::move(apk), xml_path, error_buffer, error_buffer_size);
}

extern "C" NativeCompiledXml* native_apk_assets_open_compiled_xml_fd(
        int fd, const char* debug_name, const char* xml_path, bool* apk_loaded,
        char* error_buffer, size_t error_buffer_size) {
    if (apk_loaded != nullptr) *apk_loaded = false;
    if (fd < 0 || debug_name == nullptr || xml_path == nullptr || apk_loaded == nullptr) {
        return FailPointer<NativeCompiledXml>(error_buffer, error_buffer_size,
                                              "invalid ApkAssets XML descriptor arguments");
    }
    android::base::unique_fd owned_fd(fcntl(fd, F_DUPFD_CLOEXEC, 0));
    if (!owned_fd.ok()) {
        return FailPointer<NativeCompiledXml>(error_buffer, error_buffer_size,
                                              "failed to duplicate APK descriptor");
    }
    auto apk = ApkAssets::LoadFromFd(std::move(owned_fd), debug_name);
    *apk_loaded = apk != nullptr;
    return OpenApkXml(std::move(apk), xml_path, error_buffer, error_buffer_size);
}

static std::shared_ptr<XmlBlockData> OpenResourceXmlBlock(
        const AssetManager2* manager, int32_t cookie, const char* path,
        char* error_buffer, size_t error_buffer_size, int32_t* failure_kind = nullptr) {
    if (failure_kind != nullptr) *failure_kind = 0;
    if (manager == nullptr || cookie < 0 || path == nullptr) {
        Fail(error_buffer, error_buffer_size, "invalid compiled XML arguments");
        return nullptr;
    }
    auto asset = manager->OpenNonAsset(path, cookie, android::Asset::ACCESS_RANDOM);
    if (asset == nullptr) {
        if (failure_kind != nullptr) *failure_kind = 1;
        Fail(error_buffer, error_buffer_size, std::string("failed to open compiled resource XML: ") + path);
        return nullptr;
    }
    const auto buffer = asset->getIncFsBuffer(true);
    const size_t length = asset->getLength();
    if (!buffer.convert<uint8_t>().verify(length)) {
        if (failure_kind != nullptr) *failure_kind = 2;
        Fail(error_buffer, error_buffer_size, "compiled resource XML is not fully present in incremental storage");
        return nullptr;
    }
    auto result = CopyXmlBlock(buffer.unsafe_ptr(), length,
            manager->GetDynamicRefTableForCookie(cookie));
    if (result == nullptr) {
        if (failure_kind != nullptr) *failure_kind = 3;
        Fail(error_buffer, error_buffer_size, "compiled resource XML is corrupt");
        return nullptr;
    }
    return result;
}

// ABI-INTEROP: android_content_XmlBlock_nativeGetStringBlock
extern "C" const void* native_compiled_xml_string_block(const NativeCompiledXml* parser) {
#if defined(__ANDROID__)
    return parser->block->strings.get();
#else
    // Host metadata tooling does not construct Android's StringBlock/Spanned.
    (void)parser;
    return nullptr;
#endif
}

extern "C" NativeXmlBlock* native_package_resources_open_xml_block(
        const NativePackageResources* resources, int32_t cookie, const char* path,
        char* error_buffer, size_t error_buffer_size, int32_t* failure_kind) {
    auto data = OpenResourceXmlBlock(resources ? &resources->asset_manager : nullptr, cookie, path,
                                     error_buffer, error_buffer_size, failure_kind);
    if (data == nullptr) return nullptr;
    data->graph = resources->graph;
    return new NativeXmlBlock{std::move(data)};
}

extern "C" NativeXmlBlock* native_resource_manager_open_system_xml_block(
        const void* manager, const NativeFrameworkResources* framework,
        int32_t cookie, const char* path,
        char* error_buffer, size_t error_buffer_size, int32_t* failure_kind) {
    if (failure_kind != nullptr) *failure_kind = 0;
    if (framework == nullptr || framework->graph == nullptr) {
        return FailPointer<NativeXmlBlock>(error_buffer, error_buffer_size,
                                              "invalid system resource XML graph");
    }
    auto data = OpenResourceXmlBlock(static_cast<const AssetManager2*>(manager), cookie, path,
                                     error_buffer, error_buffer_size, failure_kind);
    if (data == nullptr) return nullptr;
    data->system_graph = framework->graph;
    return new NativeXmlBlock{std::move(data)};
}

extern "C" NativeCompiledXml* native_xml_block_new_parser(const NativeXmlBlock* block,
        uint32_t source_resource_id, char* error_buffer, size_t error_buffer_size) {
    if (block == nullptr || block->data == nullptr) {
        return FailPointer<NativeCompiledXml>(error_buffer, error_buffer_size, "invalid XML block");
    }
    return NewXmlParser(block->data, source_resource_id);
}

// ABI-INTEROP: android_content_XmlBlock_nativeGetStringBlock
// Parser.mBlock is a distinct real ownership obligation from its parse state.
// Its pool must also survive explicit close and StringBlock callback reentrancy.
extern "C" NativeXmlBlock* native_compiled_xml_acquire_block(const NativeCompiledXml* parser) {
    return new NativeXmlBlock{parser->block};
}

extern "C" void native_xml_block_destroy(NativeXmlBlock* block) {
    delete block;
}

extern "C" void native_compiled_xml_destroy(NativeCompiledXml* xml) {
    delete xml;
}

// API: M:android.content.res.Resources#getAttributeSetSourceResId(android.util.AttributeSet)
extern "C" uint32_t native_compiled_xml_source_resource_id(const NativeCompiledXml* xml) {
    // Original nativeGetSourceResId returns ID_NULL for a null parse state, not an NPE.
    return xml == nullptr || xml->parser == nullptr ? 0 : xml->parser->getSourceResourceId();
}

// ABI-INTEROP: android_content_XmlBlock_nativeGetLineNumber
extern "C" int32_t native_compiled_xml_line_number(const NativeCompiledXml* xml) {
    return xml == nullptr || xml->parser == nullptr ? android::UNEXPECTED_NULL
            : static_cast<int32_t>(xml->parser->getLineNumber());
}

// API: M:android.util.AttributeSet#getPositionDescription()
extern "C" bool native_compiled_xml_position_description(const NativeCompiledXml* xml,
        void* context, void (*receive)(void*, const uint16_t*, size_t)) {
    const int32_t line = native_compiled_xml_line_number(xml);
    // XmlBlock.Parser.getLineNumber checks the JNI ERROR_NULL_DOCUMENT value before
    // concatenation. A live parser's ordinary no-current-node line (-1) is not that value.
    if (line == android::UNEXPECTED_NULL) return false;
    const std::string text = "Binary XML file line #" + std::to_string(line);
    const std::u16string result(text.begin(), text.end());
    receive(context, reinterpret_cast<const uint16_t*>(result.data()), result.size());
    return true;
}

extern "C" int32_t native_compiled_xml_next(NativeCompiledXml* xml, NativeXmlEventCallback callback,
                                         void* context, char* error_buffer,
                                         size_t error_buffer_size) {
    if (xml == nullptr || xml->parser == nullptr || callback == nullptr) {
        Fail(error_buffer, error_buffer_size, "invalid compiled XML cursor arguments");
        return false;
    }
    const ResXMLParser::event_code_t event = xml->parser->next();
    if (event == ResXMLParser::BAD_DOCUMENT) {
        Fail(error_buffer, error_buffer_size, "Corrupt XML binary file");
        return -1;
    }

    const auto& pool = xml->block->tree->getStrings();
    android::String8 namespace_storage, name_storage, text_storage;
    const char* namespace_uri = nullptr;
    const char* name = nullptr;
    const char* text = nullptr;
    if (event == ResXMLParser::START_TAG || event == ResXMLParser::END_TAG) {
        namespace_uri = ReadXmlString(pool, xml->parser->getElementNamespaceID(), namespace_storage);
        name = ReadXmlString(pool, xml->parser->getElementNameID(), name_storage);
    } else if (event == ResXMLParser::TEXT) {
        text = ReadXmlString(pool, xml->parser->getTextID(), text_storage);
    }
    if (!callback(context, event, xml->parser->getLineNumber(), namespace_uri ? namespace_uri : "",
                  name ? name : "", text ? text : "")) {
        Fail(error_buffer, error_buffer_size, "compiled XML event callback rejected event");
        return false;
    }
    return true;
}

extern "C" bool native_compiled_xml_visit_attributes(const NativeCompiledXml* xml,
                                                     NativeXmlAttributeCallback callback,
                                                     void* context, char* error_buffer,
                                                     size_t error_buffer_size) {
    if (xml == nullptr || xml->parser == nullptr || callback == nullptr ||
        xml->parser->getEventType() != ResXMLParser::START_TAG) {
        Fail(error_buffer, error_buffer_size,
             "compiled XML attributes require a current start tag");
        return false;
    }
    const auto& pool = xml->block->tree->getStrings();
    for (size_t index = 0; index < xml->parser->getAttributeCount(); ++index) {
        android::String8 namespace_storage, name_storage, raw_storage;
        const char* namespace_uri = ReadXmlString(
                pool, xml->parser->getAttributeNamespaceID(index), namespace_storage);
        const char* name = ReadXmlString(pool, xml->parser->getAttributeNameID(index), name_storage);
        android::Res_value value{};
        if (xml->parser->getAttributeValue(index, &value) < 0) {
            Fail(error_buffer, error_buffer_size, "compiled XML attribute value is invalid");
            return false;
        }
        if (xml->block->graph == nullptr && xml->block->system_graph == nullptr) {
            // ApkAssets.openXml uses XmlBlock's separate type/data accessors. In particular,
            // TYPE_DYNAMIC_REFERENCE is exposed as TYPE_REFERENCE even without a ref table.
            // Keep resource-generation consumers on their existing resolved-value path.
            value.dataType = xml->parser->getAttributeDataType(index);
            value.data = xml->parser->getAttributeData(index);
        }
        android::String8 string_value;
        const char* string_pointer = nullptr;
        // XmlBlock.getAttributeValue checks rawValue before typed-value coercion, for every type.
        const char* raw_pointer = ReadXmlString(
                pool, xml->parser->getAttributeValueStringID(index), raw_storage);
        if (value.dataType == Res_value::TYPE_STRING) {
            // TypedArray.loadStringValueAt uses the typed data index in the XmlBlock pool,
            // not rawValue. Keep both separately even when aapt did not preserve rawValue.
            auto string = pool.string8ObjectAt(value.data);
            if (!string.has_value()) {
                Fail(error_buffer, error_buffer_size, "compiled XML string index is invalid");
                return false;
            }
            string_value.setTo(string->string(), string->length());
            string_pointer = string_value.c_str();
        }
        if (!callback(context, xml->parser->getAttributeNameResID(index), namespace_uri,
                      name ? name : "", value.dataType, value.data, string_pointer, raw_pointer)) {
            Fail(error_buffer, error_buffer_size,
                 "compiled XML attribute callback rejected attribute");
            return false;
        }
    }
    return true;
}

// ABI-INTEROP: android_content_XmlBlock_nativeGetAttributeIndex
extern "C" int32_t native_compiled_xml_attribute_index(const NativeCompiledXml* xml,
        const char16_t* ns, size_t ns_length, const char16_t* name, size_t name_length) {
    return static_cast<int32_t>(xml->parser->indexOfAttribute(ns, ns_length, name, name_length));
}
// ABI-INTEROP: android_content_XmlBlock_nativeGetAttributeCount
extern "C" int32_t native_compiled_xml_attribute_count(const NativeCompiledXml* xml) {
    return static_cast<int32_t>(xml->parser->getAttributeCount());
}
// ABI-INTEROP: android_content_XmlBlock_nativeGetAttributeNamespace
extern "C" int32_t native_compiled_xml_attribute_namespace(const NativeCompiledXml* xml, int32_t index) {
    return static_cast<int32_t>(xml->parser->getAttributeNamespaceID(index));
}
// ABI-INTEROP: android_content_XmlBlock_nativeGetAttributeName
extern "C" int32_t native_compiled_xml_attribute_name(const NativeCompiledXml* xml, int32_t index) {
    return static_cast<int32_t>(xml->parser->getAttributeNameID(index));
}
// ABI-INTEROP: android_content_XmlBlock_nativeGetAttributeResource
extern "C" int32_t native_compiled_xml_attribute_resource(const NativeCompiledXml* xml, int32_t index) {
    return static_cast<int32_t>(xml->parser->getAttributeNameResID(index));
}
// ABI-INTEROP: android_content_XmlBlock_nativeGetIdAttribute
extern "C" int32_t native_compiled_xml_id_attribute(const NativeCompiledXml* xml) {
    const ssize_t index = xml->parser->indexOfID();
    return index >= 0 ? static_cast<int32_t>(xml->parser->getAttributeValueStringID(index)) : -1;
}
// ABI-INTEROP: android_content_XmlBlock_nativeGetClassAttribute
extern "C" int32_t native_compiled_xml_class_attribute(const NativeCompiledXml* xml) {
    const ssize_t index = xml->parser->indexOfClass();
    return index >= 0 ? static_cast<int32_t>(xml->parser->getAttributeValueStringID(index)) : -1;
}
// ABI-INTEROP: android_content_XmlBlock_nativeGetStyleAttribute
extern "C" int32_t native_compiled_xml_style_attribute(const NativeCompiledXml* xml) {
    const ssize_t index = xml->parser->indexOfStyle();
    Res_value value;
    if (index < 0 || xml->parser->getAttributeValue(index, &value) < 0) return 0;
    return value.dataType == Res_value::TYPE_REFERENCE || value.dataType == Res_value::TYPE_ATTRIBUTE
            ? static_cast<int32_t>(value.data) : 0;
}
// ABI-INTEROP: android_content_XmlBlock_nativeGetAttributeStringValue
extern "C" int32_t native_compiled_xml_attribute_string_value(const NativeCompiledXml* xml,
        int32_t index) {
    return xml->parser->getAttributeValueStringID(index);
}
// ABI-INTEROP: android_content_XmlBlock_nativeGetAttributeDataType
extern "C" int32_t native_compiled_xml_attribute_data_type(const NativeCompiledXml* xml,
        int32_t index) {
    return xml->parser->getAttributeDataType(index);
}
// ABI-INTEROP: android_content_XmlBlock_nativeGetAttributeData
extern "C" int32_t native_compiled_xml_attribute_data(const NativeCompiledXml* xml, int32_t index) {
    return xml->parser->getAttributeData(index);
}

extern "C" bool native_compiled_xml_pooled_string(const NativeCompiledXml* xml,
        uint32_t string_index, NativeStringCallback callback, void* context,
        char* error_buffer, size_t error_buffer_size) {
    if (xml == nullptr || xml->block == nullptr || xml->block->tree == nullptr ||
        xml->parser == nullptr || callback == nullptr ||
        xml->parser->getEventType() != ResXMLParser::START_TAG) {
        Fail(error_buffer, error_buffer_size,
             "compiled XML pooled string requires a current start tag");
        return false;
    }
    auto string = xml->block->tree->getStrings().string8ObjectAt(string_index);
    if (!string.has_value()) {
        Fail(error_buffer, error_buffer_size, "compiled XML string index is invalid");
        return false;
    }
    android::String8 storage(string->string(), string->length());
    if (!callback(context, storage.c_str())) {
        Fail(error_buffer, error_buffer_size, "compiled XML string callback rejected value");
        return false;
    }
    return true;
}

static void CopyStyledValues(const std::vector<uint32_t>& values,
                              NativeStyledResourceValue* output_values) {
    for (size_t index = 0; index < values.size() / android::STYLE_NUM_ENTRIES; ++index) {
        const uint32_t* value = values.data() + index * android::STYLE_NUM_ENTRIES;
        NativeStyledResourceValue& output = output_values[index];
        output.data_type = value[android::STYLE_TYPE];
        output.data = value[android::STYLE_DATA];
        const int32_t java_cookie = static_cast<int32_t>(value[android::STYLE_ASSET_COOKIE]);
        output.cookie = static_cast<uint32_t>(java_cookie > 0 ? java_cookie - 1 : -1);
        output.resource_id = value[android::STYLE_RESOURCE_ID];
        output.changing_configurations = value[android::STYLE_CHANGING_CONFIGURATIONS];
        output.density = value[android::STYLE_DENSITY];
        output.source_resource_id = value[android::STYLE_SOURCE_RESOURCE_ID];
    }
}

// Original ThemeImpl.obtainStyledAttributes(null) / resolveAttributes share this existing
// internal entry. Borrowed base values select mature ResolveAttrs; null keeps ApplyStyle.
// The Rust owner holds the same Theme and AssetManager's original locks throughout.
extern "C" bool native_resource_theme_apply_style_null(
        void* theme, uint32_t def_style_attribute, uint32_t def_style_resource,
        const uint32_t* base_values, size_t base_value_count,
        const uint32_t* requested_attributes, size_t requested_attribute_count,
        NativeStyledResourceValue* output_values, char* error_buffer, size_t error_buffer_size) {
    if (theme == nullptr || (base_values == nullptr && base_value_count != 0) ||
        (base_values != nullptr && base_value_count != requested_attribute_count) ||
        (requested_attribute_count > 0 &&
            (requested_attributes == nullptr || output_values == nullptr)) ||
        requested_attribute_count > std::numeric_limits<size_t>::max() / android::STYLE_NUM_ENTRIES) {
        Fail(error_buffer, error_buffer_size, "invalid themed attribute arguments");
        return false;
    }
    if (requested_attribute_count == 0) return true;
    std::vector<uint32_t> values(requested_attribute_count * android::STYLE_NUM_ENTRIES);
    std::vector<uint32_t> indices(requested_attribute_count + 1);
    auto applied = base_values == nullptr
            ? android::ApplyStyle(static_cast<android::Theme*>(theme), nullptr,
                                       def_style_attribute, def_style_resource,
                                       requested_attributes, requested_attribute_count,
                                       values.data(), indices.data())
            : android::ResolveAttrs(static_cast<android::Theme*>(theme),
                                    def_style_attribute, def_style_resource,
                                    const_cast<uint32_t*>(base_values), base_value_count,
                                    const_cast<uint32_t*>(requested_attributes),
                                    requested_attribute_count,
                                    values.data(), indices.data());
    if (!applied.has_value()) {
        Fail(error_buffer, error_buffer_size, "failed to resolve themed attributes");
        return false;
    }
    CopyStyledValues(values, output_values);
    return true;
}

// ResourcesImpl.ThemeImpl.obtainStyledAttributes(AttributeSet): the parser is the same live
// XmlBlock.Parser positioned by the consumer, and the Theme is the Context's retained Theme.
extern "C" bool native_resource_theme_apply_style_xml(
        void* theme, NativeCompiledXml* xml, uint32_t def_style_attribute,
        uint32_t def_style_resource, const uint32_t* requested_attributes,
        size_t requested_attribute_count, NativeStyledResourceValue* output_values,
        char* error_buffer, size_t error_buffer_size) {
    if (theme == nullptr || xml == nullptr || xml->parser == nullptr ||
        xml->parser->getEventType() != ResXMLParser::START_TAG ||
        (requested_attribute_count > 0 &&
         (requested_attributes == nullptr || output_values == nullptr)) ||
        requested_attribute_count > std::numeric_limits<size_t>::max() / android::STYLE_NUM_ENTRIES) {
        Fail(error_buffer, error_buffer_size, "invalid themed XML attribute arguments");
        return false;
    }
    if (requested_attribute_count == 0) return true;
    std::vector<uint32_t> values(requested_attribute_count * android::STYLE_NUM_ENTRIES);
    std::vector<uint32_t> indices(requested_attribute_count + 1);
    auto applied = android::ApplyStyle(static_cast<android::Theme*>(theme), xml->parser.get(),
                                       def_style_attribute, def_style_resource,
                                       requested_attributes, requested_attribute_count,
                                       values.data(), indices.data());
    if (!applied.has_value()) {
        Fail(error_buffer, error_buffer_size, "failed to resolve themed XML attributes");
        return false;
    }
    CopyStyledValues(values, output_values);
    return true;
}

extern "C" bool native_resource_manager_retrieve_attributes(
        void* manager, NativeCompiledXml* xml, const uint32_t* requested_attributes,
        size_t requested_attribute_count, NativeStyledResourceValue* output_values,
        char* error_buffer, size_t error_buffer_size) {
    if (manager == nullptr || xml == nullptr || xml->parser == nullptr ||
        (requested_attribute_count > 0 && (!requested_attributes || !output_values)) ||
        requested_attribute_count > std::numeric_limits<size_t>::max() / android::STYLE_NUM_ENTRIES) {
        Fail(error_buffer, error_buffer_size, "invalid unthemed XML attribute arguments");
        return false;
    }
    if (requested_attribute_count == 0) return true;
    std::vector<uint32_t> values(requested_attribute_count * android::STYLE_NUM_ENTRIES);
    std::vector<uint32_t> indices(requested_attribute_count + 1);
    // Original Resources.obtainAttributes path; no Theme or synthetic empty Theme is created.
    std::vector<uint32_t> attributes(requested_attributes, requested_attributes + requested_attribute_count);
    auto result = android::RetrieveAttributes(static_cast<AssetManager2*>(manager),
            xml->parser.get(), attributes.data(), requested_attribute_count,
            values.data(), indices.data());
    if (!result.has_value()) {
        Fail(error_buffer, error_buffer_size, "failed to retrieve unthemed XML attributes");
        return false;
    }
    CopyStyledValues(values, output_values);
    return true;
}

extern "C" bool native_package_resources_retrieve_attributes(NativePackageResources* resources,
        NativeCompiledXml* xml, const uint32_t* attributes, size_t count,
        NativeStyledResourceValue* output, char* error, size_t capacity) {
    return native_resource_manager_retrieve_attributes(resources ? &resources->asset_manager : nullptr,
            xml, attributes, count, output, error, capacity);
}

// Original getResourceArraySize/read are separate AssetManager calls. The ID-only projection
// does not read strings: Zygote's TypedArray consumer only invokes getResourceId(index, 0).
extern "C" int32_t native_resource_manager_array_size(const void* manager, uint32_t resource_id) {
    if (manager == nullptr) return -1;
    const auto bag = static_cast<const AssetManager2*>(manager)->GetBag(resource_id);
    return bag.has_value() ? static_cast<int32_t>((*bag)->entry_count) : -1;
}

// AssetManager.getResourceArray's raw slots. Do not materialize unselected strings: obtain
// and getBoolean/getResourceId must not perform TypedArray.getString's later pool lookup.
extern "C" int32_t native_resource_manager_array_raw(const void* manager, uint32_t id,
        void (*append)(void*, const uint32_t*), void* context) {
    const auto& assets = *static_cast<const AssetManager2*>(manager);
    const auto result = assets.GetBag(id);
    if (!result.has_value()) return -1;
    const auto* bag = *result;
    for (size_t i = 0; i < bag->entry_count; ++i) {
        AssetManager2::SelectedValue value(bag, bag->entries[i]);
        if (!assets.ResolveReference(value).has_value()) return -1;
        if (value.type == Res_value::TYPE_REFERENCE && value.data == 0) {
            value.type = Res_value::TYPE_NULL;
            value.data = Res_value::DATA_NULL_UNDEFINED;
        }
        // Internal cookie stays native (zero based), paired with get_string below.
        const uint32_t row[] = {value.type, value.data, static_cast<uint32_t>(value.cookie),
                value.resid, value.flags, value.config.density, 0};
        append(context, row);
    }
    return static_cast<int32_t>(bag->entry_count);
}

// AssetManager.getResourceIntArray: non-integral entries stay zero, failed references return
// null for the WHOLE array. Do not reuse the string-materializing TypedArray projection.
extern "C" bool native_resource_manager_int_array(const void* manager, uint32_t resource_id,
        void (*append)(void*, int32_t), void* context) {
    const auto& assets = *static_cast<const AssetManager2*>(manager);
    const auto result = assets.GetBag(resource_id);
    if (!result.has_value()) return false;
    const auto* bag = *result;
    for (size_t i = 0; i < bag->entry_count; ++i) {
        AssetManager2::SelectedValue value(bag, bag->entries[i]);
        if (!assets.ResolveReference(value).has_value()) return false;
        append(context, value.type >= Res_value::TYPE_FIRST_INT && value.type <= Res_value::TYPE_LAST_INT
                ? static_cast<int32_t>(value.data) : 0);
    }
    return true;
}

extern "C" int32_t native_resource_manager_array_ids(const void* manager, uint32_t resource_id,
        void (*callback)(void*, uint32_t, int32_t, uint8_t, uint32_t), void* context) {
    if (manager == nullptr || callback == nullptr) return -1;
    const auto& assets = *static_cast<const AssetManager2*>(manager);
    const auto bag_result = assets.GetBag(resource_id);
    if (!bag_result.has_value()) return -1;
    const auto* bag = *bag_result;
    for (size_t index = 0; index < bag->entry_count; ++index) {
        AssetManager2::SelectedValue value(bag, bag->entries[index]);
        if (!assets.ResolveReference(value).has_value()) return -1;
        if (value.type == Res_value::TYPE_REFERENCE && value.data == 0) {
            value.type = Res_value::TYPE_NULL;
        }
        callback(context, value.type == Res_value::TYPE_NULL ? 0 : value.resid,
                 value.cookie, value.type, value.data);
    }
    return static_cast<int32_t>(bag->entry_count);
}

extern "C" bool native_resource_manager_get_array(const void* manager, uint32_t resource_id,
        NativeResourceValueCallback callback, void* context,
        char* error_buffer, size_t error_buffer_size) {
    if (manager == nullptr || callback == nullptr) {
        Fail(error_buffer, error_buffer_size, "invalid resource array arguments");
        return false;
    }
    const auto& assets = *static_cast<const AssetManager2*>(manager);
    auto bag_result = assets.GetBag(resource_id);
    if (!bag_result.has_value()) {
        Fail(error_buffer, error_buffer_size, "resource array was not found");
        return false;
    }
    const auto* bag = *bag_result;
    for (size_t index = 0; index < bag->entry_count; ++index) {
        AssetManager2::SelectedValue value(bag, bag->entries[index]);
        if (!assets.ResolveReference(value).has_value()) {
            Fail(error_buffer, error_buffer_size, "resource array reference could not be resolved");
            return false;
        }
        if (value.type == Res_value::TYPE_REFERENCE && value.data == 0) {
            value.type = Res_value::TYPE_NULL;
            value.data = Res_value::DATA_NULL_UNDEFINED;
        }
        if (!ReportValue(assets, value, callback, context, error_buffer, error_buffer_size)) return false;
    }
    return true;
}

extern "C" bool native_system_theme_apply_style_to_xml(
        NativeSystemTheme* theme, NativeCompiledXml* xml, uint32_t def_style_attribute,
        uint32_t def_style_resource, const uint32_t* requested_attributes,
        size_t requested_attribute_count, NativeStyledResourceValue* output_values,
        char* error_buffer, size_t error_buffer_size) {
    if (theme == nullptr || theme->theme == nullptr || xml == nullptr || xml->parser == nullptr ||
        (requested_attribute_count > 0 &&
         (requested_attributes == nullptr || output_values == nullptr)) ||
        xml->parser->getEventType() != ResXMLParser::START_TAG) {
        Fail(error_buffer, error_buffer_size, "invalid styled XML attribute arguments");
        return false;
    }
    if (requested_attribute_count == 0) {
        return true;
    }
    if (requested_attribute_count >
        std::numeric_limits<size_t>::max() / android::STYLE_NUM_ENTRIES) {
        Fail(error_buffer, error_buffer_size, "styled XML attribute request is too large");
        return false;
    }
    std::vector<uint32_t> values(requested_attribute_count * android::STYLE_NUM_ENTRIES);
    std::vector<uint32_t> indices(requested_attribute_count + 1);
    auto applied = android::ApplyStyle(theme->theme.get(), xml->parser.get(), def_style_attribute,
                                       def_style_resource, requested_attributes,
                                       requested_attribute_count, values.data(), indices.data());
    if (!applied.has_value()) {
        Fail(error_buffer, error_buffer_size, "failed to resolve styled XML attributes");
        return false;
    }
    CopyStyledValues(values, output_values);
    return true;
}
