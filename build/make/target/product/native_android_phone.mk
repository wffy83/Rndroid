#
# Copyright 2026 The Android Open Source Project
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#      http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
#

# Keep the original Launcher package resources and identity without its Java code.
# The import overrides Launcher3QuickStep after inherited product packages expand.
PRODUCT_PACKAGES += Launcher3QuickStepNative
PRODUCT_PACKAGES += SettingsNative

# Package owners with executable Native images keep their original
# manifest/components/resources/assets, certificates and install paths
# through the normal AAPT/signing rules, without device Java/Kotlin/DEX. The two
# existing imports remain the sole Settings/Launcher installers. Source APKs
# with the original AAPT hasNoCode result retain their data automatically in
# their original product/APEX; no per-resource-APK names are required here.
# This includes Connectivity/Wifi resources, ModuleMetadata and AVF's original
# android.system.virtualmachine.res permission data inside com.android.virt.
# Explicit entries below also retain required data whose original module has
# source/static inputs: framework-res, SafetyCenterResources, Shell/InputDevices.
# For the current core diagnosis, PackageInstaller also supplies PMS's original
# privileged installer/uninstaller role and permission data. It has no Native app
# image: retaining its declarations does not provide installation/uninstallation
# UI execution or turn an unavailable component launch into success.
# This explicit selection and the same AAPT data decision govern Make
# product/required admission and APEX apps in Soong;
# unported Android functionality remains in SCOPE, not in unrunnable APKs.
$(call soong_config_set,native_android,resource_apps,\
    framework-res \
    SafetyCenterResources \
    Shell InputDevices \
    PackageInstaller \
    Launcher3QuickStep Launcher3QuickStepNative \
    Settings SettingsNative \
    PermissionController ExtServices SettingsProvider LatinIME SystemUI Telecom \
    UserDictionaryProvider BlockedNumberProvider ContactsProvider CalendarProvider)

# Settings' required uses-library is still checked as an original installed file
# by Native PackageManager. Keep that real Jar data until its owner closes this
# boundary; it is not a Java execution fallback or a claim of full Native-only.
$(call soong_config_set,native_android,resource_jars,org.apache.http.legacy)

# These build variants supply statically linked product inputs or participate only
# in their own build/test graph. Their platform shared copies have no load root.
$(call soong_config_set,native_android,link_only_modules,\
    libprotobuf_deprecated libxml_rust libnum_integer libnum_traits libtempfile \
    libnative_icu_data libnative_connectivity_module_connector \
    libnative_framework_binder_dispatch_client \
    libandroid_log_sys libatomic_rust libbitflags libbssl_ffi libbyteorder libcfg_if \
    libdowncast_rs libfastrand libitoa liblazy_static liblibz_sys liblock_api libmemoffset \
    libpin_project_lite libpin_utils libppv_lite86 libremove_dir_all libscopeguard \
    libstatic_assertions libthiserror \
    android.security.maintenance-rust android.system.keystore2-V3-rust \
    android.hardware.security.keymint-V3-rust android.hardware.security.secureclock-V1-rust)

# Same-platform C SDK providers, not Java classpath or a new library policy owner.
PRODUCT_PACKAGES += native-sdk.libraries.config.txt

PRODUCT_ARTIFACT_PATH_REQUIREMENT_ALLOWED_LIST += \
    system/etc/compatconfig/framework-platform-compat-config.xml \
    system/etc/compatconfig/services-platform-compat-config.xml \
    system/etc/native-sdk.libraries.config.txt \
    system/etc/vintf/manifest/android.frameworks.stats-service.xml \
    system/lib64/android.hardware.health-translate-ndk.so \
    system/lib64/libicuuc.so \
    system/lib64/libicui18n.so \
    system/lib64/libinputservice.so \
    system/lib64/libnative_core_icu4j.dylib.so \
    system/lib64/libnative_stats_companion_service.so \
    system/lib64/libicing.so \
    system/lib64/libnative_framework.dylib.so \
    system/lib64/android.frameworks.stats@1.0.so \
    system/lib64/android.frameworks.stats-V2-ndk.so \
    system/lib64/libexpresslog.so \
    system/lib64/libstatshidl.so \
    system/lib64/android.frameworks.schedulerservice@1.0.so \
    system/lib64/libschedulerservicehidl.so \
    system/lib64/libsensorservicehidl.so \
    system/lib64/libsensorserviceaidl.so \
    system/lib64/android.frameworks.sensorservice-V1-ndk.so \
    system/lib64/android.frameworks.sensorservice@1.0.so \
    system/lib64/android.hardware.sensors-V2-ndk.so \
    system/lib64/android.hardware.ir-V1-ndk.so \
    system/lib64/android.hardware.ir@1.0.so \
    system/lib64/libnative_thread_pool_executor.so \
    system/lib64/libnative_runtime_shutdown.so \
    system/lib64/libnative_system_time.so \
    system/lib64/libnative_future_task.so \
    system/lib64/libnative_uuid.so \
    system/lib64/libnative_network_request.so \
    system/lib64/libnative_floating_decimal.so \
    system/lib64/service.incremental.so \
    system/etc/init/hw/init.no_zygote.rc \
    system/etc/init/native_zygote.rc \
    system/lib64/libnative_nio_thread.so \
    system/lib64/libnative_file_descriptor.so \
    system/lib64/libnative_file_input_stream.so \
    system/lib64/libnative_buffered_input_stream.so \
    system/lib64/libnative_zip_file_ops.so \
    system/lib64/libnative_inflater.so \
    system/lib64/libnative_character_ops.so \
    system/lib64/libnative_zip_path_validator.so \
    system/lib64/libnative_openjdk_io.so \
    system/lib64/libnative_throwable_text.so \
    system/lib64/libnative_file_output_stream.so \
    system/lib64/libnative_stream_encoder.so \
    system/lib64/libnative_buffered_output_stream.so \
    system/lib64/libnative_buffered_writer.so \
    system/lib64/libnative_print_stream.so \
    system/lib64/libnative_system_output.so \
    system/lib64/libnative_properties.so \
    system/lib64/libnative_static_property.so \
    system/lib64/libnative_system_property_object.so \
    system/lib64/libnative_system_input.so \
    system/lib64/libnative_block_guard_os.so \
    system/lib64/libnative_io_utils.so \
    system/lib64/libnative_libcore_io.so \
    system/lib64/libnative_runtime_hooks.so \
    system/lib64/libnative_file_channel.so \
    system/lib64/libnative_direct_buffer.so \
    system/lib64/libnative_thread_primitives.so \
    system/lib64/libartpalette-system.so \
    system/lib64/libartbase.so \
    system/lib64/libartpalette.so \
    system/lib64/libandroid_runtime_exit.so \
    system/lib64/libnative_thread.so \
    system/lib64/libnative_process_signal.so \
    system/lib64/libnative_system_server_image.so \
    system/lib64/libmemtrackproxy.so \
    system/lib64/libnative_l1_kernel_stats_bridge.so \
    system/lib64/libnative_debug_memory.so \
    system/lib64/libnative_keystore_transport.so \
    system/lib64/libvibratorservice.so \
    system/lib64/android.hardware.vibrator-V2-cpp.so \
    system/lib64/libnative_system_time_zone_owner.so \
    system/lib64/libnative_zone_info_db.so \
    system/lib64/libnative_app_process_image.so \
    system/lib64/libnative_compatibility.so \
    system/lib64/libnative_tethering_event_callback_bridge.so \
    system/lib64/dnsresolver_aidl_interface-V11-cpp.so \
    system/lib64/netd_event_listener_interface-V1-cpp.so \
    system/lib64/libtextclassifier_hash.so \
    system/lib64/libnative_network_security_policy.so \
    system/lib64/libnative_androidx_lifecycle_runtime.so \
    system/lib64/libnative_androidx_core_file_provider.so \
    system/lib64/libnative_file_system.so \
    system/lib64/libnative_unix_file_system.so \
    system/lib64/libnative_block_guard.so \
    system/lib64/libnative_close_guard.so \
    system/lib64/libnative_stack_capture.so \
    system/lib64/libnative_platform_string.so \
    system/bin/native_process_launcher \
    system/bin/native_process_launcher64 \
    system/lib64/libnative_user_dictionary_provider_image.so \
    system/lib64/libnative_blocked_number_provider_image.so \
    system/lib64/libnative_contacts_provider_image.so \
    system/lib64/libnative_calendar_provider_image.so \
    system_ext/lib64/extservices/images/libnative_extservices_image.so \
    system_ext/lib64/permissioncontroller/images/libnative_permission_controller_image.so \
    system_ext/lib64/settings/images/libnative_settings_image.so \
    product/lib64/latinime/images/libnative_latinime_image.so \
    system_ext/lib64/launcher3/images/libnative_launcher3_image.so \
    system_ext/lib64/systemui/images/libnative_systemui.so \
    system_ext/lib64/libnative_window_extensions.so \
    system_ext/lib64/settingsprovider/images/libnative_settings_provider_image.so

# D01/D03 no-ART process construction. The shared Native Zygote and each independently loadable
# owner image are installed explicitly; Package binds their exact build-produced artifact tuple.
# The LatinIME file-output module exposes the Make-installed image to Soong's link graph.
PRODUCT_PACKAGES += \
    libnative_core_icu4j_native \
    libnative_stats_companion_service \
    libnative_framework \
    libnative_app_process_image \
    libnative_extservices_image \
    libnative_permission_controller_image \
    libnative_settings_image \
    libnative_launcher3_image \
    libnative_latinime_image \
    native_latinime_platform_image_output \
    libnative_systemui \
    libnative_user_dictionary_provider_image \
    libnative_blocked_number_provider_image \
    libnative_contacts_provider_image \
    libnative_calendar_provider_image \
    libnative_settings_provider_image \
    native_process_launcher \
    native_system_server
