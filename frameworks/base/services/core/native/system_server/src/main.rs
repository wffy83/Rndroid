// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process entry point for the specialized Native Zygote system_server child.
// Trait checking follows ProcessList through the merged Alarm/BatteryStats owners to the executor.
#![recursion_limit = "512"]
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;
#[cfg(target_os = "android")]
use native_framework::native_role_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path = "../../../../voiceinteraction/native/recognition_service_info.rs"]
pub mod recognition_service_info;
#[path = "../../activitymanager/src/lib.rs"]
mod native_activity_manager_runtime;
#[path = "../../activitymanager/src/user_lifecycle_broadcast_payload.rs"]
mod native_activity_manager_user_broadcast_payload;
#[path = "../../animation_thread/src/lib.rs"]
mod native_animation_thread;
#[path = "../../apphibernation/src/internal_client.rs"]
mod native_app_hibernation_internal_client;
#[path = "../../appintegrity/src/lib.rs"]
mod native_app_integrity;
#[cfg(target_os = "android")]
#[path = "../../../../../../../packages/modules/Bluetooth/service/native/src/lib.rs"]
pub mod bluetooth_manager;
#[path = "../../../../../core/native/local_manager_registry/src/owner.rs"]
mod native_local_manager_registry;
#[path = "../../../../../core/native/network_policy_manager/src/internal.rs"]
mod native_network_policy_manager_internal;
#[path = "../../../../../core/native/user_manager_internal/src/lib.rs"]
mod native_user_manager_internal;
#[path = "../../appops/src/runtime_lib.rs"]
mod native_appops_runtime;
#[path = "../../appops/src/lib.rs"]
mod native_appops_state;
#[path = "../../batterystats/src/lib.rs"]
mod native_battery_stats_device_idle;
#[path = "../../../../net/native/connectivity_module_connector/src/owner.rs"]
mod native_connectivity_module_connector;
#[path = "../../../../net/native/connectivity_module_connector/src/client.rs"]
mod native_connectivity_module_connector_client;
#[path = "../../criticalevents/src/lib.rs"]
mod native_critical_event_log;
#[path = "../../dataloader/src/client.rs"]
mod native_data_loader_client;
#[path = "../../device_identifiers/src/client.rs"]
mod native_device_identifiers_policy_client;
#[path = "../../../../devicepolicy/native/src/internal_client.rs"]
mod native_device_policy_internal_client;
#[path = "../../display_thread/src/lib.rs"]
mod native_display_thread;
#[path = "../../fg_thread/src/lib.rs"]
mod native_fg_thread;
#[path = "../../file_integrity/src/lib.rs"]
mod native_file_integrity;
#[path = "../../../../../core/native/resources/src/appintegrity_adapter.rs"]
mod native_framework_resources_appintegrity_adapter;
#[path = "../../gamemanager/src/internal.rs"]
mod native_game_manager_internal;
#[path = "../../gamemanager/src/lib.rs"]
mod native_game_manager_service;
#[path = "../../io_thread/src/lib.rs"]
mod native_io_thread;
#[path = "../../package/src/service.rs"]
mod native_package_service;
#[path = "../../package/src/lib.rs"]
mod native_package_state;
#[path = "../../package_watchdog/src/lib.rs"]
mod native_package_watchdog;
#[path = "../../permission/src/client_lib.rs"]
mod native_permission_client;
#[path = "../../../../../../../packages/modules/Permission/PermissionController/native/one_time/src/lib.rs"]
mod native_permission_controller_one_time;
#[path = "../../../../../../../packages/modules/Permission/service/native/foreground_thread/src/lib.rs"]
mod native_permission_foreground_thread;
#[path = "../../permission_policy_internal/src/lib.rs"]
mod native_permission_policy_internal_client;
#[path = "../../permission/src/lib.rs"]
mod native_permission_state;
#[path = "../../compat/src/lib.rs"]
mod native_platform_compat_runtime;
#[path = "../../package/src/resilient.rs"]
mod native_pm_resilient_file;
#[path = "../../rescue_party/src/lib.rs"]
mod native_rescue_party;
#[path = "../../resource_pressure/src/lib.rs"]
mod native_resource_pressure_util;
#[path = "../../../../../../../packages/modules/Permission/service/native/role/src/runtime.rs"]
mod native_role_runtime;
#[path = "../../../../../../../packages/modules/Permission/service/native/role/src/binder_service.rs"]
mod native_role_service;
#[path = "../../../../../../../packages/modules/Permission/service/native/role/src/lib.rs"]
mod native_role_state;
#[path = "../../activitytaskmanager/safe_activity_options/src/lib.rs"]
mod native_safe_activity_options;
#[path = "../../service_thread/src/lib.rs"]
mod native_service_thread;
#[path = "../../activitymanager/src/native_flags.rs"]
mod native_settings_to_properties_native_flags;
#[path = "../../activitymanager/src/stack_traces_dump_helper.rs"]
mod native_stack_traces_dump_helper;
#[path = "../../windowmanager/surface_animation_thread/src/lib.rs"]
mod native_surface_animation_thread;
#[path = "../../system_config/src/lib.rs"]
mod native_system_config;
#[path = "../../system_service/src/init_pool_owner.rs"]
mod native_system_server_init_thread_pool;
#[path = "../../system_service/src/lib.rs"]
mod native_system_service;
#[path = "../../timings_trace_and_slog/src/lib.rs"]
mod native_timings_trace_and_slog;
#[path = "../../activitymanager/trace_error_logger/src/lib.rs"]
mod native_trace_error_logger;
#[path = "../../ui_thread/src/lib.rs"]
mod native_ui_thread;
#[path = "../../uri_grants/src/lib.rs"]
mod native_uri_grants;
#[path = "../../uri_grants/src/internal_client.rs"]
mod native_uri_grants_internal_client;
#[path = "../../../../usage/native/src/internal_client.rs"]
mod native_usage_stats_internal_client;
#[path = "../../../../usb/native/src/state_payload.rs"]
mod native_usb_state_payload;
#[path = "../../user/src/broadcast_payload.rs"]
mod native_user_broadcast_payload;
#[path = "../../user/src/client_lib.rs"]
mod native_user_client;
#[path = "../../user/src/package_install_user_facts.rs"]
mod native_user_package_install_user_facts;
#[path = "../../user/src/lib.rs"]
mod native_user_state;
#[path = "../../watchdog/src/lib.rs"]
mod native_watchdog;

#[path = "../../alarm_queue/src/lib.rs"]
mod native_alarm_queue;
#[path = "../../appbinding/src/lib.rs"]
mod native_app_binding_utils;
#[path = "../../apphibernation/src/lib.rs"]
mod native_app_hibernation_service;
#[path = "../../../../../apex/jobscheduler/service/native/appscheduling_thread/src/lib.rs"]
mod native_appscheduling_thread;
#[path = "../../../../backup/native/src/lib.rs"]
mod native_backup;
#[path = "../../../../backup/native/ams_agent_adapter/src/lib.rs"]
mod native_backup_ams_agent_adapter;
#[path = "../../windowmanager/configuration_container/src/lib.rs"]
mod native_configuration_container;
#[path = "../../crossprofileapps/src/lib.rs"]
mod native_cross_profile_apps_owner;
#[path = "../../../../devicepolicy/native/src/binder_service.rs"]
mod native_device_policy_service;
#[path = "../../../../devicepolicy/native/src/lib.rs"]
mod native_device_policy_state;
#[path = "../../domainverification/src/lib.rs"]
mod native_domain_verification;
#[path = "../../graphics_fonts/src/lib.rs"]
mod native_graphics_fonts_service;
#[path = "../../connectivity/multipath_policy_tracker/src/lib.rs"]
mod native_multipath_policy_tracker;
#[path = "../../package/src/install_effects.rs"]
mod native_package_install_effects;
#[path = "../../packageinstaller/src/lib.rs"]
mod native_package_installer;
#[path = "../../permission/src/attribution_service.rs"]
mod native_permission_attribution_service;
#[path = "../../permission/src/controller_service.rs"]
mod native_permission_controller_backend;
#[path = "../../permission/src/manager_lib.rs"]
mod native_permission_manager;
#[path = "../../permission/src/one_time_lib.rs"]
mod native_permission_one_time_runtime;
#[path = "../../permission_thread/src/lib.rs"]
mod native_permission_thread;
#[path = "../../recovery_system/src/lib.rs"]
mod native_recovery_system;
#[path = "../../restrictions/src/lib.rs"]
mod native_restrictions_state;
#[path = "../../stagingmanager/src/lib.rs"]
mod native_staging_manager;
#[path = "../../storage/src/lib.rs"]
mod native_storage_process;
#[path = "../../user/src/user_names.rs"]
mod native_user_names;
#[path = "../../user/src/package_device_admin_inventory.rs"]
mod native_user_package_device_admin_inventory;
#[path = "../../user/src/runtime.rs"]
mod native_user_runtime;
#[path = "../../user/src/binder_service.rs"]
mod native_user_service;
#[path = "../../user/src/storage_reset_facts.rs"]
mod native_user_storage_reset_facts;
#[path = "../../windowmanager/src/persister_queue.rs"]
mod native_wm_persister_queue;

#[path = "../../account/src/lib.rs"]
mod native_account_state;
#[path = "../../input/src/lib.rs"]
mod native_input_configuration;
#[path = "../../shortcut/src/lib.rs"]
mod native_shortcut_state;

#[path = "../../activitymanager/src/memory_stat.rs"]
mod native_activity_manager_memory_stat;
#[path = "../../activitymanager/src/process_launcher.rs"]
mod native_activity_manager_process_launcher;
#[path = "../../activitymanager/src/binder_service.rs"]
mod native_activity_manager_service;
#[path = "../../activitytaskmanager/src/lib.rs"]
mod native_activity_task_manager;
#[path = "../../../../../apex/jobscheduler/service/native/appstandby/src/lib.rs"]
mod native_appstandby_networkpolicy;
#[path = "../../../../../apex/jobscheduler/service/native/deviceidle/src/lib.rs"]
mod native_device_idle;
#[path = "../../networkpolicy/src/lib.rs"]
mod native_network_policy_device_idle;
#[path = "../../../../usage/native/src/lib.rs"]
mod native_usage_stats_service;

#[path = "../../display/src/device_config_parameter_provider.rs"]
mod native_display_device_config_provider;
#[path = "../../dreams/src/lib.rs"]
mod native_dream_manager_service;
#[path = "../../policy/global_actions/src/lib.rs"]
mod native_global_actions_provider;
#[path = "../../notification/src/delegate.rs"]
mod native_notification_delegate;
#[path = "../../policy/src/phone_window_manager.rs"]
mod native_phone_window_manager;
#[path = "../../extcon/src/owner.rs"]
mod extcon;
#[allow(dead_code)]
#[path = "../../stagingmanager/src/power_endpoint.rs"]
mod native_staging_power_endpoint;
#[path = "../../wiredaccessory/src/lib.rs"]
mod native_wired_accessory_manager;
#[path = "../../power/src/lib.rs"]
mod native_power;
#[path = "../../statusbar/src/lib.rs"]
mod native_statusbar;

#[path = "../../shortcut/src/binder_service.rs"]
mod native_shortcut_service;

#[path = "../../biometrics/sensors/src/auth_session_coordinator.rs"]
mod native_biometric_auth_session_coordinator;
#[path = "../../biometrics/log/src/lib.rs"]
mod native_biometric_context_provider;
#[path = "../../notification/src/condition_providers.rs"]
mod native_condition_providers;
#[path = "../../utils/quota/src/lib.rs"]
mod native_count_quota_tracker;
#[path = "../../installer/src/lib.rs"]
mod native_installer;
#[path = "../../lock_guard/src/owner.rs"]
mod lock_guard;
#[path = "../../notification/src/managed_services.rs"]
mod native_managed_services;
#[path = "../../package/src/backup_restore_facts.rs"]
mod native_package_backup_restore_facts;
#[path = "../../system_clock_time/src/lib.rs"]
mod native_system_clock_time;
#[path = "../../system_time_zone/src/lib.rs"]
mod native_system_time_zone;
#[path = "../../vibrator/src/vibration.rs"]
mod native_vibration;
#[path = "../../vibrator/src/native_wrapper.rs"]
mod native_vibrator_manager_wrapper;
#[path = "../../notification/src/zen_log.rs"]
mod native_zen_log;
#[path = "../../notification/src/zen_mode_event_logger.rs"]
mod native_zen_mode_event_logger;
#[path = "../../notification/src/zen_mode_filtering.rs"]
mod native_zen_mode_filtering;

#[path = "../../binder_calls_stats/src/owner.rs"]
mod native_binder_calls_stats_service_owner;

#[path = "../../accessibility_manager_internal/src/lib.rs"]
mod native_accessibility_manager_internal;
#[path = "../../../../accessibility/native/src/lib.rs"]
mod native_accessibility_service;
#[path = "../../cache_quota/src/lib.rs"]
mod native_cache_quota_strategy;
#[path = "../../../../../core/native/runtime_abi/src/activitymanager_wtf_adapter.rs"]
mod native_build_activity_manager_wtf_adapter;
#[path = "../../stagingmanager/src/apex_endpoint.rs"]
mod native_staging_apex_endpoint;
#[path = "../../stagingmanager/src/checkpoint_endpoint.rs"]
mod native_staging_checkpoint_endpoint;
#[path = "../../stagingmanager/src/package_installer_adapter.rs"]
mod native_staging_package_installer_adapter;
#[path = "../../storage/src/packageinstaller_install_volume.rs"]
mod native_storage_packageinstaller_install_volume;
#[path = "../../system_config/src/backup_transport_adapter.rs"]
mod native_system_config_backup_transport_adapter;
#[path = "../../thread_priority_booster/src/owner.rs"]
mod thread_priority_booster;
#[path = "../../dataloader/src/lib.rs"]
mod native_data_loader;
#[cfg(target_os = "android")]
#[path = "lib.rs"]
mod native_system_server_runtime;
#[cfg(not(target_os = "android"))]
extern crate native_system_server_runtime;
#[path = "../../textclassifier/src/lib.rs"]
mod native_textclassifier_icons_provider;
#[path = "../../utils/user_token_watcher/src/lib.rs"]
mod native_user_token_watcher;
#[path = "../../../../net/native/netd_service/src/lib.rs"]
mod native_netd_service;
#[path = "../../powerstats/src/lib.rs"]
mod native_power_stats_hal;
#[path = "../../account/src/binder_service.rs"]
mod native_account_service;
#[path = "../../../../../apex/jobscheduler/service/native/jobscheduler/src/lib.rs"]
mod native_job_store;
#[path = "../../../../../apex/jobscheduler/service/native/appstate_tracker/src/lib.rs"]
mod native_appstate_tracker_device_idle;
#[path = "../../../../../apex/jobscheduler/service/native/alarm/src/lib.rs"]
mod native_alarm;
#[path = "../../../../../apex/jobscheduler/service/native/tare/src/lib.rs"]
mod native_tare_service;
#[path = "../../launcherapps/src/lib.rs"]
mod native_launcher_apps_owner;
#[path = "../../biometrics/sensors/src/lib.rs"]
mod native_biometric_sensors;
#[path = "../../appops/src/binder_service.rs"]
mod native_appops_service;
#[path = "../../content/src/lib.rs"]
mod native_content_service;
#[path = "../../content_capture_internal/src/lib.rs"]
mod native_content_capture_internal;
#[path = "../../display_control/src/lib.rs"]
mod native_display_control;
#[path = "../../notification/src/permission_helper.rs"]
mod native_notification_permission_helper;
#[path = "../../sensorprivacy/src/lib.rs"]
mod native_sensor_privacy_state;
#[path = "../../event_log_tags/src/notification.rs"]
mod native_server_notification_event_log;
#[path = "../../twilight/src/client.rs"]
mod native_twilight_manager_client;
#[path = "../../vibrator/src/settings.rs"]
mod native_vibration_settings;
#[path = "../../vibrator/src/controller_wrapper.rs"]
mod native_vibrator_controller_wrapper;
#[path = "../../notification/src/zen_mode_helper.rs"]
mod native_zen_mode_helper;

mod account_integration;
mod overlay_integration;
mod alarm_integration;
mod connectivity_lifecycle;
#[allow(dead_code)] // Constructed only when the original Location/Voice owner edges are ready.
mod app_ops_policy_integration;
mod activity_manager_lifecycle;
mod package_watchdog_integration;
mod activity_task_manager_lifecycle;
mod content_integration;
mod cross_profile_apps_integration;
mod data_loader_integration;
mod device_policy_constants_observer;
mod device_policy_integration;
#[path = "../../dropbox/src/lib.rs"]
mod dropbox;
mod fgs_policy_context;
mod app_restriction_context;
mod hsum_boot_user;
#[allow(dead_code)] // Host publishes Job only after its original constructor/phase contract closes.
mod job_integration;
mod game_manager_integration;
mod system_server_resource_ids {
    include!(concat!(env!("OUT_DIR"), "/hsum_boot_user_resource_ids.rs"));
}
mod native_extservices_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_extservices_artifact_metadata.rs"));
}
mod native_permission_controller_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_permission_controller_artifact_metadata.rs"));
}
mod native_settings_provider_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_settings_provider_artifact_metadata.rs"));
}
mod native_settings_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_settings_artifact_metadata.rs"));
}
#[cfg(native_todo_mvp_preinstalled)]
mod native_todo_mvp_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_todo_mvp_artifact_metadata.rs"));
}
#[cfg(native_todo_mvp_stress)]
mod native_todo_mvp_stress_artifact_metadata {
    include!(concat!(
        env!("OUT_DIR"),
        "/native_todo_mvp_stress_artifact_metadata.rs"
    ));
}
mod native_launcher3_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_launcher3_artifact_metadata.rs"));
}
mod native_latinime_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_latinime_artifact_metadata.rs"));
}
mod native_calendar_provider_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_calendar_provider_artifact_metadata.rs"));
}
mod native_systemui_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_systemui_artifact_metadata.rs"));
}
mod native_user_dictionary_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_user_dictionary_artifact_metadata.rs"));
}
mod native_blocked_number_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_blocked_number_artifact_metadata.rs"));
}
mod native_contacts_provider_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_contacts_provider_artifact_metadata.rs"));
}
mod native_telecom_artifact_metadata {
    include!(concat!(env!("OUT_DIR"), "/native_telecom_artifact_metadata.rs"));
}

mod package_system_ready_integration;
mod process_stats_internal;
mod permission_policy_integration;
mod provider_access_integration;
mod slice;
mod settings_provider_image_integration;
mod stats_companion_image_host;
mod storage_broadcast_integration;
mod sync_integration;
mod telephony_permission_policy_integration;
mod trust;
mod user_system_ready_integration;
mod user_lifecycle_integration;
mod ready_tail_integration;
mod watchdog_integration;
#[path = "../../windowmanager/src/window_manager_service.rs"]
mod window_manager;
#[path = "../../../../appwidget/native/src/lib.rs"]
mod appwidget_service;
#[path = "../../battery/src/lib.rs"]
mod battery_service;
#[path = "../../binder_calls_stats/src/lifecycle.rs"]
mod binder_calls_stats_lifecycle;
#[path = "../../biometrics/src/lib.rs"]
mod biometric_service;
#[path = "../../cached_device_state/src/lib.rs"]
mod cached_device_state_service;
#[path = "../../camera_proxy/src/lib.rs"]
mod camera_proxy_service;
#[path = "../../consumer_ir/src/lib.rs"]
mod consumer_ir_service;
#[path = "../../content/src/observer_death.rs"]
mod content_service_observer_death;
#[path = "../../device_identifiers/src/service.rs"]
mod device_identifiers_policy_service;
#[path = "../../devicestate/src/lib.rs"]
mod device_state_service;
#[path = "../../dynamic_system/src/lib.rs"]
mod dynamic_system_service;
#[path = "../../biometrics/sensors/fingerprint/src/lib.rs"]
mod fingerprint_provider;
#[path = "../../hint_manager/src/lib.rs"]
mod hint_manager;
#[path = "../../ip_connectivity_metrics/src/lib.rs"]
mod ip_connectivity_metrics;
#[path = "../../lights/src/lib.rs"]
mod lights_service;
#[path = "../../locksettings/src/lib.rs"]
mod locksettings_storage;
#[path = "../../persistent_data_block/src/weaver_reservation.rs"]
mod persistent_data_block_weaver_reservation;
#[path = "../../network_management/src/lib.rs"]
mod network_management_service;
#[path = "../../notification/src/lib.rs"]
mod notification_manager_service;
#[path = "../../overlay/src/lib.rs"]
mod overlay_resources;
#[path = "../../pac_proxy/src/lib.rs"]
mod pac_proxy_service;
#[path = "../../permission/src/packageinstaller_adapter.rs"]
mod permission_packageinstaller_adapter;
#[path = "../../powerstats/src/service.rs"]
mod power_stats_service;
#[path = "../../search/src/lib.rs"]
mod search_manager_service;
#[path = "../../sensorprivacy/src/service.rs"]
mod sensor_privacy_service;
#[path = "../../sensors/src/lib.rs"]
mod sensor_service;
#[path = "../../storage/src/package_monitor_adapter.rs"]
mod storage_package_monitor_adapter;
#[path = "../../../../usage/native/storage_stats/src/lib.rs"]
mod storage_stats_service;
#[path = "../../storage/src/user_storage_key_effects.rs"]
mod storage_user_key_effects;
#[path = "../../sync/src/lib.rs"]
mod sync_storage;
#[path = "../../system_config/overlay_adapter/lib.rs"]
mod system_config_overlay_adapter;
#[path = "../../system_config/src/packageinstaller_adapter.rs"]
mod system_config_packageinstaller_adapter;
#[path = "../../system_config/src/service.rs"]
mod system_config_service;
#[path = "../../telecom/src/lib.rs"]
mod telecom_loader;
#[path = "../../telephony_registry/src/lib.rs"]
mod telephony_registry_permission_policy;
#[path = "../../textservices/src/lib.rs"]
mod textservices;
#[path = "../../thermal/src/lib.rs"]
mod thermal_service;
#[path = "../../timedetector/src/lib.rs"]
mod time_detector_service;
#[path = "../../twilight/src/lib.rs"]
mod twilight_service;
#[path = "../../uri_grants/src/service.rs"]
mod uri_grants_service;
#[path = "../../../../usb/native/src/lib.rs"]
mod usb_port_current_path;
#[path = "../../vibrator/src/controller.rs"]
mod vibrator_controller;
#[path = "../../uimode/src/lib.rs"]
mod ui_mode;
#[path = "../../wallpaper/src/lib.rs"]
mod wallpaper;
#[path = "../../inputmethod/src/lib.rs"]
mod input_method;
#[path = "../../display/src/lib.rs"]
mod display_service;

use account_integration::{
    AccountAppOpsLifecycleSourceBridge, AccountAuthenticatorExternalBroadcastReceiver,
    AccountAuthenticatorPackageBridge, AccountAuthenticatorPackageBroadcastReceiver,
    AccountAuthenticatorUserRemovedBroadcastReceiver, AccountLifecycleSystemService,
    AccountPackageMonitorBroadcastReceiver, AccountPackageRemovedBroadcastReceiver,
    AccountPermissionChangeSourceBridge, AccountDatabasePathsBridge, AccountUserRemovedBroadcastReceiver,
    AccountBroadcastBridge,
    MatchedBootAccountEnvironment, SystemServerRegisteredServicesEnvironment,
};
use alarm_integration::{AlarmLifecycleSystemService, AlarmNextClockBridge, AlarmPermissionBridge};
use content_integration::{
    SystemServerContentActivityManager, SystemServerContentBinderIdentity,
    SystemServerContentCrossUserPermissions, SystemServerContentPackages, SystemServerContentUsers,
    SystemServerContentUriGrants, SystemServerContentObserverDispatch,
};
use provider_access_integration::SystemServerProviderAccess;
use sync_integration::{SystemServerContentConstructorTailSources, SystemServerSyncConstructor, SystemServerSyncDiagnostics,
    SystemServerSyncJobServiceConstructor, SystemServerSyncSources};
use cross_profile_apps_integration::{
    CrossProfileAppsActivityManagerBridge, CrossProfileAppsAppOpsBridge,
    CrossProfileAppsDevicePolicyBridge, CrossProfileAppsPackageBridge,
    CrossProfileAppsPermissionBridge, CrossProfileAppsUserBridge,
};

use binder::binder_impl::IBinderInternal;
use native_account_service::{
    NativeAccountSystemServerComposition, NativeAccountSystemServerDependencies,
};
use native_activity_manager_runtime::{
    app_exit_info::AppExitInfoFiles, permission::ActivityManagerPermissionAuthority,
    user_bridge::NativeUserActivityManagerBridge, ActivityManagerRuntime,
    SystemServerWtfDropBox, SystemServerWtfSettings,
};
use native_activity_manager_runtime::broadcast::BroadcastQueueAuthority;
use native_app_hibernation_service::{AppHibernationActivityManager,
    AppHibernationService, SystemUserProfileSource};
use native_activity_manager_service::gentle_update::ActivityManagerGentleUpdateUidImportanceSource;
use native_activity_manager_service::{
    anr_traces::NativeAnrTraceSource,
    boot_finalization::{ActivityManagerBatteryStatsSystemReadyEndpoint,
        ActivityManagerSystemUserBootEndpoint},
    domain_verification::{
        DomainVerificationBroadcastProjection, DomainVerificationShellIncomingUserProjection,
    },
    owner::{ActivityManagerComponentOwner, ActivityManagerEarlyServicesOwner},
    package_removal::ActivityManagerPermissionUidLifecycle,
    process_owner::{ActivityManagerAppExitInfoConfig, ActivityManagerProcessOwner},
    ActivityManagerApplicationStorageProjection, ActivityManagerApplicationStorageRequest,
    ActivityManagerApplicationStorageSource, ActivityManagerPackageInstructionSetBitness,
    ActivityManagerPackageInstructionSetKind, ActivityManagerPermissionControllerBindersBundle,
    ActivityManagerPermissionControllerBindersProjection,
    ActivityManagerPermissionControllerBindersRequest,
    ActivityManagerPermissionControllerBindersSource,
    NativeExternalStorageServiceActiveServicesRoute,
    NativeExternalStorageServiceResetAttachmentReceipt,
    NativePermissionControllerActiveServicesRoute, NativeRoleControllerActiveServicesRoute,
};
use native_activity_task_manager::{
    ActivitySecurityModelConfig, ActivityTaskManagerAssistService,
    ActivityTaskManagerAssistServiceSource, ActivityTaskManagerAuthority,
    ActivityTaskManagerDeviceConfigListener, ActivityTaskManagerDeviceConfigRegistration,
    ActivityTaskManagerDeviceConfigSource, ActivityTaskManagerPackageListRegistration,
    ActivityTaskManagerPackageRemovedObserver, ActivityTaskManagerPackageSource,
    ActivityTaskManagerScreenObserver,
    ActivityTaskManagerResourcesSource, ActivityTaskPermission, ActivityTaskPermissionSource,
    RecentTasksResourceMode,
    ActivityTaskManagerVrService, ActivityTaskManagerVrServiceSource,
    CallerIdentity as ActivityTaskCallerIdentity, LockedTaskBasePackageSource,
    NativeActivityTaskManagerSystemServerDependencies,
};
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult,
    NativeApplicationContext, NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeIconsSystemProviderRegistration,
    NativeRegisteredReceiver, NativeSettingsSystemProviderRegistration, NativeSystemActivityThread,
    NativeSystemContentProviderRuntimeDependencies, ReceiverRegistrationSpec,
    SystemApplicationInfo,
};
use native_appops_service::{
    NativeAppOpsLiveSettingsSource, NativeAppOpsManagementActivityManagerSource,
    NativeAppOpsManagementDependencies, NativeAppOpsOwner, NativeAppOpsPermissionSource,
    NativeAppOpsManagementPermissionSource,
    NativeAppOpsProductionEnvironment, NativeAppOpsSystemServerDependencies, NativeAppOpsPackageAdapter,
};
use native_appops_state::MODE_DEFAULT;
use native_appscheduling_thread::AppSchedulingModuleThread;
use native_appstandby_networkpolicy::NativeAppStandbyNetworkPolicyOwner;
use native_appstate_tracker_device_idle::NativeAppStateTrackerDeviceIdleOwner;
use native_framework::native_async_task_executor::{AsyncTaskExecutor, Executor};
use native_framework::native_background_thread::BackgroundThread;
use native_backup::{
    BackupCallerIdentity, BackupDataChangedCallerIdentity, BackupInstallRestoreAuthority,
    NativeBackupSettingsProviderProjection, RestoreAtInstallSubmission, SYSTEM_UID, USER_SYSTEM,
};
use native_battery_stats_device_idle::NativeBatteryStatsDeviceIdleOwner;
use crate::battery_service::{
    BatteryShutdownActivityClient, BatteryShutdownReason, NativeBatteryService,
    BatteryServiceProductionDependencies,
};
use native_framework::native_binder_process::BinderProcess;
use native_framework::native_content_adapter::{
    allocate_content_provider_endpoint_id, connect_content_service,
};
use native_content_service::binder_adapter::{export_content_service, ServerObserverRegistry};
use native_content_aidl::aidl::android::content::nativecontent::INativeContentService::INativeContentService;
use native_content_service::{ContentNotifyEffects, ContentNotifyEffectsAttachment};
use crate::content_service_observer_death::ContentObserverBinderDeathAuthority;
use native_content_service::production_adapter::{
    NativeContentObserverServiceProductionComposition,
    NativeContentObserverServiceProductionDependencies,
};
use native_framework::native_content_settings_client::{
    attach_d01_d03_settings_consumers, NativeRoleLegacySecureSettingsClient,
    NativeStorageLowFullReserveSettingsClient, NativeSystemServerSettingsClient,
};
use native_activity_manager_runtime::NativeActivityManagerSettingsClient;
use native_cross_profile_apps_owner::{
    compose_native_cross_profile_apps, CrossProfileAppsActivityTaskManagerBinding,
    NativeCrossProfileAppsMetricsSource, NativeCrossProfileAppsSystemServerDependencies,
};
use native_data_loader::{
    compose_native_data_loader_manager, NativeDataLoaderManagerSystemServerDependencies,
};
use native_data_loader_client::NativeDataLoaderManagerClient;
use native_device_idle::{
    compose_native_device_idle_verification_allowlist, DeviceIdleActivityManagerEffects,
    DeviceIdleAppStandbyEffects, DeviceIdleBatteryStatsEffects, DeviceIdleBroadcastEffects,
    DeviceIdleClock, DeviceIdleDiagnostics, DeviceIdleHandlerEffects,
    DeviceIdleNetworkPolicyEffects, DeviceIdlePackageEffects, DeviceIdlePowerEffects,
    DeviceIdleSystemConfigEffects, HandlerEvent, HandlerEventKind,
    DeviceIdleResourceIds, DeviceIdleScreenObserver, DeviceIdleSystemServicesConstruction,
    NativeDeviceIdleInjector,
    NativeDeviceIdleVerificationAllowlistCallbacks,
    NativeDeviceIdleVerificationAllowlistConfiguration,
    NativeDeviceIdleVerificationAllowlistDependencies,
    NativeDeviceIdleVerificationAllowlistLocalService, NativeDeviceIdleVerificationAllowlistOwner,
    TemporaryAllowlistRequest, TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED,
};
use native_device_policy_service::{
    DevicePolicyConstantsState,
    DevicePolicyAccountCompatibilityBinding, DevicePolicyActivityTaskManagerOwnerBinding,
    DevicePolicyAdminLifecycleBinding, DevicePolicyAndroidDataBinding,
    DevicePolicyAppOpsResetDefaultsBinding, DevicePolicyBackupServiceBinding,
    DevicePolicyCacheBinding, DevicePolicyEnginePolicyBinding, DevicePolicyLoggingPolicyBinding,
    DevicePolicyOwnerChangedBroadcastBinding, DevicePolicyPackageAndUserPolicyBinding,
    DevicePolicyPermissionPolicyBinding, DevicePolicyPolicyUpdateBinding,
    DevicePolicyProvisioningPolicyBinding, DevicePolicySecurityPolicyBinding,
    DevicePolicySystemReadyBinding, DevicePolicyUserPolicyBinding,
    NativeDevicePolicyAccountCompatibilityRuntime, NativeDevicePolicySystemReadyRuntime,
    NativeDevicePolicySystemServerComposition, NativeDevicePolicySystemServerDependencies,
    NativeDevicePolicyUserLifecycleAdapter,
};
use native_device_policy_state::DevicePolicyCaller;
use native_display_thread::DisplayThread;
use native_domain_verification::{
    compose_native_domain_verification, DomainVerificationActivityManagerEffects,
    DomainVerificationBroadcastEffects, DomainVerificationDeviceIdleEffects,
    DomainVerificationPackageEffects, DomainVerificationPackageFactsEffects,
    DomainVerificationPackageIntentFilter,
    DomainVerificationPackageLifecycleEvent as DomainPackageLifecycleEvent,
    DomainVerificationPackageProjection, DomainVerificationPackageUserState,
    DomainVerificationPermissionEffects, DomainVerificationPlatformCompatEffects,
    DomainVerificationScheduler, DomainVerificationSettingsAttachment,
    DomainVerificationSettingsEffects, DomainVerificationSystemConfigEffects,
    DomainVerificationTemporaryAllowlist, DomainVerificationUserEffects,
    DomainVerificationVerifierComponent, DomainVerificationVerifierSnapshot,
    NativeDomainVerificationActivityManagerAdapter, NativeDomainVerificationLegacyAdapter,
    NativeDomainVerificationPackageAdapter, NativeDomainVerificationSystemServerDependencies,
    VerificationBroadcast, DOMAIN_VERIFICATION_SERVICE_NAME,
};
use native_fg_thread::FgThread;
use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, HandlerExecutor, MessageOptions, TypedEventDispatcher, TypedHandler,
    THREAD_PRIORITY_BACKGROUND, THREAD_PRIORITY_DEFAULT,
};
use native_installer::NativeInstaller;
use native_framework::native_intent::IntentFilter;
use native_io_thread::IoThread;
use native_network_policy_device_idle::{
    NativeNetworkPolicyDeviceIdleConfiguration, NativeNetworkPolicyDeviceIdleDependencies,
    NetworkPolicyActivityManager, NetworkPolicyProduction,
    NetworkPolicyPackages, NetworkPolicyPowerAllowlist,
    NetworkPolicyPowerAllowlistSnapshot, NetworkPolicyUidState, NetworkPolicyUsageStats,
    NetworkPolicyUsers,
};
use native_package_backup_restore_facts::{
    BackupTransportAllowlistSource, NativeBackupTransportTrustFactsSource,
};
use native_package_install_effects::{
    NativePackageInstallPostCommitFactsSource, NativePackageInstallerPackageEnvironmentSource,
    PackageDomainVerificationParticipant, PackageInstallBackupRestore,
    PackageInstallBackupRestoreSubmission, PackageInstallPostRestoreGate,
    PackageInstallPrivacySafetyLabelSettingsSource, PackageInstallerPackagePublicationAdapter,
};
use native_package_installer::{
    compose_native_package_installer_for_boot_restore,
    NativePackageInstallerBootSystemServerDependencies,
    NativePackageInstallerPlatformEnvironmentSource, StagedRestoreBootFacts,
    UnpublishedNativePackageInstallerOwner,
};
use native_package_service::install_broadcast_consumer::{
    PackageInstallDecodedBroadcastExtras, PackageInstallUserBroadcastPayloadCodec,
};
use native_package_service::system_data_loader_removal_consumer::{
    PackageSystemDataLoaderRemovalDecodedBroadcastExtras,
    PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec,
};
use native_package_service::uninstall_activity_manager_consumer::PackageUninstallLockedTaskSource;
use native_package_service::{
    activity_manager_consumer::{
        ApplicationBindPackageFactsSource, ApplicationBindPackageProjection,
        ApplicationBindPackageQuery,
    },
    domain_verification_consumer::{
        PackageDomainVerificationEffectsSource, PackageDomainVerificationLegacyStatusAdapter,
        PackageDomainVerificationLifecycleAdapter,
        PackageDomainVerificationLifecycleEvent as PackageDomainLifecycleEvent,
        PackageDomainVerificationPermissionSource, PackageDomainVerificationTimeoutSource,
    },
    NativeApplicationArtifact, NativeRoleLegacyPackageAdapter, PackageBootPreflight,
    PackageDomainSetIdSource, PackageDomainVerificationSettingsParticipant,
    PackageFreeStorageInstaller, PackageFreeStorageSettingsSource, PackageMutationLock,
    PackageRuntimePermissionGrantSnapshot,
    PackageRuntimePermissionGrantStateConsumer, PackageRuntimePermissionIdentity,
    PackageSnapshotAuthority, PackageList, PackageListObserver,
    PackageSystemDataLoaderRemovalPackageCallbacksEndpoint, PackageSystemServerCoreInputs,
    UnpublishedNativePackageOwner, PACKAGE_NATIVE_SERVICE_NAME, PACKAGE_SERVICE_NAME,
};
use native_package_state::{
    abi::{AbiBitness, PackageProcessInstructionSetKind as PackageInstructionSetKind},
    resources::{FrameworkPackageConfig, FrameworkResources, FrameworkRoleResources},
};
use native_permission_controller_one_time::controller_manager::{
    NativeOneTimePermissionControllerManager, NativeRuntimePermissionControllerManagerFactory,
    RuntimePermissionControllerManagerClient,
};
use native_permission_manager::owner::{
    PermissionPackageIdentity, PermissionPersistenceScheduler,
    PermissionRuntimePermissionGrantSnapshot, PermissionRuntimePermissionPersistenceProjection,
};
use native_permission_manager::PermissionActivityManagerAdapter;
use native_permission_manager::{
    checker_service::PERMISSION_CHECKER_SERVICE_NAME,
    legacy_service::LEGACY_PERMISSION_SERVICE_NAME,
    manager_service::PERMISSIONMGR_SERVICE_NAME,
    owner::RuntimePermissionControllerManager,
    permission_policy::{NativePermissionPolicyDependencies, NativePermissionPolicyService},
    system_server::{
        NativePermissionControllerTimeoutSink, NativePermissionSystemServerComposition,
        NativePermissionSystemServerDependencies, PermissionDomainVerificationProjection,
        PermissionKillUidAuthority, RuntimePermissionControllerManagerFactory,
    },
};
use native_permission_one_time_runtime::one_time::NativeOneTimeAlarmSource;
use crate::permission_packageinstaller_adapter::NativePackageInstallerPermissionEnvironment;
use native_framework::native_app_compat_callbacks::install_app_compat_callbacks;
use native_platform_compat_runtime::{
    CompatAuthority, NativePlatformCompatSystemServerComposition, PLATFORM_COMPAT_SERVICE,
};
use crate::power_stats_service::lifecycle::{
    PowerStatsLifecycleDependencies, PowerStatsServiceLifecycle,
};
use native_role_client::{
    RoleHoldersChangedListener,
};
use native_role_service::{
    NativeRolePackageLifecycleAdapter, NativeRoleSystemServerComposition,
    NativeRoleSystemServerDependencies, NativeRoleUserLifecycleAdapter, RolePackageLifecycleEvent,
    RoleUserLifecycleEvent, ROLE_SERVICE_NAME,
};
use native_role_state::{
    RoleLegacyPackageSource, RoleLegacyResourceSource, RoleLegacySecureSettingsSource,
};
use native_framework::native_runtime_abi::boot_runtime_abi_facts;
use native_service_thread::ServiceThread;
use native_settings_client::{
    NativeDeviceConfigClient, NativeDeviceConfigValue,
};
use native_settings_provider_storage_cache_reserve_device_config::NativeStorageCacheReserveDeviceConfigProjection;
use native_staging_apex_endpoint::ApexdStagingEndpoint;
use native_staging_checkpoint_endpoint::StorageManagerStagingCheckpointEndpoint;
use native_staging_manager::{NativeStagingManager, NativeStagingManagerBootDependencies};
use native_staging_package_installer_adapter::NativeStagingManagerPackageInstallerAdapter;
use native_storage_packageinstaller_install_volume::{
    NativePackageFreeStorageSource, NativePackageInstallerInstallVolumeStorageDependencies,
    NativePackageInstallerInstallVolumeStorageSource, NativePackageInstallerStageAllocator,
    StorageLowFullReserveSettingsSource,
};
use native_storage_process::packageinstaller_stage::PackageInstallerStageAuthority;
use native_storage_process::{
    ExternalStorageServiceEndSessionRequest, ExternalStorageServiceResetFailureKiller,
    ExternalStorageSessionResetAttachmentReceipt, NativeExternalStorageSessionResetBinder,
    ProcessStorageConfig, ProcessStorageSnapshotAdapter, StorageManagerProductionComposition,
    StorageManagerProductionDependencies,
    StorageManagerScreenObserver, StorageManagerScreenObserverSource,
    StorageManagerUserStorageVoldProducer,
};
use crate::storage_stats_service::{StorageStatsDependencies, StorageStatsService};
use native_framework::native_strictmode_activitythread_adapter::NativeStrictModeContentProviderStartupPolicy;
use native_framework::native_strictmode_runtime::{
    NativeStrictMode, NativeStrictModeThreadPolicy, NativeStrictModeThreadPolicyConfiguration,
};
use native_system_config::{android_system_config, SystemConfig};
use crate::system_config_service::SystemConfigLifecycle;
use native_system_config_backup_transport_adapter::SystemConfigBackupTransportAllowlistSource;
use crate::system_config_packageinstaller_adapter::SystemConfigPackageInstallerEnvironmentSource;
use native_system_server_runtime::SystemServerRuntime;
use native_system_service::{
    SystemServerInitFuture, SystemServerInitThreadPool, SystemService, SystemServiceManager,
    TargetUser, TargetUserSource, PHASE_ACTIVITY_MANAGER_READY, PHASE_BOOT_COMPLETED,
    PHASE_LOCK_SETTINGS_READY, PHASE_SYSTEM_SERVICES_READY, PHASE_DEVICE_SPECIFIC_SERVICES_READY,
};
use native_framework::native_telephony_manager_current_path::NativeTelephonyManagerCurrentPath;
use crate::telephony_registry_permission_policy::NativeTelephonyRegistryPermissionPolicyOwner;
use native_textclassifier_icons_provider::NativeIconsContentProviderHostFactory;
use crate::usb_port_current_path::NativeUsbPortCurrentPathOwner;
use native_user_broadcast_payload::{decode_user_broadcast_extras, ACTION_USER_REMOVED};
use native_user_client::UserSnapshotAuthority;
use native_user_service::{
    compose_native_user, NativeUserAuthority, NativeUserPermissionAdapter,
    NativeUserRestrictionEffects, NativeUserRuntimeEnvironment, NativeUserVoiceInteractionBridge,
    PreparedUserRegistry, UserAuthorityInputs,
};
use native_user_state::{
    ApplicationRestrictionsStore, SystemConfigUserTypePackages, UserProductConfig, UserStore,
    UserSystemPackageInstaller,
};
use watchdog_integration::{register_reboot_receiver, SystemServerWatchdogActivityManager,
    SystemServerWatchdogEffects};
use native_usage_stats_service::{UsageStatsService, UsageStatsSystemService};
use crate::ui_mode::UiModeLifecycle;
use crate::twilight_service::TwilightLifecycle;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use once_cell::sync::OnceCell;

use data_loader_integration::{
    DataLoaderActiveServicesBridge, DataLoaderPackageResolverBridge, IncrementalServiceOwner,
    SystemServerDataLoaderDiagnostics,
};
use device_policy_constants_observer::DevicePolicyConstantsObserver;
use device_policy_integration::{
    DevicePolicyAccountCompatibilityBridge, DevicePolicyActivityManagerOwnerBridge,
    DevicePolicyActivityTaskManagerOwnerBridge, DevicePolicyAppOpsManagementBridge,
    DevicePolicyAppOpsResetCrossProfileBridge, DevicePolicyCrossProfileDefaults,
    DevicePolicyMatchedBootPhaseEffects, DevicePolicyPackageOwnerBridge, DevicePolicyUserStartSource,
    DevicePolicyRecoveryIdentity, DevicePolicyRecoveryRoles, DevicePolicyRecoveryUsers,
    DevicePolicyRecoveryEnginePolicies,
    DevicePolicyRegisteredReceiver, DevicePolicySetupContentObserver, DevicePolicyUserOwnerBridge,
};
use package_system_ready_integration::{
    PackageSystemReadyAppsFilterBridge, PackageSystemReadyCarrierAppsBridge,
    PackageSystemReadySettingsBridge,
};
use permission_policy_integration::{
    AppOpsStorageObserverBridge,
    PermissionPolicyDeviceConfigBridge, PermissionPolicyStorageBridge,
    PermissionPolicyAppOpsBridge, PermissionPolicyControllerBridge, PermissionPolicyPackageBridge,
    PermissionPolicyPackageReceiver, PermissionPolicySystemService, PermissionPolicyUserBridge,
    PermissionPolicyActivityTaskBridge, PermissionPolicyAttributeCacheThemeSource,
    PermissionPolicyPackageManagerBridge, PermissionPolicySetupCompleteBridge,
};
use settings_provider_image_integration::{
    SettingsProviderImageDependencies, SettingsProviderImageHostFactory,
};
use telephony_permission_policy_integration::PermissionPolicyTelephonyCurrentPath;

const SIGKILL: i32 = 9;

struct AppOpsPackageUpdatedReceiver(NativeAppOpsPackageAdapter);

impl NativeBroadcastReceiver for AppOpsPackageUpdatedReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult)
        -> Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        // Original extraction order: action, data.getEncodedSchemeSpecificPart(), EXTRA_UID;
        // only then action.equals(REPLACED). Do not decode the URI or reject an empty SSP.
        let action = delivery.intent.action.as_deref();
        let uri = delivery.intent.data_uri.as_deref()
            .ok_or_else(|| "AppOps package update Intent data is null".to_owned())?;
        let uri = native_framework::native_uri::StringUri::parse(uri);
        let package = String::from_utf16(uri.encoded_scheme_specific_part())
            .map_err(|error| error.to_string())?;
        let uid = delivery.intent.extra_uid.unwrap_or(-1);
        let action = action.ok_or_else(|| "AppOps package update Intent action is null".to_owned())?;
        self.0.package_update_received(action, &package, uid as u32).map(|_| ()).map_err(Into::into)
    }
}

struct AppOpsPackagesSuspendedReceiver(NativeAppOpsPackageAdapter);
impl NativeBroadcastReceiver for AppOpsPackagesSuspendedReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult)
        -> Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let uids = delivery.intent.extra_changed_uid_list.as_ref().and_then(|array| array.as_ref());
        let packages = delivery.intent.extra_changed_package_list.as_ref().and_then(|array| array.as_ref());
        self.0.packages_suspension_changed(uids.map(|array| array.as_slice()),
            packages.map(|array| array.as_slice())).map(|_| ()).map_err(Into::into)
    }
}

struct ActivityTaskManagerFrameworkResources {
    resources: Arc<FrameworkResources>,
    context: NativeApplicationContext,
}

struct ActivityManagerSettingsResources(NativeApplicationContext);
impl native_activity_manager_service::boot_finalization::ActivityManagerSettingsResources
    for ActivityManagerSettingsResources {
    fn custom_user_switch_ui(&self) -> Result<bool, String> {
        self.0.system_context_boolean(system_server_resource_ids::CONFIG_CUSTOMUSERSWITCHUI)
    }
    fn max_running_users(&self) -> Result<i32, String> {
        self.0.context_integer(system_server_resource_ids::CONFIG_MULTIUSERMAXRUNNINGUSERS)
    }
    fn delay_user_data_locking(&self) -> Result<bool, String> {
        self.0.system_context_boolean(system_server_resource_ids::CONFIG_MULTIUSERDELAYUSERDATALOCKING)
    }
    fn apps_not_reporting_crashes(&self) -> Result<String, String> {
        self.0.system_context_string(system_server_resource_ids::CONFIG_APPSNOTREPORTINGCRASHES)
    }
}

struct ActivityManagerBatteryStatsSystemReadyBridge(Arc<NativeBatteryStatsDeviceIdleOwner>);
impl ActivityManagerBatteryStatsSystemReadyEndpoint for ActivityManagerBatteryStatsSystemReadyBridge {
    fn on_system_ready(&self) { self.0.on_system_ready(); }
    fn note_event(&self, code: i32, name: &str, uid: i32) -> Result<(), String> {
        self.0.note_event(code, Some(name), uid).map_err(|error| error.to_string())
    }
}

struct ActivityManagerBatteryStatsResetBridge {
    profiler: Arc<native_activity_manager_runtime::oom_adj_profiler::OomAdjProfiler>,
    app_profiler: Arc<native_activity_manager_runtime::app_profiler::AppProfiler>,
    broadcasts: OnceCell<native_activity_manager_runtime::broadcast::BroadcastQueueAuthority>,
}
impl native_battery_stats_device_idle::BatteryStatsResetCallback
    for ActivityManagerBatteryStatsResetBridge {
    fn battery_needs_cpu_update(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.app_profiler.update_cpu_stats();
        Ok(())
    }
    fn battery_stats_reset(&self) -> Result<(), String> {
        self.profiler.battery_stats_reset();
        Ok(())
    }
    fn battery_send_broadcast(&self, intent: native_framework::native_intent::Intent)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let queue = self.broadcasts.get().ok_or_else(|| {
            native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "Native AMS BatteryCallback queue has not been paired"))
        })?;
        queue.send_broadcast_from_battery_stats(intent)
            .map(|_| ()).map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }
}

struct ActivityManagerSystemUserBootBridge(Arc<NativeUserAuthority>);
struct ActivityManagerPreBootPackageBridge(native_package_service::NativePreBootPackageAdapter);

impl native_activity_manager_runtime::user_bridge::UserControllerPreBootPackageSource
    for ActivityManagerPreBootPackageBridge
{
    fn query_pre_boot_receivers(&self, user_id: u32)
        -> Result<Vec<native_framework::native_intent::ComponentName>, native_framework::native_handler_runtime::CallbackFailure> {
        self.0.query_pre_boot_receivers(user_id)
    }
}

struct ActivityManagerUserUnlockBridge {
    services: Arc<native_system_service::SystemServiceManager>,
    users: Arc<NativeUserAuthority>,
    activity_tasks: Arc<native_activity_task_manager::ActivityTaskManagerAuthority>,
    packages: PackageSnapshotAuthority,
    activity_thread: Arc<NativeSystemActivityThread>,
    query_restart_receivers: Mutex<Vec<NativeRegisteredReceiver>>,
}

// Original UserController.Injector.startUserWidgets Runnable. This contains
// the acquired LocalService reference and user, not another Widget owner.
struct AppWidgetUnlockTask {
    service: Arc<crate::appwidget_service::AppWidgetServiceImpl>,
    user: i32,
}
struct AppWidgetUnlockDispatcher;
impl native_framework::native_handler_runtime::TypedEventDispatcher<AppWidgetUnlockTask> for AppWidgetUnlockDispatcher {
    fn dispatch(&self, _: AppWidgetUnlockTask) { unreachable!("actual Runnable uses the fallible body"); }
    fn try_dispatch(&self, task: AppWidgetUnlockTask)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        task.service.handle_user_unlocked(task.user)
    }
}

impl native_activity_manager_runtime::user_controller::UserControllerUnlockEffects
    for ActivityManagerUserUnlockBridge
{
    fn is_runtime_restarted(&self) -> bool {
        self.services.is_runtime_restarted()
    }
    fn is_first_boot_or_upgrade(&self) -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let package_failure = |error: String| native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error));
        Ok(self.packages.is_first_boot().map_err(package_failure)?
            || self.packages.is_device_upgrading().map_err(package_failure)?)
    }
    fn user_unlock_title(&self) -> Result<Vec<u16>, native_framework::native_handler_runtime::CallbackFailure> {
        let title = self.activity_thread.application_context()
            .context_string_classified(system_server_resource_ids::ANDROID_START_TITLE)
            .map_err(|mut error| match error.original.take() {
                Some(original) => native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
                        .with_local_exception(original)),
                None => native_framework::native_handler_runtime::CallbackFailure::new(error),
            })?;
        Ok(title.to_utf16_vec())
    }
    fn log_user_lifecycle_event(&self, user_id: i32, event: i32, state: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.users.user_journey_logger().log_user_lifecycle_event(user_id, event, state);
        Ok(())
    }
    fn unlock_user_key_if_unsecured(&self, user_id: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        native_framework::native_lock_pattern_utils::unlock_user_key_if_unsecured(user_id)
    }
    fn on_before_unlock_user(&self, user_id: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.users.on_before_unlock_user(user_id)
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }
    fn on_user_unlocking(&self, user_id: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.services.on_user_unlocking(user_id as u32)
            .map_err(|error| unsafe {
                native_framework::native_handler_runtime::CallbackFailure::from_uncaught(
                    error.into_init_task_error().exception().clone_failure())
            })
    }
    fn load_user_recents(&self, user_id: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.activity_tasks.load_recent_tasks_for_user(user_id)
    }
    fn on_user_unlocked(&self, user_id: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.services.on_user_unlocked(user_id as u32)
            .map_err(|error| unsafe {
                native_framework::native_handler_runtime::CallbackFailure::from_uncaught(
                    error.into_init_task_error().exception().clone_failure())
            })
    }
    fn on_user_completed_event(&self, user_id: i32, flags: u32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.services.on_user_completed_event(user_id as u32, flags)
            .map_err(|error| unsafe {
                native_framework::native_handler_runtime::CallbackFailure::from_uncaught(
                    error.into_init_task_error().exception().clone_failure())
            })
    }
    fn package_partitions_fingerprint(&self)
        -> Result<String, native_framework::native_handler_runtime::CallbackFailure> {
        self.users.package_partitions_fingerprint()
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }
    fn on_user_logged_in(&self, user_id: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.users.on_user_logged_in(user_id)
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }
    fn make_initialized(&self, user_id: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.users.make_initialized(native_user_service::UserCaller {
            uid: binder::ThreadState::get_calling_uid(),
            pid: binder::ThreadState::get_calling_pid(),
        }, user_id).map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }
    fn start_user_widgets(&self, user_id: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::{CallbackToken, HandlerError};
        // Same nullable LocalServices reference is captured BEFORE the original
        // FgThread.post. The service, not a later lookup, survives in the task.
        let Some(service) = crate::appwidget_service::AppWidgetServiceImpl::local_service()
            else { return Ok(()); };
        let foreground = native_fg_thread::FgThread::process_shared().map_err(CallbackFailure::new)?;
        let handler = foreground.handler().typed(Arc::new(AppWidgetUnlockDispatcher));
        match handler.send_delayed(AppWidgetUnlockTask { service, user: user_id }, 0,
            MessageOptions { callback_token: Some(CallbackToken::new()), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original post Boolean ignored.
            Err(HandlerError::CallbackFailed(original)) => Err(original),
            Err(original) => Err(CallbackFailure::new(original)),
        }
    }
    fn report_boot_completed_elapsed_if_needed(&self, user_id: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if user_id != 0 || self.services.is_runtime_restarted() { return Ok(()); }
        let package_failure = |error: String| native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error));
        if self.packages.is_first_boot().map_err(package_failure)?
            || self.packages.is_device_upgrading().map_err(package_failure)? {
            return Ok(());
        }
        native_framework::native_framework_stats_log_boot_client::framework_boot_completed(
            native_framework::native_handler_runtime::elapsed_realtime_millis() as i64);
        Ok(())
    }
}

impl native_activity_manager_service::boot_finalization::ActivityManagerQueryRestartRegistrationEndpoint
    for ActivityManagerUserUnlockBridge
{
    fn register_query_restart_receiver(&self, receiver: Box<dyn NativeBroadcastReceiver>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let mut filter = IntentFilter::default();
        filter.add_action("android.intent.action.QUERY_PACKAGE_RESTART");
        filter.add_data_scheme("package");
        let context = self.activity_thread.application_context();
        // Context's default scheduler is this same ActivityThread main Handler. Retain the
        // registration, but do not hold its storage mutex across Context/Binder callbacks.
        let (registration, _sticky) = self.activity_thread.register_receiver(Some(receiver),
            ReceiverRegistrationSpec {
                filter,
                package_name: context.package_name(),
                feature_id: context.attribution_tag().map(str::to_owned),
                receiver_id: None,
                required_permission: None,
                user_id: context.registration_user_id(),
                flags: 0,
            }).map_err(|error| error.into_callback_failure())?;
        if let Some(registration) = registration {
            self.query_restart_receivers.lock().unwrap_or_else(|error| error.into_inner())
                .push(registration);
        }
        // The original caller ignores the returned sticky Intent; it is not a readiness gate.
        Ok(())
    }
}

impl native_activity_manager_service::boot_finalization::ActivityManagerBootPhaseEndpoint
    for ActivityManagerUserUnlockBridge
{
    fn start_boot_completed_phase(&self, timing: &mut native_timings_trace_and_slog::TimingsTraceAndSlog)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.services.start_boot_phase(timing, native_system_service::PHASE_BOOT_COMPLETED)
            .map_err(|error| error.into_init_task_error().into_callback_failure())
    }
}

impl native_activity_manager_service::boot_finalization::ActivityManagerCheckpointCommitEndpoint
    for ActivityManagerUserUnlockBridge
{
    fn commit_changes(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        native_framework::native_install_location_utils::get_storage_manager()?.commit_changes()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }
}

impl native_activity_manager_service::boot_finalization::ActivityManagerBootPowerEndpoint
    for ActivityManagerUserUnlockBridge
{
    fn reboot(&self, reason: &str) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // AMS obtains its own Context-cached manager only inside the commit catch branch.
        // Do not preflight Power while attaching boot lifecycle dependencies.
        let manager = self.activity_thread.application_context().power_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let manager = manager.ok_or_else(||
            native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("PowerManager is null"))))?;
        manager.reboot(reason)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }
}

struct ActivityManagerBootAnimationRegistrar(
    Arc<crate::window_manager::WindowManagerService>,
);
struct ActivityManagerBootAnimationCallback(
    Arc<dyn native_activity_manager_service::boot_finalization::ActivityManagerBootAnimationCompletionEndpoint>,
);
impl crate::window_manager::WindowManagerBootAnimationComplete
    for ActivityManagerBootAnimationCallback
{
    fn kill_pids_for_surface(&self, pids: &[i32], reason: Option<&str>, secure: bool)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        self.0.kill_pids_for_surface(pids, reason, secure)
    }
    fn boot_animation_complete(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // WMS invokes AMS synchronously on its original caller thread. Preserve the actual
        // lifecycle error for WMS's catch boundary; no Handler hop or synthetic RemoteException.
        self.0.boot_animation_complete().map_err(
            native_activity_manager_service::boot_finalization::ActivityManagerBootLifecycleError::into_callback_failure)
    }
}
impl native_activity_manager_service::boot_finalization::ActivityManagerBootAnimationCompletionRegistrar
    for ActivityManagerBootAnimationRegistrar
{
    fn attach_boot_animation_completion_endpoint(&self,
        endpoint: Arc<dyn native_activity_manager_service::boot_finalization::ActivityManagerBootAnimationCompletionEndpoint>,
    ) -> Result<(), String> {
        self.0.attach_boot_animation_completion(Arc::new(ActivityManagerBootAnimationCallback(endpoint)))
    }
}

struct ActivityManagerUserKeyStateBridge;
impl native_activity_manager_runtime::user_controller::UserControllerKeyStateSource
    for ActivityManagerUserKeyStateBridge
{
    fn is_user_key_unlocked(&self, user_id: u32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        // UserController uses StorageManager's process-shared static manager, including
        // its original absent-service and RemoteException behavior.
        native_framework::native_storage_manager_client::is_user_key_unlocked(user_id as i32)
    }
}

impl ActivityManagerSystemUserBootEndpoint for ActivityManagerSystemUserBootBridge {
    fn headless_system_user_mode(&self) -> Result<bool, String> {
        self.0.headless_system_user_mode()
            .ok_or_else(|| "UserManagerService system user 0 is missing".to_owned())
    }
    fn on_system_user_visibility_changed(&self, visible: bool) -> Result<(), String> {
        self.0.on_system_user_visibility_changed(visible).map_err(|error| error.to_string())
    }
}

impl ActivityTaskManagerResourcesSource for ActivityTaskManagerFrameworkResources {
    fn recents_component_name(&self) -> Result<String, String> {
        self.resources
            .ensure_current()
            .map_err(|error| error.to_string())?;
        Ok(self.resources.recents_component_name().to_owned())
    }
    fn has_visible_recent_tasks(&self) -> Result<bool, String> {
        self.context.system_context_boolean(system_server_resource_ids::CONFIG_HASRECENTS)
    }
    fn visible_recent_task_limits(&self, mode: RecentTasksResourceMode)
        -> Result<(i32, i32), String> {
        let (minimum, maximum) = match mode {
            RecentTasksResourceMode::LowRam => (
                system_server_resource_ids::CONFIG_MINNUMVISIBLERECENTTASKS_LOWRAM,
                system_server_resource_ids::CONFIG_MAXNUMVISIBLERECENTTASKS_LOWRAM),
            RecentTasksResourceMode::Grid => (
                system_server_resource_ids::CONFIG_MINNUMVISIBLERECENTTASKS_GRID,
                system_server_resource_ids::CONFIG_MAXNUMVISIBLERECENTTASKS_GRID),
            RecentTasksResourceMode::Default => (
                system_server_resource_ids::CONFIG_MINNUMVISIBLERECENTTASKS,
                system_server_resource_ids::CONFIG_MAXNUMVISIBLERECENTTASKS),
        };
        let minimum = self.context.context_integer(minimum)?;
        let maximum = self.context.context_integer(maximum)?;
        Ok((minimum, maximum))
    }
    fn active_task_duration_hours(&self) -> Result<i32, String> {
        self.context.context_integer(system_server_resource_ids::CONFIG_ACTIVETASKDURATIONHOURS)
    }
}

struct ActivityTaskManagerAssistBinder {
    _binder: binder::SpIBinder,
}

impl ActivityTaskManagerAssistService for ActivityTaskManagerAssistBinder {}

struct ActivityTaskManagerAssistSource;

struct UserControllerRecentsBridge(Arc<ActivityTaskManagerAuthority>);

impl native_activity_manager_runtime::user_controller::UserControllerRecentsSource
    for UserControllerRecentsBridge
{
    fn is_caller_recents(&self, calling_uid: u32) -> Result<bool, String> {
        let calling_uid = i32::try_from(calling_uid).map_err(|error| error.to_string())?;
        self.0.is_caller_recents(calling_uid).map_err(|error| error.to_string())
    }
}

impl ActivityTaskManagerAssistServiceSource for ActivityTaskManagerAssistSource {
    fn current_service(&self) -> Result<Option<Arc<dyn ActivityTaskManagerAssistService>>, CallbackFailure> {
        // AssistUtils calls Java ServiceManager.getService: the shared Frame owner
        // preserves its cache, checkService lookup and RemoteException-only catch.
        Ok(native_framework::native_framework_service_manager::get_service_original("voiceinteraction")?.map(|binder| {
            let service: Arc<dyn ActivityTaskManagerAssistService> =
                Arc::new(ActivityTaskManagerAssistBinder { _binder: binder });
            service
        }))
    }
}

/// VrController always performs this LocalServices lookup at ATMS systemReady, even on a
/// product that does not start VrManagerService. A non-null result needs the VR owner's
/// listener table; it must never be converted into a fabricated null service.
struct ActivityTaskManagerVrSource;
impl ActivityTaskManagerVrServiceSource for ActivityTaskManagerVrSource {
    fn current_service(&self) -> Result<Option<Arc<dyn ActivityTaskManagerVrService>>, String> {
        let service = native_framework::native_local_services::LocalService::get(
            "com.android.server.vr.VrManagerInternal");
        if service.is_some() {
            Err("VrManagerInternal is published but its native listener client is not connected".to_owned())
        } else {
            Ok(None)
        }
    }
}

struct ActivityTaskManagerPackageBridge {
    snapshot: PackageSnapshotAuthority,
    observers: Arc<PackageSystemDataLoaderRemovalPackageCallbacksEndpoint>,
}

struct ActivityTaskManagerPackageRemovedBridge {
    observer: Arc<dyn ActivityTaskManagerPackageRemovedObserver>,
}

impl PackageListObserver for ActivityTaskManagerPackageRemovedBridge {
    fn on_package_removed(&self, package_name: &str, uid: i32) -> Result<(), String> {
        self.observer.on_package_removed(package_name, uid)
    }
}

struct ActivityTaskManagerPackageRegistration {
    observers: Arc<PackageSystemDataLoaderRemovalPackageCallbacksEndpoint>,
    list: Arc<PackageList>,
}

impl ActivityTaskManagerPackageListRegistration for ActivityTaskManagerPackageRegistration {}

impl Drop for ActivityTaskManagerPackageRegistration {
    fn drop(&mut self) {
        self.observers.remove_package_list_observer(&self.list);
    }
}

impl ActivityTaskManagerPackageSource for ActivityTaskManagerPackageBridge {
    fn has_system_feature(&self, name: &str) -> Result<bool, String> {
        self.snapshot.activity_task_manager_has_system_feature(name)
    }

    fn application_uid_including_uninstalled_disabled(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String> {
        self.snapshot
            .activity_task_manager_application_uid_including_uninstalled_disabled(
                package_name,
                user_id,
            )
    }

    fn register_package_list(
        &self,
        observer: Arc<dyn ActivityTaskManagerPackageRemovedObserver>,
    ) -> Result<
        (
            Vec<String>,
            Box<dyn ActivityTaskManagerPackageListRegistration>,
        ),
        String,
    > {
        let observer: Arc<dyn PackageListObserver> =
            Arc::new(ActivityTaskManagerPackageRemovedBridge { observer });
        let list = self.observers.get_package_list(Some(observer))?;
        let package_names = list.package_names().to_vec();
        Ok((
            package_names,
            Box::new(ActivityTaskManagerPackageRegistration {
                observers: Arc::clone(&self.observers),
                list,
            }),
        ))
    }
}

const DEVICE_CONFIG_NAMESPACE_WINDOW_MANAGER: &str = "window_manager";
const ASM_TOASTS_ENABLED_KEY: &str = "ActivitySecurity__asm_toasts_enabled";
const ASM_RESTRICTIONS_ENABLED_KEY: &str = "ActivitySecurity__asm_restrictions_enabled";
const ASM_EXEMPTED_PACKAGES_KEY: &str = "ActivitySecurity__asm_exempted_packages";

use native_device_config_read::NativeDeviceConfigListenerRegistration;
use native_device_config_system_server::SystemServerDeviceConfig;

struct ActivityTaskManagerDeviceConfigBridge {
    client: SystemServerDeviceConfig,
}

struct ActivityTaskManagerDeviceConfigRegistrationBridge {
    _registration: NativeDeviceConfigListenerRegistration,
}

impl ActivityTaskManagerDeviceConfigRegistration
    for ActivityTaskManagerDeviceConfigRegistrationBridge
{
}

impl ActivityTaskManagerDeviceConfigSource for ActivityTaskManagerDeviceConfigBridge {
    fn initialize(
        &self,
        executor: HandlerExecutor,
        listener: Arc<dyn ActivityTaskManagerDeviceConfigListener>,
    ) -> Result<
        (
            ActivitySecurityModelConfig,
            Box<dyn ActivityTaskManagerDeviceConfigRegistration>,
        ),
        String,
    > {
        // API-34 initializes all three static ASM fields before registering the namespace
        // listener. Keep that observable ordering even though a concurrent change in this narrow
        // interval can consequently be observed only by a later callback, just as in AOSP.
        let initial = read_activity_security_model_config(&self.client)?;
        let callback_client = self.client.clone();
        let registration = self
            .client
            .register_namespace_listener(
                DEVICE_CONFIG_NAMESPACE_WINDOW_MANAGER,
                Arc::new(executor),
                Arc::new(move |_| {
                    let config = read_activity_security_model_config(&callback_client)
                        .unwrap_or_else(|error| {
                            // This callback runs on Context's main executor. API-34 does not catch
                            // SecurityException/owner runtime failures from updateFromDeviceConfig,
                            // so retaining stale security state would create a false-ready path.
                            fatal(format_args!(
                                "ATMS ASM DeviceConfig callback failed: {error}"
                            ))
                        });
                    listener.on_properties_changed(config);
                }),
            )
            .map_err(|error| format!("register ATMS ASM DeviceConfig listener: {error}"))?;
        Ok((
            initial,
            Box::new(ActivityTaskManagerDeviceConfigRegistrationBridge {
                _registration: registration,
            }),
        ))
    }
}

fn read_activity_security_model_config(
    client: &SystemServerDeviceConfig,
) -> Result<ActivitySecurityModelConfig, String> {
    // Preserve ActivitySecurityModelFeatureFlags.updateFromDeviceConfig's call order.
    let toasts_enabled = read_activity_security_model_int(client, ASM_TOASTS_ENABLED_KEY)?;
    let restrictions_enabled =
        read_activity_security_model_int(client, ASM_RESTRICTIONS_ENABLED_KEY)?;
    let exempted_packages =
        read_activity_security_model_property(client, ASM_EXEMPTED_PACKAGES_KEY)?
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|package_name| !package_name.is_empty())
            .map(str::to_owned)
            .collect();
    Ok(ActivitySecurityModelConfig {
        toasts_enabled,
        restrictions_enabled,
        exempted_packages,
    })
}

fn read_activity_security_model_int(
    client: &SystemServerDeviceConfig,
    name: &str,
) -> Result<i32, String> {
    let Some(raw) = read_activity_security_model_property(client, name)? else {
        return Ok(0);
    };
    match raw.parse::<i32>() {
        Ok(value) => Ok(value),
        Err(_) => {
            log::error!(
                "Parsing integer failed for {}:{}",
                DEVICE_CONFIG_NAMESPACE_WINDOW_MANAGER,
                name
            );
            Ok(0)
        }
    }
}

// Original SystemServer.startContentCaptureService. Evaluate the real Settings.Config value
// and, unless explicitly true, the live Context resource. Missing Native startup is never an
// excuse to fabricate a false guard. Only the approved core diagnosis can defer an enabled
// service together with its AMS callback; normal execution fails at the missing start body.
fn start_content_capture_usage_provider(context: &NativeApplicationContext,
    config: &SystemServerDeviceConfig, activity: &ActivityManagerRuntime,
    core_diagnostic: bool) -> Result<(), CallbackFailure> {
    use native_framework::{native_binder_death::failure::status_to_callback_failure,
        native_log_output as output, native_trace_client as trace};
    let setting = match config.read_property("content_capture", "service_explicitly_enabled")
        .map_err(status_to_callback_failure)? {
        NativeDeviceConfigValue::Present(value) => value,
        NativeDeviceConfigValue::Absent => None,
    };
    let explicitly_enabled = if let Some(setting) = setting.as_deref()
        .filter(|setting| !setting.eq_ignore_ascii_case("default")) {
        if setting.eq_ignore_ascii_case("true") {
            output::debug_record(output::SYSTEM, "SystemServer",
                "ContentCaptureService explicitly enabled by DeviceConfig");
            true
        } else {
            output::debug_record(output::SYSTEM, "SystemServer",
                "ContentCaptureService explicitly disabled by DeviceConfig");
            // Original field stays at its actual constructor null; no producer is claimed.
            activity.set_content_capture_manager(None);
            return Ok(());
        }
    } else { false };
    if !explicitly_enabled && context.context_string_classified(
        system_server_resource_ids::CONFIG_DEFAULTCONTENTCAPTURESERVICE)
        .map_err(|mut error| match error.original.take() {
            Some(original) => status_to_callback_failure(
                binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
                    .with_local_exception(original)),
            None => CallbackFailure::new(error),
        })?.is_empty() {
        output::debug_record(output::SYSTEM, "SystemServer",
            "ContentCaptureService disabled because resource is not overlaid");
        activity.set_content_capture_manager(None);
        return Ok(());
    }
    output::debug_record(output::SYSTEM, "SystemServerTiming", "StartContentCaptureService");
    trace::trace_begin(1 << 19, Some("StartContentCaptureService"));
    if !core_diagnostic {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "ContentCaptureManagerService original enabled startup/provider is not implemented")));
    }
    output::warning_record(output::SYSTEM, "SystemServer",
        "CORE DIAGNOSTIC: enabled ContentCaptureManagerService startup/provider and activity callbacks explicitly deferred; NOT equivalent startup or complete activity release");
    activity.defer_content_capture_for_core_diagnostic();
    trace::trace_end(1 << 19);
    Ok(())
}

// Original unconditional StartVoiceRecognitionManager, including its onStart provider.
// FEATURE_VOICE_RECOGNIZERS and absence of a Native owner are not null/false guard evidence.
fn start_voice_usage_provider(activity: &ActivityManagerRuntime, core_diagnostic: bool)
    -> Result<(), CallbackFailure> {
    use native_framework::{native_log_output as output, native_trace_client as trace};
    output::debug_record(output::SYSTEM, "SystemServerTiming", "StartVoiceRecognitionManager");
    trace::trace_begin(1 << 19, Some("StartVoiceRecognitionManager"));
    if !core_diagnostic {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "VoiceInteractionManagerService original startup/provider is not implemented")));
    }
    output::warning_record(output::SYSTEM, "SystemServer",
        "CORE DIAGNOSTIC: VoiceRecognitionManager startup/provider and activity-destroyed callback explicitly deferred; NOT equivalent startup or complete activity release");
    activity.defer_voice_for_core_diagnostic();
    trace::trace_end(1 << 19);
    Ok(())
}

fn read_activity_security_model_property(
    client: &SystemServerDeviceConfig,
    name: &str,
) -> Result<Option<String>, String> {
    match client.read_property(DEVICE_CONFIG_NAMESPACE_WINDOW_MANAGER, name) {
        Ok(NativeDeviceConfigValue::Present(value)) => Ok(value),
        Ok(NativeDeviceConfigValue::Absent) => Ok(None),
        // Settings.NameValueCache returns an empty map after RemoteException, so the Java
        // DeviceConfig getters use their supplied defaults. Permission and owner runtime
        // exceptions remain observable and must not be collapsed into missing data.
        Err(status)
            if status.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED
                && status.transaction_error() != binder::StatusCode::PERMISSION_DENIED =>
        {
            Ok(None)
        }
        Err(status) => Err(format!(
            "read {DEVICE_CONFIG_NAMESPACE_WINDOW_MANAGER}:{name}: {status}"
        )),
    }
}

/// Adapter for the original ConfigInfrastructure Lifecycle, not another service owner.
struct DeviceConfigLifecycleSystemService {
    owner: native_device_config_init_lifecycle::Lifecycle,
}

impl SystemService for DeviceConfigLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.deviceconfig.DeviceConfigInit$Lifecycle"
    }

    fn on_start(&self) -> Result<(), String> {
        self.owner.on_start_typed().map_err(|error| error.to_string())
    }

    fn on_start_typed(&self) -> Result<(), native_system_service::SystemServicePhaseFailure> {
        self.owner.on_start_typed().map_err(native_system_service::SystemServicePhaseFailure::Original)
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.owner.on_boot_phase_typed(phase).map_err(|error| error.to_string())
    }

    fn on_boot_phase_typed(&self, phase: i32)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        self.owner.on_boot_phase_typed(phase).map_err(native_system_service::SystemServicePhaseFailure::Original)
    }
}

/// Original JobScheduler SystemService registration; phase dispatch stays with the same
/// SystemServiceManager and the same owner that publishes the jobscheduler Binder.
struct JobSchedulerLifecycleSystemService {
    owner: Arc<native_job_store::JobSchedulerService>,
}

impl SystemService for JobSchedulerLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.job.JobSchedulerService"
    }

    fn on_start(&self) -> Result<(), String> {
        self.owner.on_start().map_err(|error| error.to_string())
    }

    fn on_start_typed(&self) -> Result<(), native_system_service::SystemServicePhaseFailure> {
        self.owner.on_start().map_err(|error|
            native_system_service::SystemServicePhaseFailure::Original(error.into_callback_failure()))
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.on_boot_phase_typed(phase).map_err(|error| match error {
            native_system_service::SystemServicePhaseFailure::Diagnostic(message) => message,
            native_system_service::SystemServicePhaseFailure::Original(original) => original.to_string(),
        })
    }

    fn on_boot_phase_typed(&self, phase: i32)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        let result = match phase {
            PHASE_LOCK_SETTINGS_READY => self.owner.on_phase_480(),
            PHASE_SYSTEM_SERVICES_READY => self.owner.on_phase_500(),
            native_system_service::PHASE_THIRD_PARTY_APPS_CAN_START => self.owner.on_phase_600(),
            _ => Ok(()),
        };
        result.map_err(|error|
            native_system_service::SystemServicePhaseFailure::Original(error.into_callback_failure()))
    }

    fn on_user_starting(&self, user: &TargetUser) -> Result<(), String> {
        self.owner.on_user_starting(user_id_i32(user, "JobScheduler user start")?);
        Ok(())
    }

    fn on_user_stopping(&self, user: &TargetUser) -> Result<(), String> {
        self.owner.on_user_stopping(user_id_i32(user, "JobScheduler user stopping")?);
        Ok(())
    }

    fn on_user_completed_event_typed(&self, _user: &TargetUser,
        event: native_system_service::UserCompletedEventType)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        self.owner.on_user_completed_event(event.includes_user_starting(), event.includes_user_unlocked())
            .map_err(|error| native_system_service::SystemServicePhaseFailure::Original(
                error.into_callback_failure()))
    }
}

/// Host lifecycle adapter only; construction, initialization and publication stay in NMS.
struct NotificationLifecycleSystemService {
    owner: Arc<crate::notification_manager_service::NotificationManagerServiceProduction>,
    settings: native_framework::native_content_settings_client::NativeSettingsIntClient,
    device_config: SystemServerDeviceConfig,
    quota_boot_state: Arc<dyn native_count_quota_tracker::QuotaBootState>,
}

impl SystemService for NotificationLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.notification.NotificationManagerService"
    }

    fn on_start(&self) -> Result<(), String> {
        self.owner.on_start(self.settings.clone(), self.device_config.clone(),
            self.quota_boot_state.clone())
            .map_err(|failure| failure.to_string())
    }

    fn on_start_typed(&self) -> Result<(), native_system_service::SystemServicePhaseFailure> {
        self.owner.on_start(self.settings.clone(), self.device_config.clone(),
            self.quota_boot_state.clone())
            .map_err(native_system_service::SystemServicePhaseFailure::Original)
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.owner.on_boot_phase(phase).map_err(|failure| failure.to_string())
    }

    fn on_boot_phase_typed(&self, phase: i32)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        self.owner.on_boot_phase(phase)
            .map_err(native_system_service::SystemServicePhaseFailure::Original)
    }

    fn on_user_unlocked(&self, user: &TargetUser) -> Result<(), String> {
        self.on_user_unlocked_typed(user).map_err(|error| match error {
            native_system_service::SystemServicePhaseFailure::Diagnostic(message) => message,
            native_system_service::SystemServicePhaseFailure::Original(error) => error.to_string(),
        })
    }

    fn on_user_unlocked_typed(&self, user: &TargetUser)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        let user_id = user_id_i32(user, "NMS user unlock")
            .map_err(native_system_service::SystemServicePhaseFailure::Diagnostic)?;
        self.owner.on_user_unlocked(user_id)
            .map_err(native_system_service::SystemServicePhaseFailure::Original)
    }
}

// The class remains in service-appsearch.jar. This is only its original
// SystemServer/SSM lifecycle attachment, not a second service or registry.
struct AppSearchLifecycleSystemService {
    owner: native_appsearch_manager_service::AppSearchModuleLifecycle,
}
fn appsearch_phase_failure(error: CallbackFailure)
    -> native_system_service::SystemServicePhaseFailure {
    if native_framework::native_throwable_sdk::borrowed_readout(&error)
        .map_or(false, |view| !view.context.is_null()) {
        native_system_service::SystemServicePhaseFailure::Original(error)
    } else {
        native_system_service::SystemServicePhaseFailure::Diagnostic(error.to_string())
    }
}
impl SystemService for AppSearchLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.appsearch.AppSearchModule$Lifecycle"
    }
    fn on_start(&self) -> Result<(), String> {
        self.owner.on_start().map_err(|error| error.to_string())
    }
    fn on_start_typed(&self) -> Result<(), native_system_service::SystemServicePhaseFailure> {
        self.owner.on_start().map_err(appsearch_phase_failure)
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.owner.on_boot_phase(phase).map_err(|error| error.to_string())
    }
    fn on_boot_phase_typed(&self, phase: i32)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        self.owner.on_boot_phase(phase).map_err(appsearch_phase_failure)
    }
    fn on_user_unlocking(&self, user: &TargetUser) -> Result<(), String> {
        self.owner.on_user_unlocking(user_id_i32(user, "AppSearch user unlocking")?,
            user.to_string()).map_err(|error| error.to_string())
    }
    fn on_user_unlocking_typed(&self, user: &TargetUser)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        let id = user_id_i32(user, "AppSearch user unlocking")
            .map_err(native_system_service::SystemServicePhaseFailure::Diagnostic)?;
        self.owner.on_user_unlocking(id, user.to_string()).map_err(appsearch_phase_failure)
    }
    fn on_user_stopping(&self, user: &TargetUser) -> Result<(), String> {
        self.owner.on_user_stopping(user_id_i32(user, "AppSearch user stopping")?)
            .map_err(|error| error.to_string())
    }
    fn on_user_stopping_typed(&self, user: &TargetUser)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        let id = user_id_i32(user, "AppSearch user stopping")
            .map_err(native_system_service::SystemServicePhaseFailure::Diagnostic)?;
        self.owner.on_user_stopping(id).map_err(appsearch_phase_failure)
    }
}

struct PowerLifecycleSystemService {
    owner: native_power::NativePowerSystemServer,
}

/// The original StorageStatsService.Lifecycle is registered before its onStart constructs the
/// Binder owner. Keep its one mService reference on that same lifecycle object; an onStart error
/// is reported by SystemServer's original catch without manufacturing a successful service.
struct StorageStatsLifecycleSystemService {
    dependencies: Mutex<Option<StorageStatsDependencies>>,
    service: Mutex<Option<Arc<StorageStatsService>>>,
}

impl SystemService for StorageStatsLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.usage.StorageStatsService$Lifecycle"
    }

    fn on_start(&self) -> Result<(), String> {
        self.on_start_typed().map_err(|error| format!("{error:?}"))
    }

    fn on_start_typed(&self) -> Result<(), native_system_service::SystemServicePhaseFailure> {
        use native_system_service::SystemServicePhaseFailure;
        let dependencies = self.dependencies.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take().ok_or_else(|| SystemServicePhaseFailure::Diagnostic(
                "StorageStats Lifecycle.onStart called twice".to_owned()))?;
        let service = StorageStatsService::construct(dependencies).map_err(|error| match error {
            crate::storage_stats_service::StorageStatsFailure::Diagnostic(message) =>
                SystemServicePhaseFailure::Diagnostic(message),
            crate::storage_stats_service::StorageStatsFailure::Original(original) =>
                SystemServicePhaseFailure::Original(original),
        })?;
        *self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(Arc::clone(&service));
        service.publish_binder_service().map_err(SystemServicePhaseFailure::Diagnostic)
    }
}

/// SystemServer supplies AppHibernation's in-process IActivityManager edge from the one AMS
/// BroadcastQueue. The AMS service layer owns Binder exception mapping and policy decisions.
struct AppHibernationActivityManagerBridge {
    queue: BroadcastQueueAuthority,
}

impl AppHibernationActivityManager for AppHibernationActivityManagerBridge {
    fn broadcast_intent_with_feature(&self, intent: native_framework::native_intent::Intent,
        required_permissions: &[String], user_id: i32) -> binder::Result<()> {
        native_activity_manager_service::broadcast_intent_for_app_hibernation(
            &self.queue, intent, required_permissions, user_id)
    }
}

/// Exactly one AppHibernationService constructed at its original SystemServer slot, retained by
/// SystemServiceManager across phase-500/1000 and user lifecycle dispatch. No host-owned state
/// machine, executor or listener replaces the original owner.
struct AppHibernationLifecycleSystemService {
    owner: Arc<AppHibernationService>,
    device_config: SystemServerDeviceConfig,
    main_executor: HandlerExecutor,
}

impl SystemService for AppHibernationLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.apphibernation.AppHibernationService"
    }

    fn on_start(&self) -> Result<(), String> { self.owner.start() }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        match phase {
            PHASE_SYSTEM_SERVICES_READY => self.owner.system_services_ready(
                self.device_config.clone(), self.main_executor.clone()),
            PHASE_BOOT_COMPLETED => self.owner.boot_completed(),
            _ => Ok(()),
        }
    }

    fn on_user_unlocking(&self, user: &TargetUser) -> Result<(), String> {
        self.owner.on_user_unlocking(user_id_i32(user, "AppHibernation unlocking")?)
    }

    fn on_user_stopping(&self, user: &TargetUser) -> Result<(), String> {
        self.owner.on_user_stopping(user_id_i32(user, "AppHibernation stopping")?);
        Ok(())
    }
}

/// The BatteryService constructor requires the original Context/AMS ShutdownActivity edge even
/// though the normal recovery battery state never takes that branch. Activity launch admission
/// is not yet part of this core diagnostic; retain an explicit error instead of reporting a
/// shutdown launch as successful or manufacturing a second Activity owner.
struct UnavailableBatteryShutdownActivityClient;

impl BatteryShutdownActivityClient for UnavailableBatteryShutdownActivityClient {
    fn request_shutdown(
        &self,
        reason: BatteryShutdownReason,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Err(Box::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!(
                "BatteryService ShutdownActivity launch is not attached in core recovery diagnostic ({reason:?})"
            ),
        )))
    }
}

impl SystemService for PowerLifecycleSystemService {
    fn name(&self) -> &'static str { "com.android.server.power.PowerManagerService" }
    fn on_start(&self) -> Result<(), String> {
        self.owner.publish_binder_service().map_err(|error| error.to_string())?;
        self.owner.publish_local_service().map_err(|error| error.to_string())?;
        self.owner.register_watchdog().map_err(|error| error.to_string())?;
        Ok(())
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        if phase == PHASE_SYSTEM_SERVICES_READY {
            return self.owner.system_services_ready().map_err(|error| error.to_string());
        }
        if phase == native_system_service::PHASE_THIRD_PARTY_APPS_CAN_START {
            return self.owner.third_party_apps_can_start().map_err(|error| error.to_string());
        }
        if phase == native_system_service::PHASE_BOOT_COMPLETED {
            return self.owner.boot_completed().map_err(|error| error.to_string());
        }
        Ok(())
    }
    fn on_boot_phase_typed(&self, phase: i32)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        let result = match phase {
            PHASE_SYSTEM_SERVICES_READY => self.owner.system_services_ready(),
            native_system_service::PHASE_THIRD_PARTY_APPS_CAN_START =>
                self.owner.third_party_apps_can_start(),
            native_system_service::PHASE_BOOT_COMPLETED => self.owner.boot_completed(),
            _ => return Ok(()),
        };
        result.map_err(|error| native_system_service::SystemServicePhaseFailure::Original(
            error.into_callback_failure()))
    }
}

struct PackageInstallerLifecycleSystemService {
    owner: Arc<UnpublishedNativePackageInstallerOwner>,
}

impl SystemService for PackageInstallerLifecycleSystemService {
    fn name(&self) -> &'static str {
        "PackageInstaller"
    }

    fn on_start(&self) -> Result<(), String> {
        Ok(())
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        match phase {
            PHASE_ACTIVITY_MANAGER_READY => self.owner.on_activity_manager_ready(),
            PHASE_BOOT_COMPLETED => self.owner.on_boot_completed(),
            _ => Ok(()),
        }
    }
}

/// The API-34 `DevicePolicyManagerService.Lifecycle` boundary.
///
/// Publication, boot phases and user callbacks stay on one SystemService instance.  The adapter
/// delegates to the one recovered DPMS authority and owns no policy state or replacement queue.
struct DevicePolicyLifecycleSystemService {
    owner: Arc<NativeDevicePolicySystemServerComposition>,
    users: NativeDevicePolicyUserLifecycleAdapter,
}

/// API-34 ContentService lifecycle for the observer authority reached before SyncManager exists.
/// The Binder is published from `onStart`; later notify owners remain attached at their own
/// phases and are not a publication prerequisite for observer registration.
struct ContentLifecycleSystemService {
    binder: binder::Strong<dyn INativeContentService>,
    /// The same ContentService-owned late notify edge used by getSyncManager().  The
    /// SystemService phase callback must enter this edge; it must not construct a second
    /// SyncManager or silently skip phase 550.
    notify_effects: Arc<ContentNotifyEffectsAttachment>,
}

/// Original UsbService lifecycle slice needed by DPMS. Construction stays on the shared boot
/// pool and port callbacks stay on android.fg; no additional thread or host-owned USB state is
/// introduced.
struct UsbPortLifecycleSystemService {
    owner: Arc<NativeUsbPortCurrentPathOwner>,
    start_future: Mutex<Option<SystemServerInitFuture>>,
    activity_manager_phase_future: Mutex<Option<SystemServerInitFuture>>,
}

impl UsbPortLifecycleSystemService {
    fn new(owner: Arc<NativeUsbPortCurrentPathOwner>) -> Self {
        Self {
            owner,
            start_future: Mutex::new(None),
            activity_manager_phase_future: Mutex::new(None),
        }
    }
}

impl SystemService for UsbPortLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.usb.UsbService$Lifecycle"
    }

    fn on_start(&self) -> Result<(), String> {
        let owner = Arc::clone(&self.owner);
        let future =
            SystemServerInitThreadPool::submit("UsbService$Lifecycle#onStart", move || {
                owner.connect().map_err(Into::into)
            })
            .map_err(|error| error.to_string())?;
        let mut slot = self
            .start_future
            .lock()
            .map_err(|_| "USB lifecycle start-future lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("USB lifecycle started more than once".to_owned());
        }
        *slot = Some(future);
        Ok(())
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        match phase {
            PHASE_ACTIVITY_MANAGER_READY => {
                let start = self
                    .start_future
                    .lock()
                    .map_err(|_| "USB lifecycle start-future lock is poisoned".to_owned())?
                    .take()
                    .ok_or_else(|| "USB phase 550 arrived without its start task".to_owned())?;
                let owner = Arc::clone(&self.owner);
                // UsbService.Lifecycle submits this phase to the same original init pool.
                // Waiting on system main here changes the ordering of subsequent services.
                let ready = SystemServerInitThreadPool::submit(
                    "UsbService$Lifecycle#onBootPhase",
                    move || {
                        start.wait("UsbService$Lifecycle#onStart")?;
                        owner.system_ready().map_err(Into::into)
                    },
                )
                .map_err(|error| error.to_string())?;
                *self.activity_manager_phase_future.lock().map_err(|_| {
                    "USB lifecycle activity-manager-phase lock is poisoned".to_owned()
                })? = Some(ready);
            }
            PHASE_BOOT_COMPLETED => {
                self.activity_manager_phase_future
                    .lock()
                    .map_err(|_| {
                        "USB lifecycle activity-manager-phase lock is poisoned".to_owned()
                    })?
                    .take()
                    .ok_or_else(|| "USB phase 1000 arrived without its phase 550 task".to_owned())?
                    .wait("UsbService$Lifecycle#onBootPhase")
                    .map_err(|error| error.to_string())?;
                // The DeviceManager bootCompleted consumer is still a pending attachment;
                // this existing Port-only slice does not imply complete UsbService readiness.
            }
            _ => {}
        }
        Ok(())
    }
}

impl SystemService for ContentLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.content.ContentService$Lifecycle"
    }

    fn on_start(&self) -> Result<(), String> {
        native_framework::native_framework_service_manager::add_service("content", self.binder.as_binder())
            .map_err(|error| format!("publishing content failed: {error}"))
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.notify_effects
            .on_boot_phase(phase)
            .map_err(|error| format!("ContentService onBootPhase({phase}) failed: {error}"))
    }

    fn on_user_starting(&self, user: &TargetUser) -> Result<(), String> {
        self.notify_effects
            .on_start_user(user_id_i32(user, "ContentService user start")?)
            .map_err(|error| format!("ContentService onUserStarting failed: {error}"))
    }

    fn on_user_unlocking(&self, user: &TargetUser) -> Result<(), String> {
        self.notify_effects
            .on_unlock_user(user_id_i32(user, "ContentService user unlocking")?)
            .map_err(|error| format!("ContentService onUserUnlocking failed: {error}"))
    }

    fn on_user_unlocking_typed(&self, user: &TargetUser)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        let user_id = user_id_i32(user, "ContentService user unlocking")
            .map_err(native_system_service::SystemServicePhaseFailure::Diagnostic)?;
        self.notify_effects.on_unlock_user(user_id)
            .map_err(|error| native_system_service::SystemServicePhaseFailure::Original(
                error.into_callback_failure()))
    }

    fn on_user_stopping(&self, user: &TargetUser) -> Result<(), String> {
        self.notify_effects
            .on_stop_user(user_id_i32(user, "ContentService user stopping")?)
            .map_err(|error| format!("ContentService onUserStopping failed: {error}"))
    }
}

impl SystemService for DevicePolicyLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.devicepolicy.DevicePolicyManagerService$Lifecycle"
    }

    fn on_start(&self) -> Result<(), String> {
        let binder = self.owner.unpublished_binder()?;
        native_framework::native_framework_service_manager::add_service("device_policy", binder.as_binder())
            .map_err(|error| format!("publishing device_policy failed: {error}"))?;
        self.owner.publication_complete()
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.on_boot_phase_typed(phase).map_err(|error| match error {
            native_system_service::SystemServicePhaseFailure::Diagnostic(message) => message,
            native_system_service::SystemServicePhaseFailure::Original(original) => original.to_string(),
        })
    }

    fn on_boot_phase_typed(&self, phase: i32)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        self.owner.system_ready(phase).map_err(|error| match error
            .downcast::<native_framework::native_handler_runtime::CallbackFailure>() {
            Ok(original) =>
                native_system_service::SystemServicePhaseFailure::Original(*original),
            Err(diagnostic) => native_system_service::SystemServicePhaseFailure::Diagnostic(
                diagnostic.to_string()),
        })
    }

    fn on_user_starting(&self, user: &TargetUser) -> Result<(), String> {
        self.on_user_starting_typed(user).map_err(|error| match error {
            native_system_service::SystemServicePhaseFailure::Diagnostic(message) => message,
            native_system_service::SystemServicePhaseFailure::Original(original) => original.to_string(),
        })
    }

    fn on_user_starting_typed(&self, user: &TargetUser)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        if user.is_pre_created() {
            return Ok(());
        }
        self.users
            .on_user_starting(user_id_i32(user, "DevicePolicy start")
                .map_err(native_system_service::SystemServicePhaseFailure::Diagnostic)?)
            .map_err(|error| match error
                .downcast::<native_framework::native_handler_runtime::CallbackFailure>() {
                Ok(original) => native_system_service::SystemServicePhaseFailure::Original(*original),
                Err(diagnostic) => native_system_service::SystemServicePhaseFailure::Diagnostic(
                    diagnostic.to_string()),
            })
    }

    fn on_user_unlocking(&self, user: &TargetUser) -> Result<(), String> {
        self.on_user_unlocking_typed(user).map_err(|error| match error {
            native_system_service::SystemServicePhaseFailure::Diagnostic(message) => message,
            native_system_service::SystemServicePhaseFailure::Original(original) => original.to_string(),
        })
    }

    fn on_user_unlocking_typed(&self, user: &TargetUser)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        if user.is_pre_created() { return Ok(()); }
        let id = user_id_i32(user, "DevicePolicy unlocking")
            .map_err(native_system_service::SystemServicePhaseFailure::Diagnostic)?;
        self.users.on_user_unlocking(id).map_err(|original|
            native_system_service::SystemServicePhaseFailure::Original(
                native_framework::native_binder_death::failure::status_to_callback_failure(original)))
    }

    fn on_user_unlocked(&self, user: &TargetUser) -> Result<(), String> {
        self.on_user_unlocked_typed(user).map_err(|error| match error {
            native_system_service::SystemServicePhaseFailure::Diagnostic(message) => message,
            native_system_service::SystemServicePhaseFailure::Original(original) => original.to_string(),
        })
    }

    fn on_user_unlocked_typed(&self, user: &TargetUser)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        if user.is_pre_created() { return Ok(()); }
        let id = user_id_i32(user, "DevicePolicy unlocked")
            .map_err(native_system_service::SystemServicePhaseFailure::Diagnostic)?;
        self.users.on_user_unlocked(id).map_err(|original|
            native_system_service::SystemServicePhaseFailure::Original(
                native_framework::native_binder_death::failure::status_to_callback_failure(original)))
    }

    fn on_user_stopping(&self, user: &TargetUser) -> Result<(), String> {
        if user.is_pre_created() {
            return Ok(());
        }
        self.users
            .on_user_stopping(user_id_i32(user, "DevicePolicy stopping")?)
            .map_err(|error| format!("DevicePolicy user stopping failed: {error:?}"))
    }
}

fn user_id_i32(user: &TargetUser, operation: &str) -> Result<i32, String> {
    i32::try_from(user.user_id()).map_err(|_| {
        format!(
            "{operation} user ID {} exceeds Android range",
            user.user_id()
        )
    })
}

extern "C" {
    fn getuid() -> u32;
    fn getgid() -> u32;
    fn getpid() -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
    fn _exit(status: i32) -> !;
    fn native_sensorservice_hidl_start();
    fn native_sensorservice_aidl_start();
    fn native_system_server_start_hidl_services();
    fn native_system_server_start_stats_services();
    fn native_system_server_start_memtrack_proxy();
}

fn fatal(message: impl std::fmt::Display) -> ! {
    // SystemServer boot failures must reach the original system log even before any optional
    // Rust logger is configured. This stateless Slog output does not invent a crash report.
    native_framework::native_log_output::error(
        native_framework::native_log_output::SYSTEM,
        "SystemServer",
        &format!("FATAL EXCEPTION: main: Native SystemServer: {message}"),
    );
    unsafe {
        let _ = kill(getpid(), SIGKILL);
        _exit(10)
    }
}

/// SystemServer.run's outer StartServices catch retains the original Throwable for the
/// launcher's Thread exit. Slog's Throwable overload writes one SYSTEM record.
fn pend_start_services_callback_failure(failure: native_framework::native_handler_runtime::CallbackFailure) {
    // Reuse the existing shared lease conversion, including diagnostic-only failures that
    // have no Throwable readout. Never turn a missing readout into success or a new cause.
    let error = native_system_service::SystemServerInitTaskError::from_callback_failure(
        failure.to_string(), failure);
    pend_start_services_failure(error.exception().clone_failure());
}

// Constructor/start-fact failures and the final StrictMode/Looper tail are outside
// SystemServer.run's StartServices catch. Transfer the original failure to the same
// attached Thread's outer exit without a service-start banner or another Throwable.
fn pend_run_tail_callback_failure(failure: native_framework::native_handler_runtime::CallbackFailure) {
    let error = native_system_service::SystemServerInitTaskError::from_callback_failure(
        failure.to_string(), failure);
    unsafe { native_thread_client::pend_uncaught(error.exception().clone_failure()); }
}

// Representation of run939–953's one original try/finally. The timing instance is also
// passed directly into AMS; no Handler, cloned timing state, or additional scope is made.
struct StartServicesTrace {
    timing: native_timings_trace_and_slog::TimingsTraceAndSlog,
    active: bool,
}
impl StartServicesTrace {
    fn new() -> Result<Self, native_framework::native_handler_runtime::CallbackFailure> {
        Ok(Self { timing: native_timings_trace_and_slog::TimingsTraceAndSlog::new()?,
            active: false })
    }
    fn begin(&mut self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // traceBegin is inside the original try: even its failure reaches the finally.
        self.active = true;
        self.timing.trace_begin("StartServices")
    }
    fn finish(&mut self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // The finally is attempted once. Its escaping failure must not trigger a retry.
        self.active = false;
        self.timing.trace_end()
    }
}
impl Drop for StartServicesTrace {
    fn drop(&mut self) {
        if self.active {
            // Reached typed startup returns have already executed the original catch/log.
            // A finally failure replaces that pending exception, outside the catch.
            if let Err(failure) = self.finish() { pend_run_tail_callback_failure(failure); }
        }
    }
}

// SystemServer.run955: retain StrictMode's existing process policy owner and original
// null-ApplicationInfo defaults. Only ART class/heap/reflection detections are excluded by
// that owner; URI, CloseGuard, network policy and unsafe-Intent registration remain real.
fn install_system_server_vm_defaults()
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    use native_framework::native_strictmode_runtime::{
        NativeStrictModeBuildVariant, NativeStrictModeSystemServerFacts,
        NativeStrictModeVmError, NativeStrictModeVmPolicyConfiguration,
        NativeStrictModeActivityManagerPenaltySink,
    };
    let kind = native_framework::native_build_time::build_type().map_err(CallbackFailure::new)?;
    let variant = match kind.as_str() {
        "user" => NativeStrictModeBuildVariant::User,
        "userdebug" => NativeStrictModeBuildVariant::Userdebug,
        "eng" => NativeStrictModeBuildVariant::Eng,
        _ => NativeStrictModeBuildVariant::Other,
    };
    // Preserve Build.IS_USER's short-circuit before reading the live disable property.
    let disabled = variant == NativeStrictModeBuildVariant::User
        || native_framework::native_system_properties::get_boolean(
            "persist.sys.strictmode.disable", false).map_err(CallbackFailure::new)?;
    let cleartext = !disabled
        && matches!(variant, NativeStrictModeBuildVariant::Userdebug | NativeStrictModeBuildVariant::Eng)
        && native_framework::native_system_properties::get_boolean(
            "persist.sys.strictmode.clear", false).map_err(CallbackFailure::new)?;
    let defaults = NativeStrictMode::compute_system_server_vm_default(
        NativeStrictModeSystemServerFacts::new(unsafe { getuid() }, 0, 10_000,
            variant, disabled, cleartext).map_err(CallbackFailure::new)?)
        .map_err(CallbackFailure::new)?;
    NativeStrictMode::install_process_vm_policy(
        NativeStrictModeVmPolicyConfiguration::with_dropbox_route(
            defaults.vm_policy(), Arc::new(NativeStrictModeActivityManagerPenaltySink)))
        .map_err(|error| {
            // The same original Binder exception escapes setVmPolicy; the policy and
            // CloseGuard publication before it are not rolled back.
            let status = match &error {
                NativeStrictModeVmError::NetworkPolicy(status)
                | NativeStrictModeVmError::ActivityManagerRegistration(status) =>
                    Some(status.as_ref()),
                _ => None,
            };
            match status.and_then(native_framework::native_binder_death::failure::uncaught_exception) {
                // This acquires the producer's existing LocalException lease while the
                // original Arc-held Status is live; no Status or Throwable is copied.
                Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                // Missing original readout stays unavailable. Keep the same owner error
                // (including its Arc<Status>) instead of inventing a Throwable category.
                None => CallbackFailure::new(error),
            }
        })
}

// Original SystemServer.run957–965. Both Package facts come from the same PMS owner;
// runtime restart and first boot retain their original short-circuit evaluation order.
fn report_system_server_ready_elapsed(
    services: &SystemServiceManager, packages: &PackageSnapshotAuthority,
) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    let package_failure = |message: String| CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Other, message));
    if !(services.is_runtime_restarted()
        || packages.is_first_boot().map_err(package_failure)?
            || packages.is_device_upgrading().map_err(package_failure)?) {
        let elapsed = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
        native_framework::native_framework_stats_log_boot_client::system_server_ready(elapsed);
        if elapsed > 60_000 {
            native_framework::native_log_wtf::wtf_message(
                native_framework::native_log_wtf::SYSTEM, "SystemServerTiming",
                &format!("SystemServer init took too long. uptimeMillis={elapsed}"))
                .map_err(|failure| failure.into_callback_failure())?;
        }
    }
    Ok(())
}

// The User constructor's classified Resource/Log errors retain their allocating owner.
// This is only the SystemServer catch adapter, not another exception or output owner.
fn pend_user_product_config_failure(error: native_user_state::UserProductConfigLoadError) {
    if let Some(status) = error.original_status() {
        pend_start_services_callback_failure(
            native_framework::native_binder_death::failure::status_to_callback_failure(status));
    } else {
        // Keep the complete original Log primary/suppressed result in its owner Arc lease.
        // No Throwable readout is exposed by that output producer; use the existing Runtime
        // error carrier and explicit unavailable-readout diagnostic, not new C callbacks.
        pend_start_services_callback_failure(native_framework::native_handler_runtime::CallbackFailure::new(error));
    }
}

fn pend_start_services_failure(mut failure: native_thread_client::UncaughtFailure) {
    native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
        "******************************************");
    if failure.readout.context.is_null() {
        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
            "************ Failure starting system services: original Throwable readout unavailable");
    } else {
        match unsafe { native_framework::native_log_stack_trace::get_stack_trace_string(Some(failure.readout)) } {
            Ok(stack) => {
                let tag: Vec<u16> = "System".to_utf16_vec();
                let mut text: Vec<u16> =
                    "************ Failure starting system services\n".to_utf16_vec();
                text.extend(stack);
                native_framework::native_log_println::println_buffer(native_framework::native_log_output::SYSTEM, 6, &tag, &text);
            }
            Err(logging_failure) => {
                // A real failure in the catch's logger replaces the pending exception.
                unsafe {
                    failure.error.destroy.expect("original boot exception owner")(
                        failure.error.payload);
                }
                failure = native_thread_client::output_failure_to_uncaught(logging_failure);
            }
        }
    }
    unsafe { native_thread_client::pend_uncaught(failure); }
}

/// SystemServer.reportWtf keeps each caught boot callback failure separate and continues.
fn report_boot_wtf(operation: &str, cause: &str) {
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemServer",
        "***********************************************");
    native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "SystemServer",
        &format!("BOOT FAILURE {operation}"), Some(cause));
}

// Original reportWtf(msg, Throwable) for the normal DMS catch. The producer's
// original cause stays resident through Log/RuntimeInit; no diagnostic String
// becomes a substitute Throwable. A failure inside reportWtf escapes its catch.
fn report_boot_original(operation: &str, original: CallbackFailure) -> Result<(), CallbackFailure> {
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
        "SystemServer", "***********************************************");
    let Some(cause) = native_framework::native_throwable_sdk::retained_cause(&original) else {
        return Err(original);
    };
    if cause.readout.context.is_null() {
        if let Some(release) = cause.release { unsafe { release(cause.context); } }
        return Err(original);
    }
    unsafe { native_framework::native_log_wtf::wtf_exception(
        native_framework::native_log_wtf::SYSTEM, "SystemServer", &format!("BOOT FAILURE {operation}"), cause) }
        .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
    Ok(())
}

/// Original final StartSystemUI slot of startOtherServices, after AMS.systemReady
/// and LockSettingsInternal.onThirdPartyAppsStarted.
fn start_system_ui(
    context: &native_framework::native_context_sdk::Context,
    window_manager: &crate::window_manager::WindowManagerService,
) -> Result<(), CallbackFailure> {
    use native_framework::native_intent::component_reference::ComponentReference;
    use native_framework::native_trace_client::{trace_begin, trace_end};
    const TRACE_TAG_SYSTEM_SERVER: u64 = 1 << 19;
    const FLAG_DEBUG_TRIAGED_MISSING: i32 = 0x100;
    const USER_SYSTEM: i32 = 0;

    trace_begin(TRACE_TAG_SYSTEM_SERVER, Some("StartSystemUI"));
    let result = (|| {
        let package = native_package_manager_internal_client::PackageManagerInternal::get()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let intent = native_intent_sdk::Intent::new()?;
        let component = package.system_ui_service_component()
            .map_err(native_framework::native_system_resources_client::ResourceReadError::into_callback_failure)?
            .map(|component| unsafe {
                native_component_name_sdk::ComponentName::from_owned_reference(
                    ComponentReference::from_utf16_name(&component).into_reference())
            });
        intent.set_component(component.as_ref())?;
        intent.add_flags(FLAG_DEBUG_TRIAGED_MISSING)?;
        context.start_service_as_user(&intent, USER_SYSTEM)?;
        window_manager.on_system_ui_started()
    })();
    if let Err(original) = result {
        report_boot_original("starting System UI", original)?;
    }
    trace_end(TRACE_TAG_SYSTEM_SERVER);
    Ok(())
}

/// PermissionManager's narrow asynchronous UID-kill target over AMS's one ProcessList owner.
/// Permission owns the identity-clear and PermissionManager-thread hop; this bridge neither
/// selects processes nor mirrors AMS lifecycle state.
struct PermissionKillUidBridge {
    processes: Arc<ActivityManagerProcessOwner>,
}

/// PackageManager's narrow view of the one process-shared mature Installer owner.
///
/// Package retains the API-34 cache-reclamation order and flags. This bridge carries no
/// readiness, cache policy, or installd connection of its own.
struct PackageFreeStorageInstallerBridge {
    installer: Arc<NativeInstaller>,
}

impl PackageFreeStorageInstaller for PackageFreeStorageInstallerBridge {
    fn free_cache(
        &self,
        volume_uuid: Option<&str>,
        target_free_bytes: i64,
        flags: i32,
    ) -> Result<(), String> {
        self.installer
            .free_cache(volume_uuid, target_free_bytes, flags)
    }
}

/// Zero-state delegation from Permission mutations to Package Settings' sole physical
/// runtime-permission persistence owner.
struct PackageRuntimePermissionPersistenceBridge {
    package: PackageSnapshotAuthority,
}

// PackageSender invalidates the same Framework cache used by User.updateUserIds. Keep this
// dependency adapter in the host so Framework UserPackage never imports the Package service.
struct PackageUserPackageCacheInvalidator;

impl native_package_service::PackageSystemDataLoaderUserPackageCacheInvalidator
    for PackageUserPackageCacheInvalidator
{
    fn remove_from_cache(&self, user_id: u32, package_name: &str) -> Result<(), String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| "Package user ID exceeds Android signed range".to_owned())?;
        native_framework::native_user_package::remove_from_cache(user_id, package_name);
        Ok(())
    }
}

impl PermissionPersistenceScheduler for PackageRuntimePermissionPersistenceBridge {
    fn schedule_write(&self, user_id: u32) -> Result<(), String> {
        self.package.schedule_runtime_permissions_write(user_id)
    }

    fn write_sync(
        &self,
        user_id: u32,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.package.write_runtime_permissions_sync(user_id)
    }

    fn ensure_recovered(
        &self,
        user_id: u32,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.package.ensure_runtime_permissions_recovered(user_id)
    }

    fn cancel_user(&self, user_id: u32) -> Result<(), String> {
        self.package.cancel_runtime_permissions_user(user_id)
    }
}

/// Zero-state type join from Package Settings' generation-bound callbacks to Permission's live
/// grant/flag authority. The bridge retains no Package identities, grant rows, or generation.
struct PermissionRuntimePermissionGrantStateBridge {
    permission: PermissionRuntimePermissionPersistenceProjection,
}

impl PermissionRuntimePermissionGrantStateBridge {
    fn identities(
        identities: &[PackageRuntimePermissionIdentity],
    ) -> Result<Vec<PermissionPackageIdentity>, String> {
        identities
            .iter()
            .map(|identity| match identity.shared_user_name() {
                Some(shared_user_name) => PermissionPackageIdentity::shared(
                    identity.package_name(),
                    identity.app_id(),
                    shared_user_name,
                ),
                None => {
                    PermissionPackageIdentity::package(identity.package_name(), identity.app_id())
                }
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())
    }
}

impl PackageRuntimePermissionGrantStateConsumer for PermissionRuntimePermissionGrantStateBridge {
    fn snapshot_for_package_generation(
        &self,
        user_id: u32,
        package_generation: u64,
        identities: &[PackageRuntimePermissionIdentity],
    ) -> Result<PackageRuntimePermissionGrantSnapshot, String> {
        let identities = Self::identities(identities)?;
        let snapshot = self
            .permission
            .snapshot_for_package_generation(user_id, package_generation, &identities)
            .map_err(|error| error.to_string())?;
        PackageRuntimePermissionGrantSnapshot::new(
            snapshot.package_generation(),
            snapshot.user_id(),
            snapshot.package_permissions().clone(),
            snapshot.shared_user_permissions().clone(),
        )
    }

    fn apply_for_package_generation(
        &self,
        snapshot: PackageRuntimePermissionGrantSnapshot,
        identities: &[PackageRuntimePermissionIdentity],
        upgrade_from_pre_r: bool,
    ) -> Result<(), String> {
        let identities = Self::identities(identities)?;
        let snapshot = PermissionRuntimePermissionGrantSnapshot::new(
            snapshot.package_generation(),
            snapshot.user_id(),
            snapshot.package_permissions().clone(),
            snapshot.shared_user_permissions().clone(),
        )
        .map_err(|error| error.to_string())?;
        self.permission
            .apply_for_package_generation(snapshot, &identities, upgrade_from_pre_r)
            .map_err(|error| error.to_string())
    }
}

impl PermissionKillUidAuthority for PermissionKillUidBridge {
    fn kill_uid_for_permission_change(
        &self,
        app_id: u32,
        user_id: i32,
        reason: &str,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // PermissionManagerServiceImpl.killUid checks the original shared ActivityManager
        // Singleton each time it is still null. Early PMS callbacks must not call a retained
        // ProcessList before the activity service exists; retain the actual Binder for this call.
        let _activity = match native_framework::native_activity_manager_framework_client::get_service()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
            Some(activity) => activity,
            None => return Ok(()),
        };
        self.processes
            .kill_uid_for_permission_change(app_id, user_id, reason)
    }
}

/// Integration-only type join from Permission's systemReady factory seam to the existing
/// PermissionController process client. It owns no Handler, binding, transport, or restore state.
struct PermissionRuntimeControllerManagerFactoryBridge {
    component_manager: Arc<NativeOneTimePermissionControllerManager>,
}

impl RuntimePermissionControllerManagerFactory for PermissionRuntimeControllerManagerFactoryBridge {
    fn create(
        &self,
        handler: Handler,
    ) -> Result<Arc<dyn RuntimePermissionControllerManager>, String> {
        let client =
            NativeRuntimePermissionControllerManagerFactory::new(self.component_manager.clone())
                .create(handler)?;
        Ok(Arc::new(PermissionRuntimeControllerManagerBridge {
            client,
        }))
    }
}

/// Pure delegation across the framework-owner/app-owner crate direction. Callback identity,
/// executor dispatch, ServiceConnector lifetime, pipes, and target-user checks remain in the
/// PermissionController client.
struct PermissionRuntimeControllerManagerBridge {
    client: Arc<dyn RuntimePermissionControllerManagerClient>,
}

impl RuntimePermissionControllerManager for PermissionRuntimeControllerManagerBridge {
    fn get_runtime_permission_backup(
        &self,
        user_id: u32,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(Vec<u8>) + Send>,
    ) -> Result<(), String> {
        self.client
            .get_runtime_permission_backup(user_id, callback_executor, callback)
    }

    fn stage_and_apply_runtime_permissions_backup(
        &self,
        backup: Vec<u8>,
        user_id: u32,
    ) -> Result<(), String> {
        self.client
            .stage_and_apply_runtime_permissions_backup(backup, user_id)
    }

    fn apply_staged_runtime_permission_backup(
        &self,
        package_name: String,
        user_id: u32,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String> {
        self.client.apply_staged_runtime_permission_backup(
            package_name,
            user_id,
            callback_executor,
            callback,
        )
    }
}

/// AMS's process-local replacement for Permission's Java `UID_REMOVED` receiver.
///
/// AMS owns broadcast ordering and Binder-identity clearing; this bridge only forwards the
/// accepted full UID to the one retained Permission authority.
struct PermissionUidLifecycleBridge {
    permission: PermissionActivityManagerAdapter,
}

/// Integration-only pairing of Storage's concrete reset transport with AMS's one retained
/// ActiveServices attachment.  It owns no service/session policy: both operations revalidate the
/// exact receipts and delegate to the two existing owners.
struct ExternalStorageResetFailureKillerBridge {
    route: Arc<NativeExternalStorageServiceActiveServicesRoute>,
    activity_manager_attachment: NativeExternalStorageServiceResetAttachmentReceipt,
    storage_attachment: ExternalStorageSessionResetAttachmentReceipt,
}

impl ExternalStorageServiceResetFailureKiller for ExternalStorageResetFailureKillerBridge {
    fn reset_attachment_is_current(
        &self,
        receipt: ExternalStorageSessionResetAttachmentReceipt,
    ) -> Result<bool, String> {
        Ok(receipt == self.storage_attachment
            && self
                .route
                .reset_attachment_receipt_is_current(&self.activity_manager_attachment))
    }

    fn kill_after_end_session_failure(
        &self,
        failed_request: &ExternalStorageServiceEndSessionRequest,
    ) -> Result<(), String> {
        self.route
            .kill_external_storage_service_after_reset_failure(
                &self.activity_manager_attachment,
                failed_request,
            )
    }
}

struct StorageActivityTaskManagerScreenObserverSource {
    authority: Arc<ActivityTaskManagerAuthority>,
}

struct StorageActivityTaskManagerScreenObserver {
    observer: Arc<dyn StorageManagerScreenObserver>,
}

impl ActivityTaskManagerScreenObserver for StorageActivityTaskManagerScreenObserver {
    fn on_awake_state_changed(&self, is_awake: bool) -> Result<(), CallbackFailure> {
        self.observer.on_awake_state_changed(is_awake);
        Ok(())
    }

    fn on_keyguard_state_changed(&self, is_showing: bool) -> Result<(), CallbackFailure> {
        // The existing Storage callback remains void and owns its Handler submission.
        // This adapter does not imply its later secure-keyguard path is verified.
        self.observer.on_keyguard_state_changed(is_showing);
        Ok(())
    }
}

impl StorageManagerScreenObserverSource for StorageActivityTaskManagerScreenObserverSource {
    fn register_screen_observer(
        &self,
        observer: Arc<dyn StorageManagerScreenObserver>,
    ) -> Result<(), String> {
        self.authority
            .register_screen_observer(Arc::new(StorageActivityTaskManagerScreenObserver { observer }))
            .map_err(|error| error.to_string())
    }
}

impl native_storage_process::ExternalStorageServiceBindingSource
    for ExternalStorageResetFailureKillerBridge
{
    fn bind_connection(
        &self,
        user_id: u32,
        service: &native_package_service::activity_manager_consumer::PackageExternalStorageServiceFacts,
        handler: &native_framework::native_handler_runtime::Handler,
    ) -> Result<Option<u64>, native_framework::native_handler_runtime::CallbackFailure> {
        self.route
            .bind_external_storage_service(
                &self.activity_manager_attachment,
                native_activity_manager_service::NativeExternalStorageServiceBindingRequest {
                    connection_user_id: user_id,
                    service_user_id: user_id,
                    component: service.component().clone(),
                    resolution_action: service.resolution_action().to_owned(),
                    service_permission: service.service_permission().to_owned(),
                    binding_flags:
                        native_activity_manager_service::EXTERNAL_STORAGE_SERVICE_BIND_FLAGS,
                    package_name: service.package_name().to_owned(),
                    package_app_id: service.package_app_id(),
                },
                handler,
            )
            .map(|receipt| receipt.map(|receipt| receipt.callback_generation()))
    }
}

/// Stateless Integration join over the one live Package receipt source and Storage snapshot.
/// Every query is re-resolved and fully compared; the bridge retains no receipt, generation
/// cache, observer, or mutable authority.
struct ApplicationStorageBridge {
    packages: Arc<dyn ApplicationBindPackageFactsSource>,
    storage: ProcessStorageSnapshotAdapter,
    keys: StorageManagerUserStorageVoldProducer,
}

fn application_storage_isa_kind(
    kind: PackageInstructionSetKind,
) -> ActivityManagerPackageInstructionSetKind {
    match kind {
        PackageInstructionSetKind::SystemDefault => {
            ActivityManagerPackageInstructionSetKind::SystemDefault
        }
        PackageInstructionSetKind::Arm64 => ActivityManagerPackageInstructionSetKind::Arm64,
        PackageInstructionSetKind::Other => ActivityManagerPackageInstructionSetKind::Other,
    }
}

fn application_storage_isa_bitness(
    bitness: AbiBitness,
) -> ActivityManagerPackageInstructionSetBitness {
    match bitness {
        AbiBitness::Bit32 => ActivityManagerPackageInstructionSetBitness::Bit32,
        AbiBitness::Bit64 => ActivityManagerPackageInstructionSetBitness::Bit64,
    }
}

fn application_bind_package_query(
    request: &ActivityManagerApplicationStorageRequest,
) -> ApplicationBindPackageQuery {
    ApplicationBindPackageQuery {
        process_name: request.process_name.clone(),
        package_name: request.package_name.clone(),
        process_uid: request.process_uid,
        package_uid: request.package_uid,
        user_id: request.user_id,
        isolated: request.isolated,
        sdk_sandbox: request.sdk_sandbox,
        expected_package_generation: Some(request.expected_package_generation),
    }
}

fn application_bind_package_query_from_projection(
    projection: &ActivityManagerApplicationStorageProjection,
) -> ApplicationBindPackageQuery {
    ApplicationBindPackageQuery {
        process_name: projection.process_name.clone(),
        package_name: projection.package_name.clone(),
        process_uid: projection.process_uid,
        package_uid: projection.package_uid,
        user_id: projection.user_id,
        isolated: projection.isolated,
        sdk_sandbox: projection.sdk_sandbox,
        expected_package_generation: Some(projection.package_generation),
    }
}

fn package_receipt_matches_application_storage(
    package: &ApplicationBindPackageProjection,
    projection: &ActivityManagerApplicationStorageProjection,
) -> bool {
    package.package_generation == projection.package_generation
        && package.process_name == projection.process_name
        && package.package_name == projection.package_name
        && package.package_volume_uuid == projection.package_volume_uuid
        && package.package_system_app == projection.package_system_app
        && package.package_debuggable == projection.package_debuggable
        && package.application_profileable == projection.package_profileable
        && package.process_uid == projection.process_uid
        && package.package_uid == projection.package_uid
        && package.user_id == projection.user_id
        && package.isolated == projection.isolated
        && package.sdk_sandbox == projection.sdk_sandbox
        && package.loaded_package.shared_uid == projection.package_shared_uid
        && package.loaded_package.base_code_path == projection.package_base_code_path
        && package.loaded_package.split_code_paths == projection.package_split_code_paths
        && (!package.app_data_allowed
            || package.loaded_package.data_dir == projection.data_dir)
        && (!package.app_data_allowed ||
            package.loaded_package.credential_protected_data_dir.as_deref()
                == Some(projection.credential_protected_data_dir.as_str()))
        && (!package.app_data_allowed ||
            package.loaded_package.device_protected_data_dir.as_deref()
                == Some(projection.device_protected_data_dir.as_str()))
        && package.native_runtime_path == projection.package_native_runtime_path
        && package.native_image_path == projection.package_native_image_path
        && package.native_image_id == projection.package_native_image_id
        && package.native_libraries == projection.package_native_libraries
        && package.default_to_device_protected_storage
            == projection.default_to_device_protected_storage
        && package.app_data_allowed == projection.app_data_allowed
        && package.package_selected_instruction_set.instruction_set()
            == projection.package_selected_isa
        && application_storage_isa_kind(package.package_selected_instruction_set.kind())
            == projection.package_selected_isa_kind
        && application_storage_isa_bitness(package.package_selected_instruction_set.bitness())
            == projection.package_selected_isa_bitness
}

impl ActivityManagerApplicationStorageSource for ApplicationStorageBridge {
    fn snapshot_for_bind(
        &self,
        request: &ActivityManagerApplicationStorageRequest,
    ) -> Result<ActivityManagerApplicationStorageProjection, String> {
        let package = self
            .packages
            .resolve_application_bind_package(&application_bind_package_query(request))?;
        if package.package_selected_instruction_set.instruction_set() != request.selected_isa {
            return Err("Package bind receipt does not match AMS selected ISA".to_owned());
        }
        // API-34 attachApplicationLocked reads Package's ApplicationInfo and only
        // StorageManager.isUserKeyUnlocked. It does not wait for vold's boot-completed reset,
        // private-volume replay, or an AppData verification receipt.
        let key_unlocked = self.keys.is_user_key_unlocked(
            i32::try_from(package.user_id).map_err(|_| "bind user ID exceeds Android int")?
        ).map_err(|error| error.to_string())?;
        let storage_generation = self.storage.generation();
        if storage_generation == 0 {
            return Err("Storage owner has no published generation".to_owned());
        }
        if !self
            .packages
            .application_bind_package_is_current(&package)?
            || self.storage.generation() != storage_generation
            || !self
                .packages
                .application_bind_package_is_current(&package)?
        {
            return Err("Package/Storage bind receipt became stale during join".to_owned());
        }
        let (data_dir, credential_protected_data_dir, device_protected_data_dir) =
            if package.app_data_allowed {
                (package.loaded_package.data_dir.clone(),
                 package.loaded_package.credential_protected_data_dir.clone()
                    .ok_or("Package ApplicationInfo has no CE directory")?,
                 package.loaded_package.device_protected_data_dir.clone()
                    .ok_or("Package ApplicationInfo has no DE directory")?)
            } else {
                (String::new(), String::new(), String::new())
            };
        Ok(ActivityManagerApplicationStorageProjection {
            package_native_libraries: package.native_libraries,
            package_network_security: package.network_security,
            package_application_classes: package.application_classes,
            package_application_info_flags: package.application_info_flags,
            package_on_back_invoked_callback_enabled: package.application_on_back_invoked_callback_enabled,
            package_profileable: package.application_profileable,
            package_requires_smallest_width_dp: package.requires_smallest_width_dp,
            package_compatible_width_limit_dp: package.compatible_width_limit_dp,
            package_largest_width_limit_dp: package.largest_width_limit_dp,
            pid: request.pid,
            start_seq: request.start_seq,
            process_name: package.process_name,
            package_name: package.package_name,
            process_uid: package.process_uid,
            package_uid: package.package_uid,
            user_id: package.user_id,
            isolated: package.isolated,
            sdk_sandbox: package.sdk_sandbox,
            package_generation: package.package_generation,
            package_application_info_create_timestamp: package.application_info_create_timestamp,
            package_overlay_paths_present: package.overlay_paths_present,
            package_volume_uuid: package.package_volume_uuid,
            package_system_app: package.package_system_app,
            package_debuggable: package.package_debuggable,
            package_shared_uid: package.loaded_package.shared_uid,
            package_base_code_path: package.loaded_package.base_code_path,
            package_split_code_paths: package.loaded_package.split_code_paths,
            package_base_resource_path: package.base_resource_path,
            package_split_resource_paths: package.split_resource_paths,
            package_shared_library_resource_paths: package.shared_library_resource_paths,
            package_overlay_paths: package.overlay_paths,
            package_base_configuration_split_indices: package.base_configuration_split_indices,
            package_native_runtime_path: package.native_runtime_path,
            package_selected_isa: package
                .package_selected_instruction_set
                .instruction_set()
                .to_owned(),
            package_selected_isa_kind: application_storage_isa_kind(
                package.package_selected_instruction_set.kind(),
            ),
            package_selected_isa_bitness: application_storage_isa_bitness(
                package.package_selected_instruction_set.bitness(),
            ),
            package_native_image_path: package.native_image_path,
            package_native_image_id: package.native_image_id,
            storage_generation,
            data_dir,
            credential_protected_data_dir,
            device_protected_data_dir,
            default_to_device_protected_storage: package.default_to_device_protected_storage,
            app_data_allowed: package.app_data_allowed,
            // AOSP bind supplies ApplicationInfo paths, not an AppData receipt. Actual file
            // operations still run through their original AppData/OS checks.
            app_data_paths_verified: false,
            credential_encrypted_storage_unlocked: key_unlocked,
            credential_protected_data_prepared: false,
            device_protected_data_prepared: false,
        })
    }

    fn is_current(
        &self,
        projection: &ActivityManagerApplicationStorageProjection,
    ) -> Result<bool, String> {
        let package = self.packages.resolve_application_bind_package(
            &application_bind_package_query_from_projection(projection),
        )?;
        if !package_receipt_matches_application_storage(&package, projection)
            || !self
                .packages
                .application_bind_package_is_current(&package)?
        {
            return Ok(false);
        }
        let key_unlocked = self.keys.is_user_key_unlocked(
            i32::try_from(package.user_id).map_err(|_| "bind user ID exceeds Android int")?
        ).map_err(|error| error.to_string())?;
        if self.storage.generation() != projection.storage_generation
            || key_unlocked != projection.credential_encrypted_storage_unlocked
            || projection.app_data_paths_verified
            || projection.credential_protected_data_prepared
            || projection.device_protected_data_prepared
        {
            return Ok(false);
        }
        self.packages.application_bind_package_is_current(&package)
    }
}

impl ActivityManagerPermissionUidLifecycle for PermissionUidLifecycleBridge {
    fn on_uid_removed(&self, uid: u32) -> Result<(), String> {
        self.permission.on_uid_removed(uid);
        Ok(())
    }
}

struct RoleLegacySecureSettingsBridge {
    client: NativeRoleLegacySecureSettingsClient,
}

struct PackageFreeStorageSettingsBridge {
    client: Arc<NativeSystemServerSettingsClient>,
}

impl PackageFreeStorageSettingsBridge {
    fn global_long(&self, name: &str, default_value: i64) -> Result<i64, String> {
        self.client.global_string(name).map(|value| {
            value.and_then(|value| value.parse().ok()).unwrap_or(default_value)
        })
    }
}

struct StorageLowFullReserveSettingsBridge {
    client: NativeStorageLowFullReserveSettingsClient,
}

struct PackageInstallPrivacySafetyLabelSettingsBridge {
    client: NativeDeviceConfigClient,
}

impl PackageInstallPrivacySafetyLabelSettingsSource
    for PackageInstallPrivacySafetyLabelSettingsBridge
{
    fn notifications_enabled(&self) -> Result<bool, String> {
        self.client
            .privacy_safety_label_change_notifications_enabled()
            .map(|snapshot| snapshot.value)
            .or_else(|status| {
                // `Settings.Config.getStringsForPrefix` returns an empty map after a remote
                // provider failure, so DeviceConfig.getBoolean uses its caller default `true`.
                // Permission/security failures remain observable and must not be defaulted.
                if status.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED
                    && status.transaction_error() != binder::StatusCode::PERMISSION_DENIED
                {
                    Ok(true)
                } else {
                    Err(status)
                }
            })
            .map_err(|error| format!("read privacy safety-label DeviceConfig flag: {error}"))
    }
}

impl StorageLowFullReserveSettingsSource for StorageLowFullReserveSettingsBridge {
    fn storage_threshold_percentage(&self) -> Result<i32, String> {
        self.client.storage_threshold_percentage()
    }

    fn storage_threshold_max_bytes(&self) -> Result<i64, String> {
        self.client.storage_threshold_max_bytes()
    }

    fn storage_full_threshold_bytes(&self) -> Result<i64, String> {
        self.client.storage_full_threshold_bytes()
    }
}

impl PackageFreeStorageSettingsSource for PackageFreeStorageSettingsBridge {
    fn unused_static_shared_lib_min_cache_period_millis(&self) -> Result<i64, String> {
        self.global_long("unused_static_shared_lib_min_cache_period", 2 * 60 * 60 * 1_000)
    }

    fn installed_instant_app_min_cache_period_millis(&self) -> Result<i64, String> {
        self.global_long("installed_instant_app_min_cache_period", 7 * 24 * 60 * 60 * 1_000)
    }

    fn uninstalled_instant_app_min_cache_period_millis(&self) -> Result<i64, String> {
        self.global_long("uninstalled_instant_app_min_cache_period", 7 * 24 * 60 * 60 * 1_000)
    }
}

impl RoleLegacySecureSettingsSource for RoleLegacySecureSettingsBridge {
    fn assistant(&self, user_id: u32) -> Result<Option<String>, String> {
        self.client.assistant(user_id)
    }

    fn dialer_default_application(&self, user_id: u32) -> Result<Option<String>, String> {
        self.client.dialer_default_application(user_id)
    }

    fn sms_default_application(&self, user_id: u32) -> Result<Option<String>, String> {
        self.client.sms_default_application(user_id)
    }

    fn emergency_assistance_application(&self, user_id: u32) -> Result<Option<String>, String> {
        self.client.emergency_assistance_application(user_id)
    }
}

struct RoleLegacyResourcesBridge {
    resources: FrameworkRoleResources,
}

impl RoleLegacyResourceSource for RoleLegacyResourcesBridge {
    fn default_assistant_package(&self) -> Result<String, String> {
        Ok(self.resources.config_default_assistant().to_owned())
    }

    fn default_dialer_package(&self) -> Result<String, String> {
        Ok(self.resources.config_default_dialer().to_owned())
    }

    fn default_sms_package(&self) -> Result<String, String> {
        Ok(self.resources.config_default_sms().to_owned())
    }
}

struct RoleLegacyPackageBridge {
    package: NativeRoleLegacyPackageAdapter,
}

impl RoleLegacyPackageSource for RoleLegacyPackageBridge {
    fn is_device_upgrading(&self) -> Result<bool, String> {
        self.package.is_device_upgrading()
    }

    fn remove_legacy_default_browser_package_name(
        &self,
        user_id: u32,
    ) -> Result<Option<String>, String> {
        self.package
            .remove_legacy_default_browser_package_name(user_id)
    }

    fn resolve_default_home_package(&self, user_id: u32) -> Result<Option<String>, String> {
        self.package.resolve_default_home_package(user_id)
    }

    fn resolve_settings_package(&self, user_id: u32) -> Result<Option<String>, String> {
        self.package.resolve_settings_package(user_id)
    }
}

struct RoleUserRemovedReceiver {
    role: NativeRoleUserLifecycleAdapter,
}

impl NativeBroadcastReceiver for RoleUserRemovedReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        let action = delivery.intent.action.as_deref().unwrap_or("");
        if action != ACTION_USER_REMOVED {
            return Err(format!("Role USER_REMOVED receiver received {action:?}").into());
        }
        let extras =
            decode_user_broadcast_extras(action, &delivery.owner_payload)?.ok_or_else(|| {
                "Role USER_REMOVED broadcast omitted its User-owned extras".to_owned()
            })?;
        self.role.on_user_event(RoleUserLifecycleEvent::Removed {
            user_id: extras.user_id,
        }).map_err(|error| {
            native_framework::native_activity_thread_runtime::ReceiverCallbackError::Original(
                error.into_callback_failure(),
            )
        })
    }
}

struct RolePackageReceiver {
    role: NativeRolePackageLifecycleAdapter,
}

impl RolePackageReceiver {
    fn added_uid(payload: &[u8]) -> Result<i32, String> {
        if payload.is_empty() {
            return Ok(-1);
        }
        if payload.starts_with(b"NPIU") {
            let decoded = PackageInstallUserBroadcastPayloadCodec::decode_bytes(payload)?;
            return Ok(match decoded.extras() {
                PackageInstallDecodedBroadcastExtras::Install(extras) => extras.uid(),
                PackageInstallDecodedBroadcastExtras::SystemPackageRestore(extras) => extras.uid(),
                PackageInstallDecodedBroadcastExtras::None => -1,
            });
        }
        if payload.starts_with(b"NPRU") {
            let decoded =
                PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec::decode_bytes(payload)?;
            return Ok(match decoded.extras() {
                PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(
                    extras,
                ) => extras.uid(),
                PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(extras) => {
                    extras.uid()
                }
                PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None => -1,
            });
        }
        Err("Role PACKAGE_ADDED received an unknown Package-owned extras schema".to_owned())
    }
}

impl NativeBroadcastReceiver for RolePackageReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        match delivery.intent.action.as_deref().unwrap_or("") {
            "android.intent.action.PACKAGE_ADDED" => {
                self.role
                    .on_package_event(RolePackageLifecycleEvent::Added {
                        uid: Self::added_uid(&delivery.owner_payload)?,
                    })
            }
            "android.intent.action.PACKAGE_CHANGED" => {
                if !delivery.owner_payload.is_empty() {
                    return Err(
                        "Role PACKAGE_CHANGED received an unknown Package-owned extras schema"
                            .into(),
                    );
                }
                self.role.on_package_event(RolePackageLifecycleEvent::Changed {
                    uid: delivery.intent.extra_uid.unwrap_or(-1),
                })
            }
            "android.intent.action.PACKAGE_REMOVED" => {
                let decoded = if delivery.owner_payload.is_empty() {
                    None
                } else {
                    Some(
                        PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec::decode_bytes(
                            &delivery.owner_payload,
                        )?,
                    )
                };
                let (uid, replacing) = match decoded.as_ref().map(|value| value.extras()) {
                    Some(PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(extras)) => {
                        (extras.uid(), extras.replacing().unwrap_or(false))
                    }
                    Some(PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None) | None => {
                        (-1, false)
                    }
                    Some(
                        PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(
                            _,
                        ),
                    ) => {
                        return Err(
                            "Role PACKAGE_REMOVED received restored-package extras".into()
                        )
                    }
                };
                self.role
                    .on_package_event(RolePackageLifecycleEvent::Removed { uid, replacing })
            }
            action => return Err(format!("Role Package receiver received {action:?}").into()),
        }.map_err(|error| {
            native_framework::native_activity_thread_runtime::ReceiverCallbackError::Original(
                error.into_callback_failure(),
            )
        })
    }
}

/// The fixed private capability set injected only into the exact current PermissionController
/// bind. Package is re-resolved for every snapshot/currentness check; this object retains no
/// Package receipt, service registry, or mutable owner state.
struct PermissionControllerBindersSource {
    packages: Arc<dyn ApplicationBindPackageFactsSource>,
    binders: ActivityManagerPermissionControllerBindersBundle,
}

impl PermissionControllerBindersSource {
    fn package_projection(
        &self,
        request: &ActivityManagerPermissionControllerBindersRequest,
    ) -> Result<ApplicationBindPackageProjection, String> {
        let projection =
            self.packages
                .resolve_application_bind_package(&ApplicationBindPackageQuery {
                    process_name: request.process_name.clone(),
                    package_name: request.package_name.clone(),
                    process_uid: request.process_uid,
                    package_uid: request.package_uid,
                    user_id: request.user_id,
                    isolated: request.isolated,
                    sdk_sandbox: request.sdk_sandbox,
                    expected_package_generation: Some(request.package_generation),
                })?;
        if projection.process_name != request.process_name
            || projection.package_name != request.package_name
            || projection.process_uid != request.process_uid
            || projection.package_uid != request.package_uid
            || projection.user_id != request.user_id
            || projection.package_generation != request.package_generation
            || projection.isolated != request.isolated
            || projection.sdk_sandbox != request.sdk_sandbox
            || !projection.package_system_app
        {
            return Err(
                "Package PermissionController projection differs from the AMS bind receipt"
                    .to_owned(),
            );
        }
        Ok(projection)
    }

    fn binders_alive(&self) -> bool {
        [
            &self.binders.package_service,
            &self.binders.permission_service,
            &self.binders.permission_manager,
            &self.binders.app_ops_service,
            &self.binders.role_service,
        ]
        .into_iter()
        .all(|binder| binder.is_binder_alive())
    }
}

impl ActivityManagerPermissionControllerBindersSource for PermissionControllerBindersSource {
    fn snapshot_for_bind(
        &self,
        request: &ActivityManagerPermissionControllerBindersRequest,
    ) -> Result<ActivityManagerPermissionControllerBindersProjection, String> {
        let package = self.package_projection(request)?;
        if !self
            .packages
            .application_bind_package_is_current(&package)?
            || !self.binders_alive()
        {
            return Err("PermissionController Package/Binder authority is not current".to_owned());
        }
        Ok(ActivityManagerPermissionControllerBindersProjection {
            pid: request.pid,
            start_seq: request.start_seq,
            process_name: request.process_name.clone(),
            package_name: request.package_name.clone(),
            process_uid: request.process_uid,
            package_uid: request.package_uid,
            user_id: request.user_id,
            package_generation: request.package_generation,
            isolated: request.isolated,
            sdk_sandbox: request.sdk_sandbox,
            binders: self.binders.clone(),
        })
    }

    fn is_current(
        &self,
        projection: &ActivityManagerPermissionControllerBindersProjection,
    ) -> Result<bool, String> {
        if projection.binders != self.binders || !self.binders_alive() {
            return Ok(false);
        }
        let request = ActivityManagerPermissionControllerBindersRequest {
            pid: projection.pid,
            start_seq: projection.start_seq,
            process_name: projection.process_name.clone(),
            package_name: projection.package_name.clone(),
            process_uid: projection.process_uid,
            package_uid: projection.package_uid,
            user_id: projection.user_id,
            package_generation: projection.package_generation,
            isolated: projection.isolated,
            sdk_sandbox: projection.sdk_sandbox,
        };
        let package = match self.package_projection(&request) {
            Ok(package) => package,
            Err(_) => return Ok(false),
        };
        Ok(self.binders_alive()
            && self
                .packages
                .application_bind_package_is_current(&package)?)
    }
}

/// Write-once equivalent of SystemServiceManager's API-34 LocalServices lookup. The manager and
/// init pool are constructed before UserManagerService; every lifecycle lookup after User
/// construction is forwarded to the same live User authority and no User state is cached here.
struct SystemServiceUserSource {
    source: RwLock<Option<NativeUserTargetSource>>,
}

impl SystemServiceUserSource {
    fn new() -> Self {
        Self {
            source: RwLock::new(None),
        }
    }

    fn attach(&self, source: NativeUserTargetSource) -> Result<(), String> {
        let mut slot = self
            .source
            .write()
            .map_err(|_| "SystemService User source lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("SystemService User source was attached more than once".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    fn require(&self) -> Result<NativeUserTargetSource, String> {
        self
            .source
            .read()
            .map_err(|_| "SystemService User source lock poisoned".to_owned())?
            .as_ref()
            .cloned()
            .ok_or_else(|| {
                "UserManagerInternal is unavailable during SystemService lifecycle delivery"
                    .to_owned()
            })
    }
}

impl TargetUserSource for SystemServiceUserSource {
    fn target_user(&self, user_id: u32) -> Result<Option<TargetUser>, String> {
        self.require()?.target_user(user_id)
    }
}

// BatteryStats is constructed by AMS before User exists. Its first CPU collection queries the
// same subsequently attached UserManagerInternal authority, never a boot ID snapshot, a different
// getUsers filter or PermissionPolicy's extra readiness gate. This adapter owns no User state.
impl native_battery_stats_device_idle::BatteryStatsUserInfoProvider for SystemServiceUserSource {
    fn user_ids(&self) -> Result<Option<Vec<i32>>, Box<dyn std::error::Error + Send + Sync>> {
        // BatteryStatsService's UserInfoProvider returns null until the original UMI is
        // published. Only this consumer has that nullable contract; SystemServiceManager's
        // TargetUserSource still requires the authority for lifecycle delivery.
        let source = self.source.read()
            .map_err(|_| "SystemService User source lock poisoned".to_owned())?
            .as_ref().cloned();
        let Some(source) = source else { return Ok(None) };
        let ids = source.authority.snapshot_authority().get_user_ids()?
            .into_iter().map(i32::try_from).collect::<Result<Vec<_>, _>>()?;
        Ok(Some(ids))
    }
}

#[derive(Clone)]
struct NativeUserTargetSource {
    authority: Arc<NativeUserAuthority>,
}

/// Original PendingIntentController.makeIntentSenderCanceled late LocalServices lookup.
/// This has no alarm state; publication remains exclusively in AlarmManagerService.onStart.
struct PendingIntentAlarmLocalSource;
impl native_activity_manager_runtime::pending_intent::PendingIntentAlarmSource
    for PendingIntentAlarmLocalSource
{
    fn remove_alarm(&self, pending_intent: &binder::SpIBinder) -> binder::Result<()> {
        native_alarm::NativeAlarmManagerInternal::get()
            .ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("AlarmManagerInternal is null")))?
            .remove_binder(Some(pending_intent))
    }
}

impl TargetUserSource for NativeUserTargetSource {
    fn target_user(&self, user_id: u32) -> Result<Option<TargetUser>, String> {
        self.authority
            .snapshot_authority()
            .user_record(user_id)
            .map(|record| {
                record.map(|user| {
                    TargetUser::new(
                        user_id,
                        user.is_full(),
                        user.is_profile(),
                        user.is_managed_profile(),
                        user.pre_created,
                    )
                })
            })
    }
}

/// The two PackageManager-owned ServiceThreads established by `PackageManagerService.main`.
///
/// They are deliberately independent from ActivityManager's `android.bg` and `android.ui`
/// Loopers. The threads own their one Looper each and are retained by the process host for the
/// entire system-server lifetime.
struct PackageManagerThreads {
    _background_thread: ServiceThread,
    background_handler: Handler,
    _package_thread: ServiceThread,
    package_handler: Handler,
}

fn start_package_manager_threads() -> Result<PackageManagerThreads, String> {
    // API-34 starts the background writer thread first, then creates PackageManager's serialized
    // main handler during PMS construction. Both allow I/O through ServiceThread's owner policy.
    let background_thread =
        ServiceThread::start("PackageManagerBg", THREAD_PRIORITY_BACKGROUND, true)
            .map_err(|error| format!("starting PackageManagerBg ServiceThread failed: {error}"))?;
    let background_handler = background_thread.create_handler(false);
    let package_thread = ServiceThread::start("PackageManager", THREAD_PRIORITY_DEFAULT, true)
        .map_err(|error| format!("starting PackageManager ServiceThread failed: {error}"))?;
    let package_handler = package_thread.create_handler(false);
    Ok(PackageManagerThreads {
        _background_thread: background_thread,
        background_handler,
        _package_thread: package_thread,
        package_handler,
    })
}

/// DomainVerification's AOSP Package-handler connection before Package has completed its own
/// construction. This is a one-time execution-context attachment, not a queue or executor owned
/// by the host; before attachment, Binder work is rejected rather than run elsewhere.
struct DomainPackageSchedulerBridge {
    handler: RwLock<Option<TypedHandler<Box<dyn FnOnce() -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send>>>>,
}

struct DomainPackageTaskDispatcher;
impl TypedEventDispatcher<Box<dyn FnOnce() -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send>> for DomainPackageTaskDispatcher {
    fn dispatch(&self, _task: Box<dyn FnOnce() -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send>) {
        unreachable!("Domain tasks use the fallible dispatch entry");
    }
    fn try_dispatch(&self, task: Box<dyn FnOnce() -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        task().map_err(|error| match error.downcast::<native_framework::native_handler_runtime::CallbackFailure>() {
            Ok(original) => *original,
            Err(error) => native_framework::native_handler_runtime::CallbackFailure::from_boxed(error),
        })
    }
}

impl DomainPackageSchedulerBridge {
    fn new() -> Self { Self { handler: RwLock::new(None) } }
    fn attach_package_handler(&self, handler: &Handler) -> Result<(), String> {
        let mut slot = self.handler.write()
            .map_err(|_| "DomainVerification Package scheduler lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("DomainVerification Package scheduler was attached more than once".to_owned());
        }
        *slot = Some(handler.typed(Arc::new(DomainPackageTaskDispatcher)));
        Ok(())
    }
}

impl DomainVerificationScheduler for DomainPackageSchedulerBridge {
    fn post(&self, task: Box<dyn FnOnce() -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send>) -> Result<(), String> {
        let handler = self.handler.read()
            .map_err(|_| "DomainVerification Package scheduler lock poisoned".to_owned())?
            .clone().ok_or_else(|| "DomainVerification Package handler is unavailable before PackageManager construction".to_owned())?;
        // The original Connection.schedule uses Handler Message.sendToTarget, not Executor.execute.
        match handler.send(task, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(format!("PackageManager handler rejected DomainVerification work: {error}")),
        }
    }
}

/// Narrow future connection from DomainVerification to Package's live snapshot authority.
///
/// Package's source cannot be constructed until the actual D02 Permission and Settings owners
/// are available. Until that single owner-backed source is attached, each operation fails closed;
/// this bridge retains no Package facts, verifier cache, or fallback policy.
struct DomainPackageEffectsBridge {
    source: RwLock<Option<DomainVerificationConnection>>,
}

// Original DomainVerificationConnection retains PMS and its UserManagerInternal reference.
// It is installed after those owners exist, not during DomainVerificationService construction.
#[derive(Clone)]
struct DomainVerificationConnection {
    package: PackageDomainVerificationEffectsSource,
    users: UserSnapshotAuthority,
}

impl DomainPackageEffectsBridge {
    fn new() -> Self {
        Self {
            source: RwLock::new(None),
        }
    }

    fn source(&self) -> Result<PackageDomainVerificationEffectsSource, String> {
        Ok(self.connection()?.package)
    }

    fn connection(&self) -> Result<DomainVerificationConnection, String> {
        self.source
            .read()
            .map_err(|_| "DomainVerification Package-effects lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "DomainVerification Package facts are unavailable until live Permission and Settings attachments complete"
                    .to_owned()
            })
    }

    fn attach(&self, source: PackageDomainVerificationEffectsSource,
        users: UserSnapshotAuthority) -> Result<(), String> {
        let mut slot = self
            .source
            .write()
            .map_err(|_| "DomainVerification Package-effects lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("DomainVerification Package effects were attached more than once".to_owned());
        }
        *slot = Some(DomainVerificationConnection { package: source, users });
        Ok(())
    }
}

struct DomainPackagePermissionSource {
    projection: PermissionDomainVerificationProjection,
}

impl PackageDomainVerificationPermissionSource for DomainPackagePermissionSource {
    fn check_uid_permission(&self, uid: i32, permission: &str) -> Result<bool, String> {
        self.projection.check_uid_permission(uid, permission)
    }
}

struct DomainPackageTimeoutSource {
    client: Arc<NativeSystemServerSettingsClient>,
}

impl PackageDomainVerificationTimeoutSource for DomainPackageTimeoutSource {
    fn package_verifier_timeout_setting(&self) -> Result<Option<String>, String> {
        self.client.global_string("verifier_timeout")
    }
}

impl DomainVerificationPackageEffects for DomainPackageEffectsBridge {
    fn is_approved_verifier(&self, calling_uid: i32) -> Result<bool, String> {
        self.source()?.is_approved_verifier(calling_uid)
    }

    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: i32,
        user_id: i32,
    ) -> Result<bool, String> {
        self.source()?
            .filter_app_access(package_name, calling_uid, user_id)
    }

    fn verifier_snapshot(&self) -> Result<DomainVerificationVerifierSnapshot, String> {
        let package_verifiers = self.source()?.verifier_snapshot()?;
        let convert = |verifier: &native_package_service::domain_verification_consumer::PackageDomainVerificationVerifier| {
            DomainVerificationVerifierComponent::new(
                verifier.package_name().to_owned(),
                verifier.class_name().to_owned(),
            )
        };
        let snapshot = DomainVerificationVerifierSnapshot {
            v1: package_verifiers.v1().map(convert).transpose()?,
            v2: package_verifiers.v2().map(convert).transpose()?,
        };
        snapshot.validate()?;
        Ok(snapshot)
    }

    fn diagnostic(&self, message: &str) {
        match self.source() {
            Ok(source) => source.diagnostic(message),
            Err(error) => {
                log::warn!("DomainVerification Package fact unavailable: {error}; {message}")
            }
        }
    }
}

/// The timeout projection shares the one Package-owned source above because Package applies the
/// API-34 `Settings.Global.getLong` default and clamp. The source itself retains only the live
/// Settings authority, not a value or observer owned by this host.
impl DomainVerificationSettingsEffects for DomainPackageEffectsBridge {
    fn verification_broadcast_timeout_millis(&self) -> Result<i64, String> {
        self.source()?.verification_broadcast_timeout_millis()
    }
}

/// Narrow write-once access to Package's live snapshot for DomainVerification's fresh package
/// projection. It stores no Package facts; every Domain operation reacquires its own Package
/// snapshot through this authority after Package construction completes.
struct DomainPackageFactsEffectsBridge {
    source: RwLock<Option<PackageSnapshotAuthority>>,
}

impl DomainPackageFactsEffectsBridge {
    fn new() -> Self {
        Self {
            source: RwLock::new(None),
        }
    }

    fn attach(&self, source: PackageSnapshotAuthority) -> Result<(), String> {
        let mut slot = self
            .source
            .write()
            .map_err(|_| "DomainVerification Package-facts lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("DomainVerification Package facts were attached more than once".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    fn source(&self) -> Result<PackageSnapshotAuthority, String> {
        self.source
            .read()
            .map_err(|_| "DomainVerification Package-facts lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "DomainVerification Package facts are unavailable before PackageManager construction"
                    .to_owned()
            })
    }
}

impl DomainVerificationPackageFactsEffects for DomainPackageFactsEffectsBridge {
    fn package_projection(
        &self,
        package_name: &str,
    ) -> Result<DomainVerificationPackageProjection, String> {
        let facts = self
            .source()?
            .domain_verification_package_facts(package_name)?;
        Ok(DomainVerificationPackageProjection {
            package_name: facts.package_name().to_owned(),
            domain_set_id: facts.domain_set_id().to_owned(),
            signature_sha256: facts.signature_sha256().map(str::to_owned),
            system_package: facts.system_package(),
            intent_filters: facts
                .intent_filters()
                .iter()
                .map(|filter| DomainVerificationPackageIntentFilter {
                    auto_verify: filter.auto_verify(),
                    has_default_category: filter.has_default_category(),
                    handles_web_uris: filter.handles_web_uris(),
                    handles_auto_verify_web_uris: filter.handles_auto_verify_web_uris(),
                    hosts: filter.hosts().to_vec(),
                })
                .collect(),
            user_states: facts
                .user_states()
                .iter()
                .map(|state| DomainVerificationPackageUserState {
                    user_id: state.user_id(),
                    installed: state.installed(),
                    enabled: state.enabled(),
                    suspended: state.suspended(),
                    instant_app: state.instant_app(),
                    first_install_time_millis: state.first_install_time_millis(),
                })
                .collect(),
        })
    }
}

/// Direct view of the one immutable SystemConfig boot snapshot. DomainVerification retains no
/// linked-app set and never reparses partition configuration.
struct DomainSystemConfigEffectsBridge {
    authority: Arc<SystemConfig>,
}

impl DomainVerificationSystemConfigEffects for DomainSystemConfigEffectsBridge {
    fn is_linked_system_app(&self, package_name: &str) -> Result<bool, String> {
        Ok(self.authority.is_linked_system_app(package_name))
    }
}

/// Direct projection of the already-published PlatformCompat authority. The host does not cache
/// a change decision or derive it from a Package snapshot.
struct DomainPlatformCompatEffectsBridge {
    authority: Arc<CompatAuthority>,
}

impl DomainVerificationPlatformCompatEffects for DomainPlatformCompatEffectsBridge {
    fn is_change_enabled(&self, package_name: &str, change_id: i64) -> Result<bool, String> {
        self.authority
            .is_change_enabled_by_package_name(change_id, package_name, 0)
            .map_err(|error| error.to_string())
    }

    fn is_change_enabled_for_parsed_package(
        &self,
        package_name: &str,
        target_sdk_version: i32,
        change_id: i64,
    ) -> Result<bool, String> {
        Ok(self.authority.is_change_enabled_while_parsing(
            change_id,
            package_name,
            target_sdk_version,
        ))
    }
}

/// Write-once DomainVerification edge to Permission's restored API-34 projection.
///
/// DomainVerification is constructed before Package/Permission, so its early owner receives this
/// cycle breaker. It contains no grant state or fallback decision: calls fail closed until the
/// one real Permission composition has restored Package declarations and attached its UID source
/// to AMS, after which every call still enters that live Permission/AMS projection.
struct DomainPermissionEffectsBridge {
    source: RwLock<Option<PermissionDomainVerificationProjection>>,
}

impl DomainPermissionEffectsBridge {
    fn new() -> Self {
        Self {
            source: RwLock::new(None),
        }
    }

    fn attach(&self, source: PermissionDomainVerificationProjection) -> Result<(), String> {
        source.ensure_domain_verification_permission_ready()?;
        let mut slot = self
            .source
            .write()
            .map_err(|_| "DomainVerification Permission-effects lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err(
                "DomainVerification Permission projection was attached more than once".to_owned(),
            );
        }
        *slot = Some(source);
        Ok(())
    }

    fn source(&self) -> Result<PermissionDomainVerificationProjection, String> {
        self.source
            .read()
            .map_err(|_| "DomainVerification Permission-effects lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "DomainVerification Permission projection is unavailable before Permission restore"
                    .to_owned()
            })
    }
}

impl DomainVerificationPermissionEffects for DomainPermissionEffectsBridge {
    fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String> {
        self.source()?.has_permission(uid, pid, permission)
    }
}

/// ATMS's direct projection of AMS's process-global permission decision authority.
///
/// The authority itself is constructed with AMS before Package. Until Package/Permission attach
/// its UID delegate, non-platform callers fail closed exactly on the existing AMS path.
struct ActivityTaskPermissionBridge {
    authority: Arc<ActivityManagerPermissionAuthority>,
}

impl ActivityTaskPermissionSource for ActivityTaskPermissionBridge {
    fn has_permission(
        &self,
        caller: ActivityTaskCallerIdentity,
        permission: ActivityTaskPermission,
    ) -> Result<bool, String> {
        let uid = i32::try_from(caller.uid)
            .map_err(|_| format!("ATMS caller UID {} exceeds the signed range", caller.uid))?;
        let permission = match permission {
            ActivityTaskPermission::ManageActivityTasks => {
                "android.permission.MANAGE_ACTIVITY_TASKS"
            }
            ActivityTaskPermission::ManageActivityStacks => "android.permission.MANAGE_ACTIVITY_STACKS",
            ActivityTaskPermission::StartTasksFromRecents => "android.permission.START_TASKS_FROM_RECENTS",
            ActivityTaskPermission::StatusBarService => "android.permission.STATUS_BAR_SERVICE",
            ActivityTaskPermission::RemoveTasks => "android.permission.REMOVE_TASKS",
            ActivityTaskPermission::RealGetTasks => "android.permission.REAL_GET_TASKS",
            ActivityTaskPermission::InteractAcrossUsers => "android.permission.INTERACT_ACROSS_USERS",
            ActivityTaskPermission::InteractAcrossUsersFull => "android.permission.INTERACT_ACROSS_USERS_FULL",
            ActivityTaskPermission::GetTasks => "android.permission.GET_TASKS",
            ActivityTaskPermission::ReadFrameBuffer => "android.permission.READ_FRAME_BUFFER",
            ActivityTaskPermission::ControlRemoteAppTransitionAnimations => {
                "android.permission.CONTROL_REMOTE_APP_TRANSITION_ANIMATIONS"
            }
            ActivityTaskPermission::UpdateLockTaskPackages => {
                "android.permission.UPDATE_LOCK_TASK_PACKAGES"
            }
        };
        self.authority
            .check_component_permission(Some(permission), caller.pid, uid, -1, true)
    }
}

/// Process-local trait bridge from Package's uninstall seam to the sole ATMS authority.
struct PackageLockedTaskBridge {
    authority: Arc<ActivityTaskManagerAuthority>,
}

impl PackageUninstallLockedTaskSource for PackageLockedTaskBridge {
    fn ensure_ready(&self) -> Result<(), String> {
        self.authority.ensure_locked_task_query_ready()
    }

    fn is_base_of_locked_task(&self, package_name: &str) -> Result<bool, String> {
        self.authority.is_base_of_locked_task(package_name)
    }
}

impl DomainVerificationUserEffects for DomainPackageEffectsBridge {
    fn user_exists(&self, user_id: i32) -> Result<bool, String> {
        let user_id = u32::try_from(user_id).map_err(|_| {
            format!("DomainVerification received negative Android user ID {user_id}")
        })?;
        self.connection()?.users.exists(user_id)
    }

    fn all_user_ids(&self) -> Result<Vec<i32>, String> {
        self.connection()?.users
            .get_user_ids()?
            .into_iter()
            .map(|user_id| {
                i32::try_from(user_id)
                    .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))
            })
            .collect()
    }
}

/// Write-once route from Domain's earlier AOSP construction phase to DeviceIdle's later local
/// service publication. The host owns no allowlist state and performs only field conversion.
struct DomainDeviceIdleEffectsBridge {
    local_service: RwLock<Option<NativeDeviceIdleVerificationAllowlistLocalService>>,
}

impl DomainDeviceIdleEffectsBridge {
    fn new() -> Self {
        Self {
            local_service: RwLock::new(None),
        }
    }

    #[allow(dead_code)]
    fn attach(
        &self,
        local_service: NativeDeviceIdleVerificationAllowlistLocalService,
    ) -> Result<(), String> {
        let mut slot = self
            .local_service
            .write()
            .map_err(|_| "DomainVerification DeviceIdle route lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("DomainVerification DeviceIdle route attached more than once".to_owned());
        }
        *slot = Some(local_service);
        Ok(())
    }
}

impl DomainVerificationDeviceIdleEffects for DomainDeviceIdleEffectsBridge {
    fn add_temporary_allowlist(
        &self,
        request: DomainVerificationTemporaryAllowlist,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let local_service = self
            .local_service
            .read()
            .map_err(|_| "DomainVerification DeviceIdle route lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "DomainVerification DeviceIdle authority is unavailable before its AOSP phase"
                    .to_owned()
            })?;
        local_service
            .add_domain_verification_temp_allowlist(TemporaryAllowlistRequest {
                calling_uid: request.calling_uid,
                package_name: request.package_name,
                duration_millis: request.duration_millis,
                temp_allowlist_type: TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED,
                user_id: request.user_id,
                sync: request.sync,
                reason_code: request.reason_code,
                reason: Some(request.reason_tag),
            })
            .map(|_| ())
    }
}

/// Write-once cycle breaker from early DomainVerification construction to the later, complete AMS
/// component owner. Both projections are attached together from that one owner; the host retains
/// no UserController/BroadcastQueue state and does not reinterpret either request.
struct DomainActivityManagerProjections {
    shell_users: DomainVerificationShellIncomingUserProjection,
    broadcasts: DomainVerificationBroadcastProjection,
}

struct DomainActivityManagerEffectsBridge {
    projections: RwLock<Option<DomainActivityManagerProjections>>,
}

impl DomainActivityManagerEffectsBridge {
    fn new() -> Self {
        Self {
            projections: RwLock::new(None),
        }
    }

    fn attach(
        &self,
        shell_users: DomainVerificationShellIncomingUserProjection,
        broadcasts: DomainVerificationBroadcastProjection,
    ) -> Result<(), String> {
        let mut projections = self
            .projections
            .write()
            .map_err(|_| "DomainVerification AMS projection lock poisoned".to_owned())?;
        if projections.is_some() {
            return Err(
                "DomainVerification AMS projections were attached more than once".to_owned(),
            );
        }
        *projections = Some(DomainActivityManagerProjections {
            shell_users,
            broadcasts,
        });
        Ok(())
    }

    fn shell_users(&self) -> Result<DomainVerificationShellIncomingUserProjection, String> {
        self.projections
            .read()
            .map_err(|_| "DomainVerification AMS projection lock poisoned".to_owned())?
            .as_ref()
            .map(|projections| projections.shell_users.clone())
            .ok_or_else(|| {
                "DomainVerification shell user translation is unavailable until the D03 ActivityManager component owner is attached"
                    .to_owned()
            })
    }

    fn broadcasts(&self) -> Result<DomainVerificationBroadcastProjection, String> {
        self.projections
            .read()
            .map_err(|_| "DomainVerification AMS projection lock poisoned".to_owned())?
            .as_ref()
            .map(|projections| projections.broadcasts.clone())
            .ok_or_else(|| {
                "DomainVerification verifier delivery is unavailable until the D03 ActivityManager component owner is attached"
                    .to_owned()
            })
    }
}

impl DomainVerificationActivityManagerEffects for DomainActivityManagerEffectsBridge {
    fn translate_shell_user(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        requested_user_id: i32,
        allow_all: bool,
        operation: &str,
    ) -> Result<i32, String> {
        self.shell_users()?.translate_shell_user(
            calling_uid,
            calling_pid,
            requested_user_id,
            allow_all,
            operation,
        )
    }
}

impl DomainVerificationBroadcastEffects for DomainActivityManagerEffectsBridge {
    fn send_verification_broadcast(&self, request: VerificationBroadcast) -> Result<(), String> {
        self.broadcasts()?.send_verification_broadcast(request)
    }
}

/// Package's one DomainVerification UUID edge. This forwards directly to the already-published
/// Domain owner; Package receives neither a host UUID generator nor a cached identifier.
struct DomainPackageDomainSetIdSourceBridge {
    adapter: NativeDomainVerificationPackageAdapter,
}

impl PackageDomainSetIdSource for DomainPackageDomainSetIdSourceBridge {
    fn generate_new_id(&self) -> Result<String, String> {
        self.adapter.generate_new_id()
    }
}

/// Parser-time `IntentFilterVerificationInfo` migration handoff. The bridge carries only the
/// Package-selected name/status pair into Domain's one legacy-state owner.
struct DomainPackageLegacyStatusBridge {
    adapter: NativeDomainVerificationLegacyAdapter,
}

impl PackageDomainVerificationLegacyStatusAdapter for DomainPackageLegacyStatusBridge {
    fn on_legacy_verification_status(&self, package_name: &str, status: i32) -> Result<(), String> {
        self.adapter
            .on_legacy_verification_status(package_name.to_owned(), status)
    }
}

/// FIFO Package-to-Domain lifecycle adapter. Domain owns the receiving queue; this host only
/// translates the owner-local enum and never reads Package state while it is dispatched.
struct DomainPackageLifecycleBridge {
    adapter: NativeDomainVerificationPackageAdapter,
}

impl PackageDomainVerificationLifecycleAdapter for DomainPackageLifecycleBridge {
    fn post_event(&self, event: PackageDomainLifecycleEvent) -> Result<(), String> {
        let event = match event {
            PackageDomainLifecycleEvent::PackageAdded { package_name } => {
                DomainPackageLifecycleEvent::PackageAdded { package_name }
            }
            PackageDomainLifecycleEvent::PackageUpdated { package_name } => {
                DomainPackageLifecycleEvent::PackageUpdated { package_name }
            }
        };
        self.adapter.post_package_lifecycle_event(event)
    }

    fn complete_boot_inventory(&self, package_names: Vec<String>) -> Result<(), String> {
        self.adapter.complete_boot_inventory(package_names)
    }
}

/// DomainVerification's one post-restore write attachment to the existing Package settings
/// writer. It carries only Package's live authority and introduces no file, queue, or state.
struct DomainSettingsAttachmentBridge {
    package: PackageSnapshotAuthority,
}

impl DomainVerificationSettingsAttachment for DomainSettingsAttachmentBridge {
    fn schedule_write_settings(&self) -> Result<(), String> {
        self.package.write_domain_verification_settings()
    }
}

struct DomainVerificationLifecycleSystemService {
    adapter: NativeDomainVerificationActivityManagerAdapter,
}

impl SystemService for DomainVerificationLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.pm.verify.domain.DomainVerificationService"
    }

    fn on_start(&self) -> Result<(), String> {
        Ok(())
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.adapter.on_boot_phase(phase)
    }

    fn on_user_unlocked(&self, user: &TargetUser) -> Result<(), String> {
        let user_id = i32::try_from(user.user_id())
            .map_err(|_| "DomainVerification user ID exceeds Android range".to_owned())?;
        self.adapter.on_user_unlocked(user_id)
    }
}

struct NetworkPolicyUsersBridge {
    users: UserSnapshotAuthority,
}

impl NetworkPolicyUsers for NetworkPolicyUsersBridge {
    fn user_ids(&self) -> Result<Vec<i32>, String> {
        self.users
            .live_user_ids()?
            .into_iter()
            .map(|user_id| {
                i32::try_from(user_id)
                    .map_err(|_| format!("NetworkPolicy user ID {user_id} exceeds Android range"))
            })
            .collect()
    }
}

struct NetworkPolicyPackagesBridge {
    packages: PackageSnapshotAuthority,
}

impl NetworkPolicyPackages for NetworkPolicyPackagesBridge {
    fn packages_for_uid(&self, uid: i32) -> Result<Vec<String>, String> {
        let uid = u32::try_from(uid)
            .map_err(|_| format!("NetworkPolicy received negative package UID {uid}"))?;
        Ok(self
            .packages
            .permission_packages_for_uid(uid)?
            .into_iter()
            .map(|package| package.package_name().to_owned())
            .collect())
    }
}

struct NetworkPolicyUsageStatsBridge {
    app_standby: Arc<NativeAppStandbyNetworkPolicyOwner>,
}

impl NetworkPolicyUsageStats for NetworkPolicyUsageStatsBridge {
    fn is_app_idle(&self, package_name: &str, uid: i32, user_id: i32) -> Result<bool, String> {
        self.app_standby.is_app_idle(package_name, uid, user_id)
    }
}

struct NetworkPolicyActivityManagerBridge {
    uid_state: Arc<native_activity_manager_runtime::uid_observer::UidStateAuthority>,
}

impl NetworkPolicyActivityManager for NetworkPolicyActivityManagerBridge {
    fn uid_state(&self, uid: i32) -> Result<Option<NetworkPolicyUidState>, String> {
        Ok(self
            .uid_state
            .state(uid)
            .map_err(|error| error.to_string())?
            .map(|state| NetworkPolicyUidState {
                proc_state: state.set_proc_state,
                capability: state.set_capability,
            }))
    }

    fn on_uid_blocked_reasons_changed(&self, uid: i32, blocked_reasons: i32) -> Result<(), String> {
        self.uid_state.on_uid_blocked_reasons_changed(uid, blocked_reasons);
        Ok(())
    }
}

struct NetworkPolicyPowerAllowlistBridge {
    device_idle: RwLock<Option<NativeDeviceIdleVerificationAllowlistLocalService>>,
}

impl NetworkPolicyPowerAllowlistBridge {
    fn new() -> Self {
        Self {
            device_idle: RwLock::new(None),
        }
    }

    fn attach(
        &self,
        device_idle: NativeDeviceIdleVerificationAllowlistLocalService,
    ) -> Result<(), String> {
        let mut slot = self
            .device_idle
            .write()
            .map_err(|_| "NetworkPolicy DeviceIdle snapshot route lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err(
                "NetworkPolicy DeviceIdle snapshot route attached more than once".to_owned(),
            );
        }
        *slot = Some(device_idle);
        Ok(())
    }
}

impl NetworkPolicyPowerAllowlist for NetworkPolicyPowerAllowlistBridge {
    fn snapshot(&self) -> Result<NetworkPolicyPowerAllowlistSnapshot, String> {
        let device_idle = self
            .device_idle
            .read()
            .map_err(|_| "NetworkPolicy DeviceIdle snapshot route lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "NetworkPolicy DeviceIdle snapshot route is unattached".to_owned())?;
        let snapshot = device_idle.allowlist_snapshot()?;
        Ok(NetworkPolicyPowerAllowlistSnapshot {
            permanent_app_ids: snapshot.all_app_ids,
            except_idle_app_ids: snapshot.except_idle_app_ids,
            temporary_app_ids: snapshot.temporary_app_ids,
        })
    }
}

struct DeviceIdleNetworkPolicyBridge {
    owner: RwLock<Option<Arc<NetworkPolicyProduction>>>,
}

impl DeviceIdleNetworkPolicyBridge {
    fn new() -> Self {
        Self {
            owner: RwLock::new(None),
        }
    }

    fn attach(&self, owner: Arc<NetworkPolicyProduction>) -> Result<(), String> {
        let mut slot = self
            .owner
            .write()
            .map_err(|_| "DeviceIdle NetworkPolicy route lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("DeviceIdle NetworkPolicy route attached more than once".to_owned());
        }
        *slot = Some(owner);
        Ok(())
    }

    fn owner(&self) -> Result<Arc<NetworkPolicyProduction>, String> {
        self.owner
            .read()
            .map_err(|_| "DeviceIdle NetworkPolicy route lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "DeviceIdle NetworkPolicy route is unattached".to_owned())
    }
}

impl DeviceIdleNetworkPolicyEffects for DeviceIdleNetworkPolicyBridge {
    fn set_device_idle_mode(&self, enabled: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let owner = self.owner().map_err(|error| native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::NotConnected, error)))?;
        // The NPMS Production is the same object published as "netpolicy". Its local Stub
        // has no checked RemoteException here; preserve permission/rule failures verbatim.
        owner.set_device_idle_mode(enabled)
    }

    fn on_temp_power_save_allowlist_change(
        &self,
        app_id: i32,
        added: bool,
        reason_code: i32,
        reason: Option<&str>,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.owner().map_err(|error| native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::NotConnected, error)))?
            .on_temp_power_save_allowlist_change(app_id, added, reason_code, reason)
    }
}

struct DeviceIdleHandlerBridge {
    handler: TypedHandler<HandlerEvent>,
    callbacks: RwLock<Option<NativeDeviceIdleVerificationAllowlistCallbacks>>,
}

struct DeviceIdleHandlerDispatcher {
    bridge: std::sync::Weak<DeviceIdleHandlerBridge>,
}

impl TypedEventDispatcher<HandlerEvent> for DeviceIdleHandlerDispatcher {
    fn dispatch(&self, _event: HandlerEvent) {
        unreachable!("DeviceIdle uses the fallible Handler dispatch entry");
    }
    fn try_dispatch(&self, event: HandlerEvent) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let Some(bridge) = self.bridge.upgrade() else { return Ok(()); };
        let callbacks = bridge.callbacks.read()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "DeviceIdle Handler event arrived before callback attachment",
            )))?;
        callbacks.dispatch_handler(event).map_err(|error| {
            // DeviceIdle's same-process NPMS call can return an already-captured original
            // Throwable. Keep that exact Handler failure instead of wrapping its Display text.
            match error.downcast::<native_framework::native_handler_runtime::CallbackFailure>() {
                Ok(original) => *original,
                Err(error) => native_framework::native_handler_runtime::CallbackFailure::from_boxed(error),
            }
        })
    }
}

impl DeviceIdleHandlerBridge {
    fn new(handler: Handler) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self {
            handler: handler.typed(Arc::new(DeviceIdleHandlerDispatcher {
                bridge: weak.clone(),
            })),
            callbacks: RwLock::new(None),
        })
    }

    fn attach(
        &self,
        callbacks: NativeDeviceIdleVerificationAllowlistCallbacks,
    ) -> Result<(), String> {
        let mut slot = self
            .callbacks
            .write()
            .map_err(|_| "DeviceIdle Handler callback lock poisoned".to_owned())?;
        if slot.is_some() {
            return Err("DeviceIdle Handler callbacks attached more than once".to_owned());
        }
        *slot = Some(callbacks);
        Ok(())
    }
}

impl DeviceIdleHandlerEffects for DeviceIdleHandlerBridge {
    fn post(&self, event: HandlerEvent, delay_millis: i64) -> Result<(), String> {
        let what = match &event {
            HandlerEvent::WriteConfig => 1,
            HandlerEvent::TempAllowlistTimeout { .. } => 6,
            HandlerEvent::ReportTempAllowlistChanged { .. } => 13,
            HandlerEvent::ReportNetworkPolicyTempAdded { .. } => 14,
            HandlerEvent::ReportNetworkPolicyTempRemoved { .. } => 15,
            HandlerEvent::ReportIdleOn { mode: native_device_idle::IdleMode::Deep } => 2,
            HandlerEvent::ReportIdleOn { mode: native_device_idle::IdleMode::Light } => 3,
            HandlerEvent::ReportIdleOn { mode: native_device_idle::IdleMode::Off } =>
                return Err("DeviceIdle cannot report idle-on for the off mode".to_owned()),
            HandlerEvent::ReportIdleOff => 4,
            HandlerEvent::ReportActive { .. } => 5,
            HandlerEvent::ReportStationary { .. } => 7,
            HandlerEvent::FinishIdleOperation => 8,
            HandlerEvent::SetConstraintMonitoring { .. } => 10,
        };
        let queued = self.handler
            .send_delayed(
                event,
                u64::try_from(delay_millis.max(0)).unwrap_or(0),
                MessageOptions {
                    what,
                    ..MessageOptions::default()
                },
            );
        match queued {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(format!("DeviceIdle Handler rejected event: {error}")),
        }
    }

    fn remove(&self, kind: HandlerEventKind) -> Result<(), String> {
        let what = match kind {
            HandlerEventKind::WriteConfig => 1,
        };
        self.handler.handler().remove_messages(what);
        Ok(())
    }
}

struct SystemElapsedRealtime;

impl DeviceIdleClock for SystemElapsedRealtime {
    fn elapsed_realtime_millis(&self) -> i64 {
        i64::try_from(native_framework::native_handler_runtime::elapsed_realtime_millis()).unwrap_or(i64::MAX)
    }
}

struct DeviceIdlePackageBridge {
    package: PackageSnapshotAuthority,
}

impl DeviceIdlePackageEffects for DeviceIdlePackageBridge {
    fn package_uid(&self, package_name: &str, user_id: i32) -> Result<Option<i32>, String> {
        self.package.device_idle_package_uid(package_name, user_id)
    }

    fn package_app_id_any_user(&self, package_name: &str) -> Result<Option<i32>, String> {
        self.package
            .device_idle_package_app_id_any_user(package_name)
    }

    fn system_package_app_id(&self, package_name: &str) -> Result<Option<i32>, String> {
        self.package.device_idle_system_package_app_id(package_name)
    }

    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: i32,
        calling_user_id: i32,
    ) -> Result<bool, String> {
        self.package
            .device_idle_filter_app_access(package_name, calling_uid, calling_user_id)
    }
}

struct DeviceIdleSystemConfigBridge {
    system_config: Arc<SystemConfig>,
}

impl DeviceIdleSystemConfigEffects for DeviceIdleSystemConfigBridge {
    fn allow_in_power_save_except_idle(&self) -> Result<Vec<String>, String> {
        Ok(self.system_config.allow_in_power_save_except_idle_insertion().to_vec())
    }

    fn allow_in_power_save(&self) -> Result<Vec<String>, String> {
        Ok(self.system_config.allow_in_power_save_insertion().to_vec())
    }
}

struct DeviceIdleActivityManagerBridge {
    authority: native_activity_manager_runtime::device_idle::ActivityManagerDeviceIdleAuthority,
}

/// AMS retains the same published DeviceIdle local-service runtime that DomainVerification and
/// NetworkPolicy consume. AMS captures this exact reference at systemReady; temporary grants
/// retain their original synchronous type decision and lock-free UI push into this owner.
impl DeviceIdleActivityManagerEffects for DeviceIdleActivityManagerBridge {
    fn set_device_idle_allowlist(
        &self,
        all_app_ids: &[i32],
        except_idle_app_ids: &[i32],
    ) -> Result<(), String> {
        self.authority
            .set_device_idle_allowlist(all_app_ids, except_idle_app_ids)
    }

    fn update_device_idle_temp_allowlist(
        &self,
        complete_app_ids: Option<&[i32]>,
        uid: i32,
        adding: bool,
        duration_millis: i64,
        temp_allowlist_type: i32,
        reason_code: i32,
        reason: Option<&str>,
        calling_uid: i32,
    ) -> Result<(), native_device_idle::DeviceIdleError> {
        self.authority.update_device_idle_temp_allowlist(
            complete_app_ids,
            uid,
            adding,
            duration_millis,
            temp_allowlist_type,
            reason_code,
            reason,
            calling_uid,
        ).map_err(|error| -> native_device_idle::DeviceIdleError { Box::new(error) })
    }

    fn push_messaging_over_quota_behavior(&self) -> Result<i32, String> {
        Err("DeviceIdle push-messaging quota path is outside verification scope".to_owned())
    }
}

struct DeviceIdlePowerBridge {
    owner: Arc<native_power::NativePowerAuthority>,
}

impl DeviceIdlePowerEffects for DeviceIdlePowerBridge {
    fn set_device_idle_allowlist(&self, app_ids: &[i32]) -> Result<(), String> {
        self.owner.set_device_idle_whitelist(app_ids).map_err(|error| error.to_string())
    }

    fn set_device_idle_temp_allowlist(&self, app_ids: &[i32]) -> Result<(), String> {
        self.owner.set_device_idle_temp_whitelist(app_ids).map_err(|error| error.to_string())
    }

    fn set_device_idle_mode(&self, enabled: bool) -> Result<bool, String> {
        self.owner.set_device_idle_mode(enabled).map_err(|error| error.to_string())
    }

    fn set_light_device_idle_mode(&self, enabled: bool) -> Result<bool, String> {
        self.owner.set_light_device_idle_mode(enabled).map_err(|error| error.to_string())
    }
}

struct DeviceIdleBatteryStatsBridge {
    owner: Arc<NativeBatteryStatsDeviceIdleOwner>,
}

impl DeviceIdleBatteryStatsEffects for DeviceIdleBatteryStatsBridge {
    fn note_device_idle_mode(
        &self,
        _mode: native_device_idle::IdleMode,
        _reason: Option<&str>,
        _uid: i32,
    ) -> Result<(), String> {
        Err("BatteryStats idle-mode history is outside verification scope".to_owned())
    }

    fn note_temp_allowlist_start(&self, reason: Option<&str>, uid: i32) -> Result<(), native_device_idle::BatteryStatsCallError> {
        self.owner.note_temp_allowlist_start(reason, uid).map_err(native_device_idle::BatteryStatsCallError::Local)
    }

    fn note_temp_allowlist_finish(&self, reason: Option<&str>, app_id: i32) -> Result<(), native_device_idle::BatteryStatsCallError> {
        self.owner.note_temp_allowlist_finish(reason, app_id).map_err(native_device_idle::BatteryStatsCallError::Local)
    }
}

struct DeviceIdleAppStateBridge {
    owner: NativeAppStateTrackerDeviceIdleOwner,
}

impl DeviceIdleAppStandbyEffects for DeviceIdleAppStateBridge {
    fn set_power_save_exemption_lists(
        &self,
        except_idle_app_ids: &[i32],
        user_app_ids: &[i32],
        temporary_app_ids: &[i32],
    ) -> Result<(), String> {
        self.owner.set_power_save_exemption_list_app_ids(
            except_idle_app_ids,
            user_app_ids,
            temporary_app_ids,
        )
    }
}

struct DeviceIdleBroadcastBridge {
    projection:
        native_activity_manager_runtime::device_idle::ActivityManagerDeviceIdleBroadcastProjection,
}

impl DeviceIdleBroadcastEffects for DeviceIdleBroadcastBridge {
    fn power_save_allowlist_changed(&self) -> Result<(), String> {
        Err("permanent DeviceIdle allowlist broadcast is outside verification scope".to_owned())
    }

    fn power_save_temp_allowlist_changed(&self) -> Result<(), String> {
        self.projection.power_save_temp_allowlist_changed()
    }

    fn idle_mode_changed(
        &self,
        _mode: native_device_idle::IdleMode,
        _ordered: bool,
    ) -> Result<(), String> {
        Err("DeviceIdle mode broadcast is outside verification scope".to_owned())
    }
}

struct SystemServerDeviceIdleDiagnostics;

impl DeviceIdleDiagnostics for SystemServerDeviceIdleDiagnostics {
    fn diagnostic(&self, message: &str) {
        log::error!("DeviceIdle verification path: {message}");
    }
}

struct DeviceIdleLifecycleSystemService {
    owner: NativeDeviceIdleVerificationAllowlistOwner,
}

struct DeviceIdleScreenObserverBridge(Arc<dyn DeviceIdleScreenObserver>);
impl ActivityTaskManagerScreenObserver for DeviceIdleScreenObserverBridge {
    fn on_awake_state_changed(&self, awake: bool) -> Result<(), CallbackFailure> {
        self.0.on_awake_state_changed(awake)
    }
    fn on_keyguard_state_changed(&self, showing: bool) -> Result<(), CallbackFailure> {
        self.0.on_keyguard_state_changed(showing)
    }
}

impl SystemService for DeviceIdleLifecycleSystemService {
    fn name(&self) -> &'static str {
        "com.android.server.DeviceIdleController"
    }

    fn on_start(&self) -> Result<(), String> {
        self.owner.on_start().map_err(|error| error.to_string())
    }

    fn on_start_typed(&self) -> Result<(), native_system_service::SystemServicePhaseFailure> {
        self.owner.on_start().map_err(native_system_service::SystemServicePhaseFailure::Original)
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        if phase == PHASE_SYSTEM_SERVICES_READY {
            self.owner.on_system_services_ready().map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn on_boot_phase_typed(&self, phase: i32)
        -> Result<(), native_system_service::SystemServicePhaseFailure> {
        if phase == PHASE_SYSTEM_SERVICES_READY {
            self.owner.on_system_services_ready()
                .map_err(native_system_service::SystemServicePhaseFailure::Original)?;
        }
        Ok(())
    }
}

/// The narrow in-process call edge from Package's install effect to BackupManagerService.
///
/// This adapter owns no install, user, or Backup state.  It preserves the `system_server`
/// Binder identity that `InstallPackageHelper` presents to `IBackupManager` and maps only the
/// ownership handoff of the positive Package install token.
struct PackageBackupRestoreBridge {
    authority: Arc<BackupInstallRestoreAuthority>,
}

impl PackageInstallBackupRestore for PackageBackupRestoreBridge {
    fn is_user_ready_for_backup(&self, user_id: i32) -> Result<bool, String> {
        self.authority.is_user_ready_for_backup(
            BackupCallerIdentity {
                uid: SYSTEM_UID,
                user_id: USER_SYSTEM,
                interact_across_users_full: true,
            },
            user_id,
        )
    }

    fn restore_at_install(
        &self,
        user_id: i32,
        package_name: &str,
        token: i32,
    ) -> Result<PackageInstallBackupRestoreSubmission, String> {
        match self.authority.restore_at_install(
            BackupCallerIdentity {
                uid: SYSTEM_UID,
                user_id: USER_SYSTEM,
                interact_across_users_full: true,
            },
            user_id,
            package_name,
            token,
        )? {
            RestoreAtInstallSubmission::Accepted { .. } => {
                Ok(PackageInstallBackupRestoreSubmission::Accepted)
            }
            RestoreAtInstallSubmission::UserNotReady => {
                Ok(PackageInstallBackupRestoreSubmission::UserNotReady)
            }
        }
    }
}

#[cold]
#[inline(never)]
fn prepare_system_server_process() -> SystemServerRuntime {
    // Original AndroidRuntime SQLiteGlobal registration, before any database consumer. The
    // Native host enters it explicitly; the same original C++ implementation owns engine setup.
    native_framework::native_sqlite_runtime::initialize_native_runtime();

    // SystemServer.run initializes timezone properties before Binder/Looper and service startup.
    // This calls the single SystemTimeZone owner, which shares the original ZoneInfoDb DATA.
    native_system_time_zone::initialize()
        .unwrap_or_else(|error| fatal(format_args!("SystemTimeZone initialization failed: {error}")));

    // SystemServer.run, before service construction and Provider installation. Keep these fields
    // in their original shared Framework owners, not in Settings or a host-local configuration.
    // SystemServer.java805/807: separate original Framework policies, before SQLite defaults.
    // The PermissionController Application invokes the same owner in its own process.
    native_framework::native_framework_binder_client::set_warn_on_blocking(true);
    native_framework::native_package_item_info::force_safe_labels();
    native_framework::native_sqlite_runtime::set_default_sync_mode(Some("FULL"));
    native_framework::native_sqlite_runtime::compatibility_wal_init_empty();
    // SystemServer.java851 enables the original shared Parcel exception stack header.
    native_framework::native_bundle::set_should_defuse(true);
    native_framework::native_parcel_owner::set_stack_trace_parceling(true);

    // API-34 SystemServer configures the process-wide libbinder scheduler/thread limit before any
    // pool thread exists. This Zygote child owns the same phase directly; the returned proof
    // leaves one explicit composition interval for process-global transaction callbacks.
    let configured_binder = SystemServerRuntime::configure_binder_before_pool()
        .unwrap_or_else(|error| fatal(format_args!("Binder configuration failed: {error}")));
    let binder_callback_registration = configured_binder
        .begin_transaction_callback_registration()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Binder callback-registration setup failed: {error}"
            ))
        });
    NativeStrictMode::register_process_binder_callbacks().unwrap_or_else(|error| {
        fatal(format_args!(
            "system_server StrictMode Binder callback registration failed: {error}"
        ))
    });
    binder_callback_registration
        .complete()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "system_server StrictMode Binder callback registration completion failed: {error}"
            ))
        });
    BinderProcess::start_for_app_process()
        .unwrap_or_else(|error| fatal(format_args!("Binder pool start failed: {error}")));
    let runtime = SystemServerRuntime::prepare_after_binder_pool(configured_binder)
        .unwrap_or_else(|error| fatal(format_args!("Runtime preparation failed: {error}")));

    // SystemServer.run: after the main Looper/native-services load, before
    // createSystemContext. Match initZygoteChildHeapProfiling's existing Bionic
    // call, including its ignored result. Zygote's M_SET_ZYGOTE_CHILD otherwise
    // leaves this process unprofileable, even when heapprofd requests it.
    #[cfg(target_os = "android")]
    unsafe {
        extern "C" {
            fn android_mallopt(opcode: i32, arg: *mut std::ffi::c_void, size: usize) -> bool;
        }
        const M_INIT_ZYGOTE_CHILD_PROFILING: i32 = 1;
        android_mallopt(M_INIT_ZYGOTE_CHILD_PROFILING, std::ptr::null_mut(), 0);
    }

    // API-34 never calls StrictMode.initThreadDefaults for system_server's main thread; its
    // initial BlockGuard/Binder policy is therefore the explicit lax mask. Install that same
    // policy after preparing the one main Looper so later ActivityThread provider-startup leases
    // save and restore a real process policy instead of relying on an uninitialized fallback.
    NativeStrictMode::install_current_thread_policy(
        NativeStrictModeThreadPolicyConfiguration::new(NativeStrictModeThreadPolicy::lax()),
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "system_server StrictMode setup failed: {error}"
        ))
    });

    runtime
}

/// Enters the single system_server host after Zygote's child identity specialization.
/// The process retains this image for its full lifetime; no Rust ABI crosses the loader edge.
#[no_mangle]
pub extern "C" fn native_system_server_main() {
    // The image is entered by the specialized Zygote child. Install commonInit's original
    // handler pair before SystemServer creates Binder/service threads, not in each owner.
    if !unsafe { native_framework::initialize_runtime_prefix() } { return; }
    if unsafe { getuid() != 1000 || getgid() != 1000 } {
        fatal("system_server image requires the specialized system UID/GID");
    }

    // Original SystemServer constructor672–679 captures these once. In particular a
    // restarted system_server must not emit the cold-boot SYSTEM_SERVER_READY atom.
    let system_server_start_count = match native_framework::native_system_properties::get_int(
        "sys.system_server.start_count", 0) {
        Ok(count) => count.wrapping_add(1),
        Err(error) => {
            pend_run_tail_callback_failure(
                native_framework::native_handler_runtime::CallbackFailure::new(error));
            return;
        }
    };
    let runtime_start_elapsed = native_framework::native_handler_runtime::elapsed_realtime_millis();
    let runtime_start_uptime = native_framework::native_handler_runtime::uptime_millis();
    let runtime_restarted = system_server_start_count > 1;
    // Original run772 creates t before property publication. Old other pre-services
    // timing consumers remain unpaired; this same t is used below for StartServices/AMS.
    let mut startup_trace = match StartServicesTrace::new() {
        Ok(timing) => timing,
        Err(failure) => { pend_run_tail_callback_failure(failure); return; }
    };
    // Original run777–779 publishes the captured fields before service construction.
    for (property, value) in [
        ("sys.system_server.start_count", system_server_start_count.to_string()),
        ("sys.system_server.start_elapsed", runtime_start_elapsed.to_string()),
        ("sys.system_server.start_uptime", runtime_start_uptime.to_string()),
    ] {
        if let Err(error) = native_framework::native_system_properties_values_owner::SystemProperties::set_str(property, &value) {
            pend_run_tail_callback_failure(
                native_framework::native_property_invalidated_cache::property_write_failure(error));
            return;
        }
    }

    let runtime = prepare_system_server_process();

    // Read the same Build state inherited from Zygote preload, not a second system_server
    // property snapshot. Package's Arc is a view of that process-shared owner allocation.
    let runtime_abi_facts = boot_runtime_abi_facts()
        .unwrap_or_else(|error| fatal(format_args!("Boot runtime ABI facts failed: {error}")));

    // Package retains apexd facts; Resources independently owns the inherited system graph and
    // its default configuration. Zygote invokes the resource preload owner before this fork;
    // failed parent construction is retried by the same lazy Resources.getSystem owner.
    let package_boot_preflight = PackageBootPreflight::prepare()
        .unwrap_or_else(|error| fatal(format_args!("Package boot preflight failed: {error}")));
    // SystemServer.createSystemContext calls ActivityThread.systemMain before bootstrap services,
    // including PlatformCompat and ActivityManager. The system ActivityThread therefore prepares
    // its distinct Handler and application-thread Binder now; its AMS extension is attached only
    // after the real ActivityManager facade exists, before setSystemProcess.
    let system_activity_thread = Arc::new(match
        NativeSystemActivityThread::prepare_on_system_server_main(
            &runtime.main_handler(),
            // ContextImpl's own mkdir/chmod effect is process-local, including in system_server;
            // it does not wait for installd or manufacture an AppData/Storage readiness receipt.
            NativeApplicationContext::new_with_strict_mode(
                Arc::new(native_framework::native_activity_thread_runtime::LocalContextAppDataEffects),
                NativeStrictMode::implicit_direct_boot_operations(),
            ),
        ) {
            Ok(activity_thread) => activity_thread,
            Err(native_framework::native_activity_thread_runtime::ActivityThreadError::Startup(
                native_framework::native_activity_thread_runtime::ActivityThreadStartupError::Original(failure)
            )) => {
                // createSystemContext precedes StartServices' catch boundary. Transfer
                // the same escaping Throwable lease to Thread's uncaught path.
                let error = native_system_service::SystemServerInitTaskError::from_callback_failure(
                    failure.to_string(), failure);
                unsafe { native_thread_client::pend_uncaught(error.exception().clone_failure()); }
                return;
            }
            Err(error) => fatal(format_args!("system ActivityThread failed: {error}")),
        });

    // This is an external process-main lease, not a field of the Arc-held
    // ActivityThread or any registered receiver/service that can point back to
    // it. Ordinary return/error therefore retires the inward graph even when
    // those native Arc back edges prevent the last ActivityThread Drop.
    let receiver_graph_owner = system_activity_thread.receiver_graph_owner_exit_lease();

    // SystemServer.createSystemContext sets this theme immediately after systemMain returns.
    if let Err(failure) = system_activity_thread.application_context()
        .set_theme(system_server_resource_ids::THEME_DEVICEDEFAULT_SYSTEM) {
        let error = native_system_service::SystemServerInitTaskError::from_callback_failure(
            failure.to_string(), failure);
        unsafe { native_thread_client::pend_uncaught(error.exception().clone_failure()); }
        return;
    }
    {
        let system_ui_context = match system_activity_thread.system_ui_context(0) {
            Ok(context) => context,
            Err(failure) => {
                // createSystemContext is before the StartServices try. Preserve its uncaught
                // Throwable without emitting that later catch's service-failure records.
                let error = native_system_service::SystemServerInitTaskError::from_callback_failure(
                    failure.to_string(), failure);
                unsafe { native_thread_client::pend_uncaught(error.exception().clone_failure()); }
                return;
            }
        };
        if let Err(failure) = system_ui_context
            .set_theme(system_server_resource_ids::THEME_DEVICEDEFAULT_SYSTEM) {
            let error = native_system_service::SystemServerInitTaskError::from_callback_failure(
                failure.to_string(), failure);
            unsafe { native_thread_client::pend_uncaught(error.exception().clone_failure()); }
            return;
        }
    }

    // Original SystemServer.run 888, after createSystemContext has completed. This is
    // only the reached Bluetooth portion of ActivityThread.initializeMainlineModules;
    // the other mainline initializers are not declared complete by this call.
    if let Err(failure) = native_framework::native_activity_thread_package_manager::
        initialize_bluetooth_mainline_module() {
        unsafe { native_thread_client::pend_uncaught(
            failure.into_future_completion().clone_failure()); }
        return;
    }

    // This is the sole RRO-resolved framework Package configuration in system_server. AMS
    // consumes only the AppExitInfo capacity below; the complete same generation is moved into
    // PackageManager's core inputs after User recovery. Neither owner reloads framework-res.
    let framework_package_config = native_framework::native_system_resources::framework_configuration()
        .map(FrameworkPackageConfig::from_system_resources)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Framework Package configuration failed: {error}"
            ))
        });
    let app_exit_info_history_capacity = framework_package_config
        .app_exit_info_history_capacity()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Framework AppExitInfo history configuration failed: {error}"
            ))
        });
    let telephony_framework_resources = framework_package_config.live_resources();
    let device_policy_framework_resources = framework_package_config.live_resources();
    let role_legacy_resources = framework_package_config.role_legacy_resources();

    // AOSP creates SystemServiceManager and starts its one boot-only fixed executor immediately
    // after the system context. UserManagerInternal is not available until Package constructs
    // User, so this write-once source preserves LocalServices' late lookup without a fake user.
    let system_service_users = Arc::new(SystemServiceUserSource::new());
    let debuggable_build = runtime_abi_facts.is_debuggable();
    let sync_build_fingerprint = runtime_abi_facts.build_fingerprint().to_owned();
    let low_ram_device = native_framework::native_activity_manager_framework_client::is_low_ram_device_static()
        .unwrap_or_else(|error| fatal(format_args!("low-RAM detection failed: {error}")));
    let mut system_service_manager =
        SystemServiceManager::new(system_service_users.clone())
            .unwrap_or_else(|error| fatal(format_args!(
                "SystemServiceManager processor query failed: {error}")));
    system_service_manager.set_start_info(
        runtime_restarted, runtime_start_elapsed, runtime_start_uptime);
    system_service_manager.publish_original_local_service().unwrap_or_else(|error| fatal(
        format_args!("SystemServiceManager original LocalServices publication failed: {error}")));
    let system_server_init_pool = SystemServerInitThreadPool::start().unwrap_or_else(|error| {
        fatal(format_args!(
            "SystemServer init thread pool failed: {error}"
        ))
    });

    // Original SystemServer.run 908: ENABLE_LAZY_TYPEFACE_INITIALIZATION is true in this
    // source. This precedes services (including IMMS safe-label measurement), not the later
    // StartServices catch. Preserve the same owned failure at the launcher's Thread boundary.
    use native_framework::native_system_fonts::FontPageAdvice;
    let font_page_advice = match native_framework::native_system_properties::get_int(
        "ro.boot.native_font_page_advice", 2).unwrap_or(2) {
        1 => FontPageAdvice::Random,
        2 => FontPageAdvice::RandomAndDiscard,
        _ => FontPageAdvice::Default,
    };
    if let Err(failure) =
        native_framework::native_graphics_typeface::load_preinstalled_system_font_map(font_page_advice)
    {
        unsafe { native_thread_client::pend_uncaught(
            failure.into_future_completion().clone_failure()); }
        return;
    }

    // Bootconfig still selects the unrelated core-recovery deferrals below. Watchdog
    // startup and monitor registration run for both profiles at their original slots.
    let diagnostic_ams_ready_requested = rustutils::system_properties::read_bool(
        "ro.boot.native_core_diagnostic_ams_ready", false,
    ).unwrap_or_else(|error| fatal(format_args!(
        "diagnostic AMS systemReady property read failed: {error}"
    )));
    let core_diagnostic = rustutils::system_properties::read_bool(
        "ro.boot.native_core_diagnostic", false,
    ).unwrap_or_else(|error| fatal(format_args!("core diagnostic flag failed: {error}")))
        || diagnostic_ams_ready_requested;
    // This separately authorized integration stage restores the original Home/persistent/
    // user-unlock path without changing unrelated core-diagnostic exclusions. Default false
    // preserves the existing recovery probe until the paired batch is explicitly deployed.
    let user_boot_integration = diagnostic_ams_ready_requested
        && rustutils::system_properties::read_bool("debug.native_user_boot_integration", false)
            .unwrap_or_else(|error| fatal(format_args!(
                "user boot integration flag failed: {error}")));
    let system_ui_validation = diagnostic_ams_ready_requested
        && rustutils::system_properties::read_bool("ro.boot.native_systemui_validation", false)
            .unwrap_or_else(|error| fatal(format_args!(
                "SystemUI validation boot flag failed: {error}")));
    if system_ui_validation && !user_boot_integration {
        fatal("SystemUI validation requires the AMS system-user boot integration");
    }

    // Original StartServices try begins before the first bootstrap service (Watchdog).
    if let Err(failure) = startup_trace.begin() {
        pend_start_services_callback_failure(failure);
        return;
    }

    // SystemServer.startBootstrapServices: the one plain watchdog Thread starts before the
    // asynchronous ReadingSystemConfig submission. Its separate watchdog.monitor ServiceThread
    // and common HandlerCheckers are constructed by the original Watchdog owner.
    let (watchdog, watchdog_effects) = {
        let watchdog = match native_watchdog::Watchdog::process_shared() {
            Ok(owner) => owner,
            Err(error) => {
                pend_start_services_callback_failure(
                    native_framework::native_handler_runtime::callback_failure_from_io(error));
                return;
            }
        };
        let effects = Arc::new(SystemServerWatchdogEffects::default());
        if let Err(error) = watchdog.start(effects.clone()) {
            pend_start_services_callback_failure(
                native_framework::native_handler_runtime::callback_failure_from_io(error));
            return;
        }
        (Some(watchdog), Some(effects))
    };

    // `SystemServer.startBootstrapServices` submits `SystemConfig::getInstance` as
    // `ReadingSystemConfig` before PlatformCompat and AMS.  The shared SystemConfig API is a
    // process singleton. AOSP discards this task's Future: later consumers call getInstance
    // directly, including retrying construction if the background attempt failed.
    SystemServerInitThreadPool::submit("ReadingSystemConfig", || {
        android_system_config()
            .map(|_| ())
            .map_err(|error| match error.exception() {
                Some(exception) => native_system_service::SystemServerInitTaskError::from_exception(
                    error.to_string(), exception.clone()),
                None => error.to_string().into(),
            })
    })
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "SystemConfig init task submission failed: {error}"
        ))
    });

    // Android constructs and publishes PlatformCompat before ActivityManager and PackageManager.
    // Its original Context/PermissionEnforcer are retained now; each permission call uses the
    // Framework's live AM Singleton. Other owners' operation-specific facts are not eager gates.
    let platform_compat = Arc::new(CompatAuthority::load_android(
        system_activity_thread.application_context(),
        package_boot_preflight
            .active_apexes()
            .iter()
            .map(|apex| apex.mount_path().to_owned()),
    ).unwrap_or_else(|error| fatal(format_args!("PlatformCompat initialization failed: {error}"))));
    let mut platform_compat_composition =
        NativePlatformCompatSystemServerComposition::compose_for_system_server(Arc::clone(
            &platform_compat,
        ))
        .unwrap_or_else(|error| fatal(format_args!("PlatformCompat composition failed: {error}")));
    let platform_compat_binders = platform_compat_composition.published_binders();
    native_framework::native_framework_service_manager::add_service(
        PLATFORM_COMPAT_SERVICE,
        platform_compat_binders.platform_compat.as_binder(),
    )
    .unwrap_or_else(|error| fatal(format_args!("publishing platform_compat failed: {error}")));
    platform_compat_composition
        .publish_native_abi()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "publishing platform_compat_native failed: {error}"
            ))
        });
    // SystemServer installs process-local compatibility callbacks at this exact early boundary;
    // unlike launched apps it has no bindApplication disabled-change payload.
    install_app_compat_callbacks(&[]);

    // AOSP starts Installer before constructing AMS. Installer's reconnect path uses the
    // process-shared BackgroundThread, so realize that singleton directly without creating any
    // ActivityManager owner thread first.
    let android_background_thread = BackgroundThread::process_shared()
        .unwrap_or_else(|error| fatal(format_args!("android.bg construction failed: {error}")));
    let installer = Arc::new(
        NativeInstaller::new(&android_background_thread.handler())
            .unwrap_or_else(|error| fatal(format_args!("Installer construction failed: {error}"))),
    );
    installer.start();

    system_service_manager.start_service(Arc::new(
        crate::device_identifiers_policy_service::DeviceIdentifiersPolicyService::new(
            system_activity_thread.application_context())))
        .unwrap_or_else(|error| fatal(format_args!("DeviceIdentifiersPolicyService start failed: {error}")));

    let uri_system_dir = system_service_manager.ensure_system_directory()
        .unwrap_or_else(|error| fatal(format_args!("UGM system directory failed: {error}")));
    let uri_grants_manager = Arc::new(
        crate::uri_grants_service::UriGrantsManagerService::new(
            system_activity_thread.application_context(), uri_system_dir.clone())
            .unwrap_or_else(|error| fatal(format_args!("UGM construction failed: {error}"))));
    system_service_manager.start_service(uri_grants_manager.clone())
        .unwrap_or_else(|error| fatal(format_args!("UGM start failed: {error}")));

    // PowerStats starts in the original bootstrap interval after UGM and before AMS.
    // Its lifecycle, not this host, owns conditional LocalServices publication, the plain Binder,
    // and phase callbacks. Each preceding service retains its own lifecycle and authority.
    let power_stats_environment =
        native_framework::AndroidUserStorageEnvironment::from_process_environment()
            .unwrap_or_else(|error| {
                fatal(format_args!("PowerStats Environment roots failed: {error}"))
            });
    system_service_manager
        .start_service(Arc::new(PowerStatsServiceLifecycle::new(
            PowerStatsLifecycleDependencies {
                context: system_activity_thread.application_context(),
                activity_thread: Arc::clone(&system_activity_thread),
                main_handler: system_activity_thread.main_thread_handler(),
                system_de_directory: power_stats_environment
                    .data_directory()
                    .join("system_de")
                    .join("0"),
            },
        )))
        .unwrap_or_else(|error| fatal(format_args!("PowerStats start failed: {error}")));

    // Both original IStats endpoints must be published before vendor atom clients can use them.
    unsafe { native_system_server_start_stats_services() };

    // ABI-INTEROP: AOSP publishes MemtrackProxy before ActivityManager can query memory.
    unsafe { native_system_server_start_memtrack_proxy() };

    // Host-owned service registrations below still use this real process identity.
    let service_pid = unsafe { getpid() };
    if service_pid <= 0 {
        fatal(format_args!("system_server returned invalid process ID {service_pid}"));
    }
    // ContextImpl's constructor already created this resolver using ActivityThread's
    // provider/death/H authorities. Host consumers retain it, never rebind a late replacement.
    let system_content_resolver = system_activity_thread.application_context().content_resolver()
        .unwrap_or_else(|error| fatal(format_args!("system Context ContentResolver failed: {error}")));
    let settings_consumers = attach_d01_d03_settings_consumers(system_content_resolver.clone())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "D01-D03 Settings consumer attachment failed: {error}"
            ))
        });
    // One lazy Framework/Settings client, retained before AMS's PackageWatchdog and the later Power/DMS consumers.
    // Construction performs no provider/service lookup and adds no readiness prerequisite.
    let system_device_config_client =
        NativeDeviceConfigClient::connect_with_resolver("android", system_content_resolver.clone()).unwrap_or_else(|error| {
            fatal(format_args!("system DeviceConfig client construction failed: {error}"))
        });
    let system_context_sdk = system_activity_thread.application_context().for_application_attach();
    let system_config_sdk = native_framework::native_content_settings_client::config_sdk::as_sdk(
        &system_content_resolver);
    let system_device_config = SystemServerDeviceConfig::new(
        native_framework::native_context_sdk::Context::from_borrowed(&system_context_sdk),
        system_config_sdk.clone());

    // ActivityManagerService owns these Handler/Looper identities and constructs them as part of
    // its bootstrap boundary. Starting this runtime reuses the exact android.bg singleton above;
    // it is not service publication, and the `activity` Binder remains gated on the complete
    // D02/D03 owner graph. android.bg is not moved into THREAD_GROUP_SYSTEM here; AOSP performs
    // that only after the first OOM adjustment has synchronized system_server's process state.
    let mut activity_manager_runtime = ActivityManagerRuntime::start()
        .unwrap_or_else(|error| fatal(format_args!("ActivityManager runtime failed: {error}")));
    let oom_adj_profiler = activity_manager_runtime.oom_adj_profiler();
    // Retain the same PackageWatchdog before BatteryStats restoration, as in AMS's
    // constructor. The existing later Native ActiveServices/Broadcast composition split
    // remains a separate constructor-order gap, not a claim of full AMS equivalence.
    let package_watchdog = package_watchdog_integration::construct(
        &system_activity_thread, &system_device_config, &runtime.main_handler(),
        android_background_thread.handler())
        .unwrap_or_else(|error| fatal(format_args!("AMS PackageWatchdog construction failed: {error}")));
    // One original AMS BatteryCallback, retained by BatteryStats before readLocked. The
    // existing Native component graph is paired below, before BatteryService can produce
    // any charging message; an absent projection is a Native wiring error, not an AOSP null.
    let battery_stats_callback = Arc::new(ActivityManagerBatteryStatsResetBridge {
        profiler: Arc::clone(&oom_adj_profiler), broadcasts: OnceCell::new(),
        app_profiler: activity_manager_runtime.app_profiler(),
    });
    // The one BatteryStatsService is an AMS-constructor dependency, not a DeviceIdle-owned
    // service constructed after Package. Defaults, history recovery and external-stats policy
    // remain inside the original BatteryStats owner. Its user source resolves the real User
    // authority when collection reaches it; no bootstrap user snapshot is substituted here.
    let battery_stats_device_idle = match NativeBatteryStatsDeviceIdleOwner::start_production(
        native_battery_stats_device_idle::BatteryStatsProductionDependencies {
            application_context: system_activity_thread.application_context(),
            background_handler: android_background_thread.handler(),
            system_dir: system_service_manager.ensure_system_directory().unwrap_or_else(|error| {
                fatal(format_args!("AMS system directory failed: {error}"))
            }),
            user_info: system_service_users.clone(),
            reset_callback: battery_stats_callback.clone(),
        },
    ) {
        Ok(owner) => owner,
        Err(error) => { pend_run_tail_callback_failure(error.into_callback_failure()); return; }
    };
    // API 34 constructs the profiler before BatteryStatsService.create, installs AMS as its
    // callback before readLocked, then samples the restored mOnBattery only after create returns.
    oom_adj_profiler.battery_power_changed(battery_stats_device_idle.is_on_battery());
    // IoThread is the one process-shared `android.io` ServiceThread. AppExitInfoTracker owns
    // its I/O handoffs there; it is not substituted with PackageManagerBg or android.bg.
    let android_io_thread = IoThread::process_shared()
        .unwrap_or_else(|error| fatal(format_args!("android.io construction failed: {error}")));
    let activity_manager_processes = match ActivityManagerProcessOwner::start(
            &activity_manager_runtime,
            platform_compat.clone(),
            (&android_io_thread.handler(),
            ActivityManagerAppExitInfoConfig {
                files: AppExitInfoFiles::for_data_root("/data"),
                history_capacity: app_exit_info_history_capacity,
            }),
            || native_activity_manager_service::attach_policy::AutomaticHeapDumpFields::read(
                &system_activity_thread.application_context(), debuggable_build,
                system_server_resource_ids::CONFIG_DEBUGENABLEAUTOMATICSYSTEMSERVERHEAPDUMPS,
                system_server_resource_ids::CONFIG_DEBUGSYSTEMSERVERPSSTHRESHOLDBYTES,
                system_server_resource_ids::CONFIG_DEFAULTIMPERCEPTIBLEKILLINGEXEMPTIONPKGS,
                system_server_resource_ids::CONFIG_DEFAULTIMPERCEPTIBLEKILLINGEXEMPTIONPROCSTATES),
            || {
                let context = system_activity_thread.application_context();
                // ActivityManagerConstants reads these six values on its original Context,
                // then schedules the watcher update before reading customizedMaxCached.
                Ok(native_activity_manager_service::attach_policy::BinderHeavyHitterResourceDefaults {
                    watcher_enabled: context.context_boolean_classified(
                        system_server_resource_ids::CONFIG_DEFAULTBINDERHEAVYHITTERWATCHERENABLED)
                        .map_err(|error| error.to_string())?,
                    watcher_batch_size: context.context_integer(
                        system_server_resource_ids::CONFIG_DEFAULTBINDERHEAVYHITTERWATCHERBATCHSIZE)?,
                    watcher_threshold: context.context_float(
                        system_server_resource_ids::CONFIG_DEFAULTBINDERHEAVYHITTERWATCHERTHRESHOLD)
                        .map_err(|error| error.to_string())?,
                    auto_sampler_enabled: context.context_boolean_classified(
                        system_server_resource_ids::CONFIG_DEFAULTBINDERHEAVYHITTERAUTOSAMPLERENABLED)
                        .map_err(|error| error.to_string())?,
                    auto_sampler_batch_size: context.context_integer(
                        system_server_resource_ids::CONFIG_DEFAULTBINDERHEAVYHITTERAUTOSAMPLERBATCHSIZE)?,
                    auto_sampler_threshold: context.context_float(
                        system_server_resource_ids::CONFIG_DEFAULTBINDERHEAVYHITTERAUTOSAMPLERTHRESHOLD)
                        .map_err(|error| error.to_string())?,
                })
            },
            || system_activity_thread.application_context().system_context_string_array(
                system_server_resource_ids::CONFIG_KEEP_WARMING_SERVICES),
            || system_activity_thread.application_context().context_integer(
                system_server_resource_ids::CONFIG_CUSTOMIZEDMAXCACHEDPROCESSES),
        ) {
        Ok(owner) => Arc::new(owner),
        Err(native_activity_manager_service::process_owner::ProcessOwnerStartFailure::Original(failure)) => {
            pend_start_services_callback_failure(failure);
            return;
        }
        Err(error) => fatal(format_args!("ActivityManager process owner failed: {error}")),
    };
    // The existing core-recovery diagnostic explicitly defers this independent
    // periodic policy, not AMS boot completion, readiness or an H27 callback.
    // Constants already holds the original async MainHandler from construction.
    // Normal product construction preserves its original scheduling/unfinished
    // CPU/phantom receiver. This is the same one core_diagnostic selection above.
    if core_diagnostic {
        activity_manager_processes.constants()
            .defer_periodic_power_checks_for_core_diagnostic();
    }
    // AMS's ProcessCpuTracker and ProcessList are distinct owners. AppProfiler retains their
    // original path and BatteryStatsImpl's monitor is acquired before mPidsSelfLocked.
    activity_manager_runtime.app_profiler()
        .attach_cpu_processes(activity_manager_processes.processes())
        .unwrap_or_else(|error| fatal(format_args!("AppProfiler ProcessList attachment failed: {error}")));
    activity_manager_processes.processes()
        .attach_cpu_profiler(&activity_manager_runtime.app_profiler())
        .unwrap_or_else(|error| fatal(format_args!("ProcessList AppProfiler attachment failed: {error}")));
    let profiler_battery_stats = Arc::clone(&battery_stats_device_idle);
    activity_manager_runtime.app_profiler()
        .attach_cpu_stats_sink(Arc::new(move |snapshot, resolve, should_schedule_write| {
            let samples = snapshot.map(|snapshot| snapshot.stats.iter().map(|stat|
                native_battery_stats_device_idle::ActivityManagerCpuSample {
                    pid: stat.pid, uid: stat.uid, name: stat.name.clone(),
                    user_ms: stat.rel_utime, system_ms: stat.rel_stime,
                    working: stat.working,
                }).collect::<Vec<_>>());
            let sample_and_times = match (snapshot, samples.as_deref()) {
                (Some(snapshot), Some(samples)) => Some((samples, snapshot.times)),
                _ => None,
            };
            profiler_battery_stats.record_cpu_stats_and_maybe_schedule_write_for_activity_manager(
                sample_and_times, resolve, should_schedule_write)
        }))
        .unwrap_or_else(|error| fatal(format_args!("AppProfiler CPU owner attachment failed: {error}")));
    // ActiveServices and its paired UserController exist before PMS in API 34. The same owner is
    // retained until the post-Package `start_with_early_services` handoff can atomically attach
    // Package, NativeUser, Permission, and AppOps; this host must never create a second
    // UserController through ProcessList.
    let mut activity_manager_early_services = match ActivityManagerEarlyServicesOwner::start(
        &activity_manager_runtime,
        activity_manager_processes.as_ref(),
        platform_compat.clone(),
        Arc::new(NativeAnrTraceSource),
    ) {
        Ok(owner) => owner,
        Err(native_activity_manager_service::process_owner::ProcessOwnerStartFailure::Original(failure)) => {
            pend_start_services_callback_failure(failure);
            return;
        }
        Err(error) => fatal(format_args!("ActivityManager early services construction failed: {error}")),
    };
    activity_manager_early_services.services()
        .attach_battery_stats(Arc::clone(&battery_stats_device_idle))
        .unwrap_or_else(|error| fatal(format_args!(
            "AMS ActiveServices BatteryStats member attachment failed: {error}")));
    activity_manager_early_services.pending_intents()
        .attach_alarm_source(Arc::new(PendingIntentAlarmLocalSource))
        .unwrap_or_else(|error| fatal(format_args!(
            "PendingIntent AlarmManagerInternal route failed: {error}")));

    // AppOps is an AMS constructor-owned service, before AppRestriction/PMS/Permission.
    // ProcessStats and the earlier UserController/PendingIntent split remain incomplete;
    // AMS.onStart below continues to report that missing original prefix explicitly.
    // Constructor metadata and attribution trust use their original Context/Framework queries.
    // Management's separate Permission projection is acquired only at its later attachment.
    let appops_permission_source = Arc::new(NativeAppOpsPermissionSource::new(
        system_activity_thread.application_context().permission_info_view(),
        system_activity_thread.application_context().string_view(),
    ));
    let appops_environment = NativeAppOpsProductionEnvironment::new(
        activity_manager_runtime.permission_authority(),
        activity_manager_runtime.uid_state_authority(),
        appops_permission_source.clone(),
        system_activity_thread.application_context().attribution_trust_view(),
        system_activity_thread.application_context().users_view(),
        system_activity_thread.application_context().system_services_view(),
    );
    let mut appops =
        NativeAppOpsOwner::compose_for_system_server(NativeAppOpsSystemServerDependencies {
            data_root: PathBuf::from("/data"),
            // init.zygote64.rc eagerly preloads before forkSystemServer. AppOpsManager is in
            // config/preloaded-classes; its static sAppOpInfos initialization calls
            // getSystemAlertWindowDefault with currentApplication == null. Preserve that
            // inherited immutable result, not a new post-PMS low-RAM/leanback calculation.
            system_alert_window_default: MODE_DEFAULT,
            activity_manager_handler: activity_manager_runtime.main_handler(),
            background_handler: activity_manager_runtime.background_handler(),
            foreground_handler: || FgThread::process_shared().map(|thread| thread.handler()),
            async_task_executor: AsyncTaskExecutor::process_shared(),
            debuggable: debuggable_build,
            production_environment: appops_environment,
        })
        .unwrap_or_else(|error| fatal(format_args!("AppOps composition failed: {error}")));
    // ProcessList's first UidRecord is created by setSystemProcess. The callback order is
    // BatteryStatsService then AppOpsService; both instances were made in this AMS constructor.
    activity_manager_processes.attach_uid_process_effects(
        Arc::new(ActivityManagerBatteryUidProcessEffects(
            Arc::clone(&battery_stats_device_idle))),
        Arc::new(appops.activity_manager.clone()),
    ).unwrap_or_else(|error| fatal(format_args!(
        "AMS UID process effects attachment failed: {error}")));

    // The early-services owner now retains the original PendingIntentController before this
    // AppRestrictionController. ATMS capture and the earlier ProcessStats/User ordering remain unfinished;
    // this does not claim the complete original AMS construction chain is closed.
    activity_manager_runtime.construct_app_restriction_controller(Arc::new(
        app_restriction_context::AppRestrictionSystemContext(
            system_activity_thread.application_context()),
    )).unwrap_or_else(|error| fatal(format_args!("AppRestrictionController construction failed: {error}")));
    activity_manager_early_services.services().attach_app_restriction_exemptions(
        activity_manager_runtime.app_restriction_controller()
            .unwrap_or_else(|error| fatal(format_args!("AppRestrictionController reference: {error}"))),
    ).unwrap_or_else(|error| fatal(format_args!("ActiveServices AppRestrictionController attachment: {error}")));
    activity_manager_processes.initialize_render_scheduling()
        .unwrap_or_else(|error| fatal(format_args!("AMS render scheduling property failed: {error}")));
    if let Err(error)=activity_manager_early_services.construct_intent_firewall(
        &activity_manager_runtime, activity_manager_processes.as_ref(),
    ){pend_start_services_callback_failure(error);return;}

    // AMS constructs and initializes ATMS before DataLoader, Incremental, and PackageManager.
    // ActivityTaskSupervisor shares the process-global DisplayThread Looper; ATMS itself creates
    // the one TaskChangeNotificationController and retains Task/RecentTasks/LockTask state under
    // one global lock. Its permission edge is AMS's live global decision authority, not a copied
    // grant snapshot or a dependency on the later Permission owner.
    let display_thread = DisplayThread::process_shared().unwrap_or_else(|error| {
        fatal(format_args!("android.display construction failed: {error}"))
    });
    let home_intent_firewall = activity_manager_early_services.intent_firewall()
        .unwrap_or_else(|error| fatal(format_args!("ATMS IntentFirewall source: {error}")));
    let activity_task_manager =
        match ActivityTaskManagerAuthority::new(NativeActivityTaskManagerSystemServerDependencies {
            intent_firewall: Arc::new(move |component: &native_framework::native_intent::ComponentName,
                intent: &native_framework::native_intent::Intent, calling_uid: i32, calling_pid: i32,
                receiving_uid: i32| {
                home_intent_firewall.check_activity(component, intent,
                    u32::try_from(calling_uid).map_err(native_framework::native_handler_runtime::CallbackFailure::new)?, calling_pid,
                    u32::try_from(receiving_uid).map_err(native_framework::native_handler_runtime::CallbackFailure::new)?)
            }),
            display_thread_handler: &display_thread.handler(),
            system_server_main_handler: &runtime.main_handler(),
            permissions: Arc::new(ActivityTaskPermissionBridge {
                authority: activity_manager_runtime.permission_authority(),
            }),
            resources: Arc::new(ActivityTaskManagerFrameworkResources {
                resources: telephony_framework_resources.clone(),
                context: system_activity_thread.application_context(),
            }),
            context: system_activity_thread.application_context(),
            system_thread: Arc::clone(&system_activity_thread),
            ui_context: match system_activity_thread.system_ui_context(0) {
                Ok(context) => context,
                Err(failure) => {
                    pend_start_services_callback_failure(failure);
                    return;
                }
            },
            system_directory: system_service_manager.ensure_system_directory()
                .unwrap_or_else(|error| fatal(format_args!(
                    "ATMS system directory lookup failed: {error}"))),
        }) {
            Ok(owner) => owner,
            Err(error @ (native_activity_task_manager::ActivityTaskManagerError::UpdateLockConstruction(_)
                | native_activity_task_manager::ActivityTaskManagerError::FactoryTestOriginal(_)
                | native_activity_task_manager::ActivityTaskManagerError::ConfigurationOriginal(_))) => {
                pend_start_services_callback_failure(error.into_callback_failure());
                return;
            }
            Err(error) => fatal(format_args!("ATMS construction failed: {error}")),
        };
    if core_diagnostic {
        activity_task_manager.defer_advanced_home_handoff_for_core_diagnostic();
    }
    activity_task_manager.attach_configuration_settings(settings_consumers.integers())
        .unwrap_or_else(|error| fatal(format_args!("ATMS Settings attachment failed: {error}")));
    activity_task_manager
        .attach_system_ready_assist_source(Arc::new(ActivityTaskManagerAssistSource))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ATMS systemReady AssistUtils attachment failed: {error}"
            ))
        });
    activity_task_manager
        .attach_system_ready_vr_source(Arc::new(ActivityTaskManagerVrSource))
        .unwrap_or_else(|error| {
            fatal(format_args!("ATMS systemReady VrManagerInternal attachment failed: {error}"))
        });

    // AMS constructs ATMS before starting either Lifecycle. Register the one original
    // ATMS Lifecycle first so its Binder, Internal service and later user callbacks all
    // reference this same instance; then register AMS Lifecycle as in SystemServer.java.
    if !system_service_manager.start_service(Arc::new(
        activity_task_manager_lifecycle::ActivityTaskManagerLifecycleSystemService::new(
            Arc::clone(&activity_task_manager),
        ),
    )).unwrap_or_else(|error| fatal(format_args!("ATMS Lifecycle start failed: {error}"))) {
        fatal("ATMS Lifecycle was already registered");
    }
    // AMS constructor reads the just-published ATMS LocalService after ATMS.initialize.
    let ams_activity_task_internal =
        native_activity_task_manager::ActivityTaskManagerLocalServiceLease::get().map(Arc::new);
    let ams_uri_grants_internal =
        native_uri_grants_internal_client::UriGrantsManagerInternal::get().map(Arc::new);
    // ProcessRecord later allocates one WPC from this exact ATMS under AMS's process lock;
    // ProcessList must have the binding before setSystemProcess's first record.
    activity_manager_processes.attach_activity_task_manager_processes(
        Arc::clone(&activity_task_manager),
    ).unwrap_or_else(|error| fatal(format_args!(
        "AMS ATMS process binding failed: {error}")));

    // Original AMS Lifecycle is registered before DataLoader/Package. onStart publishes
    // BatteryStats then AppOps's original publication; missing ProcessStats/AMI work is still
    // reported before a successful start. onBootPhase updates the same AMS mBootPhase.
    let process_stats_internal = match process_stats_internal::ProcessStatsInternalOwner::new(
        activity_manager_runtime.process_stats_pss_requester()) {
        Ok(owner) => owner,
        Err(failure) => {
            pend_start_services_callback_failure(failure);
            return;
        }
    };
    activity_manager_early_services.attach_process_stats_direct_lease(
        &activity_manager_runtime, process_stats_internal.direct_lease(),
    ).unwrap_or_else(|error| fatal(format_args!(
        "AMS ProcessStats direct attachment failed: {error}")));
    let activity_manager_internal = native_activity_manager_service::local_service::ActivityManagerLocalService::new(
        &activity_manager_runtime, activity_manager_processes.as_ref(),
        &activity_manager_early_services,
        activity_manager_runtime.app_restriction_controller()
            .unwrap_or_else(|error| fatal(format_args!("AMS AppRestriction callback projection failed: {error}"))),
        Arc::clone(&battery_stats_device_idle));
    let activity_manager_lifecycle = Arc::new(
        activity_manager_lifecycle::ActivityManagerLifecycleSystemService::new(
            activity_manager_runtime.boot_phase_state(), Arc::clone(&battery_stats_device_idle),
            Arc::clone(&package_watchdog),
            appops.publication(),
            Arc::clone(&process_stats_internal),
            Arc::clone(&activity_manager_internal),
            activity_manager_runtime.app_profiler(),
            Arc::clone(&activity_task_manager),
            activity_manager_early_services.pending_intents(),
            activity_manager_early_services.services()));
    system_service_manager.start_service(activity_manager_lifecycle.clone())
        .unwrap_or_else(|error| fatal(format_args!("AMS Lifecycle start failed: {error}")));

    // API-34 starts and publishes DataLoaderManager immediately after AMS creates
    // ActiveServices and before IncrementalService/PMS. Its sole HandlerThread remains owned by
    // DataLoaderManager; D03 contributes only the normal system-context bind/unbind route.
    let data_loader_manager =
        compose_native_data_loader_manager(NativeDataLoaderManagerSystemServerDependencies {
            diagnostics: Arc::new(SystemServerDataLoaderDiagnostics),
        })
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DataLoaderManager composition failed: {error}"
            ))
        });
    data_loader_manager
        .attach_active_services(Arc::new(DataLoaderActiveServicesBridge::new(
            activity_manager_early_services.system_service_route(),
        )))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DataLoaderManager ActiveServices attachment failed: {error}"
            ))
        });
    let data_loader_manager_binder = data_loader_manager
        .release_binder_for_publication()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DataLoaderManager Binder release failed: {error}"
            ))
        });
    native_framework::native_framework_service_manager::add_service(
        native_data_loader::DATA_LOADER_MANAGER_SERVICE_NAME,
        data_loader_manager_binder.as_binder(),
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "publishing dataloader_manager failed: {error}"
        ))
    });
    data_loader_manager
        .mark_published()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DataLoaderManager publication failed: {error}"
            ))
        });
    // PackageInstallerService obtains this same already-published local Binder in its API-34
    // constructor. Keep the typed client for that later owner composition.
    let data_loader_manager_client =
        NativeDataLoaderManagerClient::new(data_loader_manager_binder.clone());

    // The mature C++ IncrementalService is the next API-34 bootstrap owner. It publishes its
    // existing Binder and retains its own workers; PackageInstaller receives only this lifecycle
    // token after PMS constructs its nested service.
    let incremental_service = IncrementalServiceOwner::start()
        .unwrap_or_else(|error| fatal(format_args!("IncrementalService start failed: {error}")));
    let incremental_service_handle = incremental_service.handle();
    let incremental_stage_cleanup = incremental_service.package_installer_stage_cleanup();
    let incremental_package_native_library_effects =
        incremental_service.package_native_library_effects();

    // The same Watchdog already started before ReadingSystemConfig for both profiles.
    // Original bootstrap position: Power follows IncrementalService and precedes Thermal/PMS.
    let power = Arc::new(PowerLifecycleSystemService {
        owner: native_power::NativePowerSystemServer::construct(native_power::PowerConstructionDependencies {
            context: system_activity_thread.application_context(),
            settings: settings_consumers.power(),
            main_handler: system_activity_thread.main_thread_handler(),
            device_config: system_device_config.clone(),
            activity_thread: Arc::clone(&system_activity_thread),
            core_diagnostic,
        }).unwrap_or_else(|error| fatal(format_args!("Power construction failed: {error}"))),
    });
    system_service_manager.start_service(power.clone())
        .unwrap_or_else(|error| fatal(format_args!("Power onStart failed: {error}")));
    let diagnostic_stop = if core_diagnostic {
        rustutils::system_properties::read("ro.boot.native_core_diagnostic_stop")
            .unwrap_or_else(|error| fatal(format_args!("diagnostic stop flag failed: {error}")))
    } else { None };
    if diagnostic_stop.as_deref() == Some("power") {
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "SystemServer",
            "CORE DIAGNOSTIC: original Power constructor/onStart returned; same Binder/LocalService owner retained; original Watchdog active. Stopped before Thermal/DMS/PMS, NOT completed boot");
        let result = runtime.run();
        receiver_graph_owner.retire();
        result.unwrap_or_else(|error| fatal(format_args!("Power diagnostic main Looper failed: {error}")));
        fatal("Power diagnostic main Looper returned");
    }

    system_service_manager.start_service(Arc::new(
        crate::thermal_service::ThermalLifecycle::new(system_activity_thread.application_context())
            .unwrap_or_else(|error| fatal(format_args!("Thermal construction failed: {error}")))))
        .unwrap_or_else(|error| fatal(format_args!("Thermal onStart failed: {error}")));
    if diagnostic_stop.as_deref() == Some("thermal") {
        // Exercise the existing Context-cached Framework client used by LogicalDisplayMapper,
        // including its ordered power/thermalservice lookup and shared invalidation cache.
        // This diagnostic probe is not DMS construction, publication or phase-100 readiness.
        let power_manager = system_activity_thread.application_context().power_manager()
            .unwrap_or_else(|error| fatal(format_args!("diagnostic Context PowerManager failed: {error}")))
            .unwrap_or_else(|| fatal("diagnostic Context PowerManager unexpectedly absent"));
        let interactive = power_manager.is_interactive()
            .unwrap_or_else(|error| fatal(format_args!("diagnostic Framework isInteractive failed: {error}")));
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "SystemServer",
            &format!("CORE DIAGNOSTIC: original Thermal constructor/onStart returned; Context PowerManager isInteractive={interactive}; HAL correctly not connected before 550. Stopped before Lights/DMS/PMS, NOT completed boot"));
        let result = runtime.run();
        receiver_graph_owner.retire();
        result.unwrap_or_else(|error| fatal(format_args!("Thermal diagnostic main Looper failed: {error}")));
        fatal("Thermal diagnostic main Looper returned");
    }

    // Original HintManager slot, after Thermal and before the same AMS/BSS initialization.
    native_framework::native_log_output::debug_record(
        native_framework::native_log_output::SYSTEM, "SystemServerTiming", "StartHintManager");
    native_framework::native_trace_client::trace_begin(1 << 19, Some("StartHintManager"));
    let hint_manager = match crate::hint_manager::HintManagerLifecycle::new(
        system_activity_thread.application_context()) {
        Ok(owner) => Arc::new(owner),
        Err(failure) => {
            pend_start_services_callback_failure(failure);
            return;
        }
    };
    if let Err(error) = system_service_manager.start_service(hint_manager) {
        pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
        return;
    }
    native_framework::native_trace_client::trace_end(1 << 19);

    // AMS preserves ATMS -> BatteryStats -> mLocalPowerManager ordering.
    native_framework::native_log_output::debug_record(
        native_framework::native_log_output::SYSTEM, "SystemServerTiming", "InitPowerManagement");
    native_framework::native_trace_client::trace_begin(1 << 19, Some("InitPowerManagement"));
    if let Err(failure) = activity_manager_runtime.init_power_management(
        || activity_task_manager.on_init_power_management(),
        || battery_stats_device_idle.init_power_management()) {
        pend_start_services_callback_failure(failure);
        return;
    }
    // Like the original t.traceEnd(), this is reached only after successful initialization.
    native_framework::native_trace_client::trace_end(1 << 19);

    native_framework::native_log_output::debug_record(
        native_framework::native_log_output::SYSTEM, "SystemServerTiming", "StartRecoverySystemService");
    native_framework::native_trace_client::trace_begin(1 << 19, Some("StartRecoverySystemService"));
    if let Err(error) = system_service_manager.start_service(Arc::new(
        native_recovery_system::RecoverySystemLifecycle::new(
            system_activity_thread.application_context()))) {
        pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
        return;
    }
    native_framework::native_trace_client::trace_end(1 << 19);
    let rescue_observer = match native_rescue_party::RescuePartyObserver::register_health_observer(
        &system_activity_thread.application_context(), &package_watchdog) {
        Ok(observer) => observer,
        Err(failure) => {
            pend_start_services_callback_failure(failure);
            return;
        }
    };
    if let Err(failure) = package_watchdog.note_boot() {
        pend_start_services_callback_failure(failure);
        return;
    }

    // Lights remains the original backlight authority needed by LocalDisplayAdapter.
    system_service_manager.start_service(Arc::new(crate::lights_service::LightsLifecycle::new(
        system_activity_thread.application_context(), &runtime.main_queue())
        .unwrap_or_else(|error| fatal(format_args!("Lights construction failed: {error}")))))
        .unwrap_or_else(|error| fatal(format_args!("Lights onStart failed: {error}")));

    let display_context = system_activity_thread.application_context();
    let display_manager = crate::display_service::service::DisplayManagerService::new_unstarted(
        display_context, Arc::new(system_device_config.clone()), settings_consumers.display())
        .unwrap_or_else(|error| fatal(format_args!("DisplayManager construction failed: {error}")));
    if diagnostic_stop.as_deref() == Some("display-constructor") {
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "SystemServer",
            "CORE DIAGNOSTIC: original Lights constructor/onStart and DMS constructor returned. Stopped before DMS onStart/phase100/PMS, NOT display readiness or completed boot");
        let result = runtime.run();
        receiver_graph_owner.retire();
        result.unwrap_or_else(|error| fatal(format_args!("Display constructor diagnostic Looper failed: {error}")));
        fatal("Display constructor diagnostic main Looper returned");
    }
    system_service_manager.start_service(Arc::new(crate::display_service::DisplayLifecycle::new(
        Arc::clone(&display_manager), system_activity_thread.clone())))
        .unwrap_or_else(|error| fatal(format_args!("DisplayManager onStart failed: {error}")));
    if let Err(error) = system_service_manager.start_boot_phase(&mut startup_trace.timing, native_system_service::PHASE_WAIT_FOR_DEFAULT_DISPLAY) {
        pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
        return;
    }
    if diagnostic_stop.as_deref() == Some("display") {
        // Same Context -> DisplayManager -> Display.getState path consumed by AppStandby;
        // no direct SurfaceFlinger query or synthetic metrics/readiness result.
        let manager = system_activity_thread.application_context().display_manager()
            .unwrap_or_else(|error| fatal(format_args!("diagnostic DisplayManager client failed: {error}")));
        let display = manager.get_display(0)
            .unwrap_or_else(|error| fatal(format_args!("diagnostic getDisplay(0) failed: {error}")))
            .unwrap_or_else(|| fatal("phase100 returned without a Framework default display"));
        let state = display.state()
            .unwrap_or_else(|error| fatal(format_args!("diagnostic Display.getState failed: {error}")));
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "SystemServer",
            &format!("CORE DIAGNOSTIC: DMS onStart and original phase100 returned; Context default display id={} state={state}. Stopped before PMS, NOT completed boot", display.id()));
        let result = runtime.run();
        receiver_graph_owner.retire();
        result.unwrap_or_else(|error| fatal(format_args!("Default display diagnostic Looper failed: {error}")));
        fatal("Default display diagnostic main Looper returned");
    }

    // DomainVerification starts before PMS. PMS publishes its original PMI object before User
    // recovery, then lends the same allocation to User/Permission before its locked package scan.
    native_framework::native_trace_client::trace_begin(1 << 19, Some("SystemConfig.acquireForPackageManager"));
    let system_config = android_system_config();
    native_framework::native_trace_client::trace_end(1 << 19);
    let system_config = system_config
        .unwrap_or_else(|error| fatal(format_args!("SystemConfig recovery failed: {error}")));
    // `DomainVerificationService.onStart()` publishes its Binder immediately before
    // `PackageManagerService.main`. Its eventual work runs on PackageManager's serialized
    // handler, which does not exist until PMS construction, so the narrow scheduler bridge is
    // deliberately unattached for this small AOSP construction window. Early work fails closed;
    // it is never moved to an ActivityManager or host-owned queue.
    let domain_package_scheduler = Arc::new(DomainPackageSchedulerBridge::new());
    let domain_package_effects = Arc::new(DomainPackageEffectsBridge::new());
    let domain_package_facts = Arc::new(DomainPackageFactsEffectsBridge::new());
    let domain_activity_manager_effects = Arc::new(DomainActivityManagerEffectsBridge::new());
    let domain_permission_effects = Arc::new(DomainPermissionEffectsBridge::new());
    let domain_device_idle_effects = Arc::new(DomainDeviceIdleEffectsBridge::new());
    let domain_verification = Arc::new(
        compose_native_domain_verification(NativeDomainVerificationSystemServerDependencies {
            package_scheduler: domain_package_scheduler.clone(),
            package_effects: domain_package_effects.clone(),
            package_facts_effects: domain_package_facts.clone(),
            system_config_effects: Arc::new(DomainSystemConfigEffectsBridge {
                authority: system_config.clone(),
            }),
            platform_compat_effects: Arc::new(DomainPlatformCompatEffectsBridge {
                authority: platform_compat.clone(),
            }),
            permission_effects: domain_permission_effects.clone(),
            user_effects: domain_package_effects.clone(),
            settings_effects: domain_package_effects.clone(),
            device_idle_effects: domain_device_idle_effects.clone(),
            broadcast_effects: domain_activity_manager_effects.clone(),
            activity_manager_effects: domain_activity_manager_effects.clone(),
        })
        .unwrap_or_else(|error| {
            // Constructor failures escape on this same SystemServer thread with their actual
            // Core payload/readout retained through the existing uncaught dispatch.
            unsafe { native_thread_client::report_uncaught(error.into_uncaught()); }
            fatal("DomainVerification composition failed")
        }),
    );
    // Retain the write-once cycle edge for the later DeviceIdle AOSP phase.
    let domain_device_idle_route = domain_device_idle_effects;
    let domain_verification_binder = domain_verification.binder();
    native_framework::native_framework_service_manager::add_service(
        DOMAIN_VERIFICATION_SERVICE_NAME,
        domain_verification_binder.as_binder(),
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "publishing domain_verification failed: {error}"
        ))
    });
    domain_verification
        .mark_published()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DomainVerification publication failed: {error}"
            ))
        });
    if !system_service_manager
        .start_service(Arc::new(DomainVerificationLifecycleSystemService {
            adapter: domain_verification.activity_manager_adapter(),
        }))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "starting DomainVerification lifecycle failed: {error}"
            ))
        })
    {
        fatal("DomainVerification lifecycle was already registered");
    }

    // Original PMS.main try/finally pause: the guard also resumes on a typed early return.
    let package_manager_watchdog_pause = watchdog.as_deref()
        .map(watchdog_integration::pause_package_manager);
    // PMS publishes this original local-service object before constructing UserManager. The
    // same object receives the real Computer later; do not publish a replacement after scanning.
    let package_internal = UnpublishedNativePackageOwner::begin_construction({
        let context = system_activity_thread.application_context();
        Arc::new(move || context.context_resources())
    }).unwrap_or_else(|error| fatal(format_args!("Package early construction failed: {error}")));
    let user_product_config = match UserProductConfig::load_for_system_server(&system_config) {
        Ok(config) => config,
        Err(error) => {
            pend_user_product_config_failure(error);
            return;
        }
    };
    let package_whitelist_mode = user_product_config.package_whitelist_mode;
    let user_types = user_product_config.user_types.clone();
    let settings_provider_max_supported_users =
        u32::try_from(user_product_config.max_supported_users).unwrap_or_else(|_| {
            fatal(format_args!(
                "User max-supported-users {} exceeds SettingsProvider ABI",
                user_product_config.max_supported_users
            ))
        });
    let package_mutation_lock = PackageMutationLock::for_system_server_boot();
    // User's constructor reads owner_name after UserTypes and before taking Package's lock
    // for persistent user recovery. The same User-owned cache survives into the authority.
    let user_names = native_user_service::UserNames::new(
        native_framework::native_system_resources::published_assets(),
    ).unwrap_or_else(|error| fatal(format_args!("User owner-name initialization failed: {error}")));
    let prepared_users = match PreparedUserRegistry::load(
        UserStore::under_data_directory("/data"),
        user_product_config,
        Arc::new(package_mutation_lock.clone()),
        Arc::new(user_names),
    ) {
        Ok(users) => users,
        Err(native_user_service::UserServiceError::ProductConfig(error)) => {
            pend_user_product_config_failure(error);
            return;
        }
        Err(error) => fatal(format_args!("User recovery failed: {error}")),
    };
    let user_type_packages = system_config
        .take_package_to_user_type_install_config()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "SystemConfig User package handoff failed: {error}"
            ))
        });
    let system_package_installer = Arc::new(
        UserSystemPackageInstaller::new(
            &user_types,
            SystemConfigUserTypePackages {
                allowlisted: user_type_packages.package_to_user_type_whitelist().clone(),
                denylisted: user_type_packages.package_to_user_type_blacklist().clone(),
            },
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "User system-package policy construction failed: {error}"
            ))
        }),
    );

    let package_user_ids = prepared_users
        .user_ids()
        .unwrap_or_else(|error| fatal(format_args!("User ID projection failed: {error}")));

    // These are PMS's two API-34 ServiceThreads, not replacements for ActivityManager's shared
    // android.bg/android.ui topology. The Domain scheduler is attached to the just-created
    // PackageManager handler before Package settings recovery can enqueue owner work.
    let package_manager_threads = start_package_manager_threads().unwrap_or_else(|error| {
        fatal(format_args!(
            "PackageManager ServiceThread construction failed: {error}"
        ))
    });
    domain_package_scheduler
        .attach_package_handler(&package_manager_threads.package_handler)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DomainVerification Package-handler attachment failed: {error}"
            ))
        });
    let domain_package_adapter = domain_verification.package_adapter();
    let package_domain_settings: Arc<dyn PackageDomainVerificationSettingsParticipant> =
        Arc::new(PackageDomainVerificationParticipant::new(
            domain_verification.settings_participant(),
            domain_package_adapter.clone(),
        ));
    let package_domain_set_ids: Arc<dyn PackageDomainSetIdSource> =
        Arc::new(DomainPackageDomainSetIdSourceBridge {
            adapter: domain_package_adapter.clone(),
        });
    let package_domain_legacy: Arc<dyn PackageDomainVerificationLegacyStatusAdapter> =
        Arc::new(DomainPackageLegacyStatusBridge {
            adapter: domain_verification.legacy_adapter(),
        });
    let package_domain_lifecycle: Arc<dyn PackageDomainVerificationLifecycleAdapter> =
        Arc::new(DomainPackageLifecycleBridge {
            adapter: domain_package_adapter,
        });

    let package_preparation = match
        UnpublishedNativePackageOwner::prepare_for_system_server(PackageSystemServerCoreInputs {
            context: system_activity_thread.application_context(),
            main_executor: system_activity_thread.main_executor(),
            device_provisioned: {
                let settings = settings_consumers.integers();
                Arc::new(move || settings.global("device_provisioned", 0).map(|value| value == 1))
            },
            runtime_abi_facts,
            boot_preflight: package_boot_preflight,
            framework_config: framework_package_config,
            package_internal,
            instant_app_resolver_packages: {
                let context = system_activity_thread.application_context();
                Arc::new(move || package_system_ready_integration::instant_app_resolver_packages(&context))
            },
            user_ids: package_user_ids,
            mutation_lock: package_mutation_lock,
            package_handler: package_manager_threads.package_handler.clone(),
            package_manager_bg_handler: package_manager_threads.background_handler.clone(),
            runtime_permissions_background_handler: activity_manager_runtime.background_handler(),
            runtime_permissions_file_integrity: native_file_integrity::set_up_fs_verity,
            domain_verification_settings: package_domain_settings,
            domain_verification_domain_set_id_source: package_domain_set_ids,
            domain_verification_legacy_status_adapter: package_domain_legacy,
            domain_verification_lifecycle: package_domain_lifecycle,
        }) {
            Ok(preparation) => preparation,
            Err(native_package_service::PackageConstructionFailure::Legacy(error)) =>
                fatal(format_args!("Package preparation failed: {error}")),
            Err(native_package_service::PackageConstructionFailure::Original(failure)) => {
                let completion = failure.into_future_completion();
                pend_start_services_failure(completion.clone_failure());
                return;
            }
        };
    let package_snapshot = Arc::new(package_preparation.user_package_authority());

    // UMS is constructed before AMS's BroadcastQueue and lifecycle owners. The bridge is a
    // write-once cycle breaker over the real system_server main Handler; it owns no fallback
    // state or replacement queue and is attached only after the D03 component graph exists.
    let user_activity_manager = NativeUserActivityManagerBridge::new();
    let user_restriction_effects = NativeUserRestrictionEffects::new(
        user_activity_manager.clone(),
        user_activity_manager.clone(),
    );
    let user_voice_interaction = NativeUserVoiceInteractionBridge::new();
    let user_environment = NativeUserRuntimeEnvironment::new(package_snapshot.clone());
    let native_user = compose_native_user(UserAuthorityInputs {
        prepared_registry: prepared_users,
        app_restrictions: ApplicationRestrictionsStore::under_data_directory("/data"),
        system_package_installer,
        package_whitelist_mode,
        permissions: Arc::new(NativeUserPermissionAdapter::new(
            activity_manager_runtime.permission_authority(),
        )),
        package: package_snapshot,
        activity_manager: user_activity_manager.clone(),
        broadcasts: user_activity_manager.clone(),
        restriction_effects: user_restriction_effects.clone(),
        voice_interaction: user_voice_interaction.clone(),
        environment: user_environment,
        system_server_main_handler: runtime.main_handler(),
    })
    .unwrap_or_else(|error| fatal(format_args!("User composition failed: {error}")));
    let native_user = Arc::new(native_user);
    activity_manager_processes.user_controller_before_user_owner()
        .attach_user_info_source(native_user.authority().user_controller_user_info_source())
        .unwrap_or_else(|error| fatal(format_args!("AMS Injector UserManagerService source failed: {error}")));
    // UserDataPreparer consumes Package's existing mInstallLock through this one write-once
    // capability before User is published.  Both the lock and the User package projection below
    // originate from the same unpublished Package owner; the host retains neither Package state
    // nor a storage substitute.
    native_user
        .authority()
        .attach_package_user_data_lock_owner(Arc::new(package_preparation.user_data_install_lock()))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "User Package mInstallLock attachment failed: {error}"
            ))
        });
    system_service_users
        .attach(NativeUserTargetSource {
            authority: native_user.authority(),
        })
        .unwrap_or_else(|error| fatal(format_args!("SystemService User attach failed: {error}")));
    // PermissionManager receives the same pre-scan Package authority and recovered User owner.
    // Runtime grants restore at Settings.readLPw; scan declarations complete after the scan. Its
    // controller client resolves and binds through the already-existing
    // ActiveServices authority; callbacks return to system main and the lazy android.perm owner,
    // never a host-created queue. Public Permission Binders remain gated until the real AppOps
    // reverse capability has been composed below.
    let foreground_thread = FgThread::process_shared()
        .unwrap_or_else(|error| fatal(format_args!("android.fg construction failed: {error}")));
    let permission_controller_route = Arc::new(
        NativePermissionControllerActiveServicesRoute::new(
            system_activity_thread.clone(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PermissionController ActiveServices route failed: {error}"
            ))
        }),
    );
    let one_time_permission_controller_manager =
        Arc::new(NativeOneTimePermissionControllerManager::new(
            permission_controller_route.clone(),
            runtime.main_handler(),
        ));
    let permission_timeout_sink = Arc::new(NativePermissionControllerTimeoutSink::new(
        one_time_permission_controller_manager.clone(),
    ));
    let permission_user_snapshot = native_user.snapshot_authority();
    let (permission, legacy_permission_constructor) =
        NativePermissionSystemServerComposition::compose_for_system_server(
            NativePermissionSystemServerDependencies {
                default_permission_feature: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move |name, version| context.package_manager()?.ok_or_else(||
                        binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                            Some("PackageManager is null")))?.has_system_feature(Some(name), version))
                },
                default_permission_string: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move |id| context.system_context_string(id))
                },
                default_permission_boolean: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move |id| context.system_context_boolean(id))
                },
                default_permission_browser: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move |user| native_package_service::default_browser_package(&context, user))
                },
                default_permission_package: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move |name| context.package_manager()?.ok_or_else(||
                        binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                            Some("PackageManager is null")))?.default_permission_package(name))
                },
                default_permission_packages: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move || context.package_manager()?.ok_or_else(||
                        binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                            Some("PackageManager is null")))?.default_permission_packages())
                },
                default_permission_services: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move |action, default_category, user| {
                        let user = i32::try_from(user).map_err(|_| binder::Status::new_exception_str(
                            binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("Invalid Android user ID")))?;
                        context.package_manager()?.ok_or_else(|| binder::Status::new_exception_str(
                            binder::ExceptionCode::NULL_POINTER, Some("PackageManager is null")))?
                            .default_permission_service_packages(action, default_category, user)
                    })
                },
                default_permission_activity: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move |action, categories, data_uri, mime_type, package_name, user| {
                        let user = i32::try_from(user).map_err(|_| binder::Status::new_exception_str(
                            binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("Invalid Android user ID")))?;
                        context.package_manager()?.ok_or_else(|| binder::Status::new_exception_str(
                            binder::ExceptionCode::NULL_POINTER, Some("PackageManager is null")))?
                            .default_permission_activity_component(action, categories, data_uri,
                                mime_type, package_name, user)
                    })
                },
                default_permission_controller: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move || context.package_manager()?.ok_or_else(||
                        binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                            Some("PackageManager is null")))?.permission_controller_package_name())
                },
                default_permission_splits: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move || context.permission_manager()?.ok_or_else(||
                        binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                            Some("PermissionManager is null")))?.split_permissions()
                        .map(|splits| splits.iter().map(|split|
                            (split.splitPermission.clone(), split.newPermissions.clone(), split.targetSdk)).collect()))
                },
                default_permission_provider: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move |authority, user| {
                        let user = i32::try_from(user).map_err(|_| binder::Status::new_exception_str(
                            binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("Invalid Android user ID")))?;
                        context.package_manager()?.ok_or_else(|| binder::Status::new_exception_str(
                            binder::ExceptionCode::NULL_POINTER, Some("PackageManager is null")))?
                            .default_permission_provider_package(authority, user)
                    })
                },
                default_permission_user_package_manager: {
                    let context = system_activity_thread.application_context();
                    Arc::new(move |user_id| context.create_system_context_as_user(user_id)
                        .package_manager().map(|manager| manager.map(|manager| manager.into_native_ref())))
                },
                system_config: system_config.clone(),
                package_snapshot_authority: Arc::new(package_preparation.permission_package_authority()),
                user_snapshot_authority: Arc::new(permission_user_snapshot.clone()),
                user_boot_authority: Arc::new(permission_user_snapshot),
                activity_manager_permission_authority: activity_manager_runtime
                    .permission_authority(),
                activity_manager_uid_state: activity_manager_runtime.uid_state_authority(),
                activity_manager_kill_uid_authority: Arc::new(PermissionKillUidBridge {
                    processes: activity_manager_processes.clone(),
                }),
                package_permission_settings_authority: Arc::new(
                    package_preparation.permission_settings_authority(),
                ),
                runtime_permission_persistence: Arc::new(
                    PackageRuntimePermissionPersistenceBridge {
                        package: package_preparation.permission_package_authority(),
                    },
                ),
                foreground_permission_change_handler: foreground_thread.handler(),
                system_server_main_handler: runtime.main_handler(),
                one_time_alarm_source: Arc::new(NativeOneTimeAlarmSource::default()),
                one_time_timeout_sink: permission_timeout_sink.clone(),
            },
        )
        .unwrap_or_else(|error| fatal(format_args!("Permission composition failed: {error}")));
    let permission = Arc::new(permission);
    // Settings owns the writer and retains the already-created Permission data provider.
    // Do not require the writer while constructing the earlier Permission service itself.
    package_preparation.permission_package_authority()
        .attach_legacy_permissions_source(permission.legacy_permission_settings_source())
        .unwrap_or_else(|error| fatal(format_args!("Package legacy Permission source attachment failed: {error}")));
    package_preparation.permission_package_authority()
        .attach_settings_derived_sources(native_user.snapshot_authority(),
            &permission.settings_permission_gids_source())
        .unwrap_or_else(|error| fatal(format_args!("Package Settings derived-source attachment failed: {error}")));
    let permission_runtime_permission_grants = permission
        .take_runtime_permission_persistence_projection()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Permission runtime-permission grant projection failed: {error}"
            ))
        });
    // Finish the same PMS allocation after its original early User/Permission owners exist.
    // Domain's thin attachment follows Settings/legacy replay under the original PMS locks.
    let package_owner = Arc::new(match
        UnpublishedNativePackageOwner::compose_for_system_server(
            package_preparation,
            permission.package_boot_system_package_permission_projection(),
            {
                let users = native_user.snapshot_authority();
                Arc::new(move || users.get_user_ids()
                    .map_err(|error| native_framework::native_handler_runtime::CallbackFailure::from_boxed(error.into())))
            },
            {
                // Settings.readLPw includes pre-created users; AppData still uses getUserIds.
                let users = native_user.snapshot_authority();
                Arc::new(move || users.queried_user_ids(false, false))
            },
            |package, package_permission_policy_projection| {
                domain_verification.settings_participant()
                    .attach_package_settings_attachment(Arc::new(DomainSettingsAttachmentBridge {
                        package: package.clone(),
                    }))?;
                let definitions = package.legacy_permission_records(false)?;
                let trees = package.legacy_permission_records(true)?;
                permission.restore_package_permissions_before_scan(
                    &definitions,
                    &trees,
                    || -> Result<_, native_package_service::PackageConstructionFailure> {
                        package_permission_policy_projection
                            .restore_permission_grants_before_scan(Arc::new(
                                PermissionRuntimePermissionGrantStateBridge {
                                    permission: permission_runtime_permission_grants,
                                },
                            ))
                            .map_err(native_package_service::PackageConstructionFailure::Original)?;
                        package
                            .legacy_uid_permission_states()
                            .map_err(native_package_service::PackageConstructionFailure::from)
                    },
                )
            },
            || permission.register_package_scan_declarations(),
            native_user.snapshot_authority(),
            || permission.package_constructor_permission_source(),
        ) {
            Ok(owner) => owner,
            Err(native_package_service::PackageConstructionFailure::Legacy(error)) =>
                fatal(format_args!("Package recovery failed: {error}")),
            Err(native_package_service::PackageConstructionFailure::Original(failure)) => {
                let completion = failure.into_future_completion();
                pend_start_services_failure(completion.clone_failure());
                return;
            }
        });
    // Retain Package's same completed projection before its Binder handoff; the later
    // PermissionPolicy consumer must not reacquire an unpublished-only getter after publish.
    let package_permission_policy_projection = package_owner
        .permission_policy_package_projection()
        .unwrap_or_else(|error| fatal(format_args!(
            "Package PermissionPolicy projection handoff failed: {error}"
        )));
    // AOSP assigns SystemServer.mFirstBoot immediately after PMS.main returns. This is
    // the one Package-owned Settings.readLPw result, not a host filesystem probe.
    // WMS.main later receives its negation as showBootMsgs at the original slot.
    let first_boot = package_owner.snapshot_authority().is_first_boot()
        .unwrap_or_else(|error| fatal(format_args!("Package first-boot query failed: {error}")));
    let package_install_seinfo_source = package_owner.package_install_seinfo_source();
    let activity_task_manager_package_observers = package_owner
        .system_data_loader_removal_package_observer_endpoint()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ATMS PackageList observer endpoint failed: {error}"
            ))
        });
    activity_task_manager
        .attach_system_ready_package_source(Arc::new(ActivityTaskManagerPackageBridge {
            snapshot: package_owner.snapshot_authority(),
            observers: activity_task_manager_package_observers,
        }))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ATMS systemReady Package attachment failed: {error}"
            ))
        });
    activity_task_manager
        .attach_system_ready_device_config_source(Arc::new(ActivityTaskManagerDeviceConfigBridge {
            client: system_device_config.clone(),
        }))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ATMS systemReady DeviceConfig attachment failed: {error}"
            ))
        });
    let package_install_post_commit_facts =
        Arc::new(NativePackageInstallPostCommitFactsSource::new(
            package_owner.snapshot_authority(),
            Arc::new(PackageInstallPrivacySafetyLabelSettingsBridge {
                client: system_device_config_client.clone(),
            }),
        ));
    package_owner
        .attach_free_storage_installer(Arc::new(PackageFreeStorageInstallerBridge {
            installer: Arc::clone(&installer),
        }))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package Installer free-storage attachment failed: {error}"
            ))
        });
    // PMS construction follows ATMS in API 34. Attach PackageInstaller's uninstall admission to
    // that already-live Task/LockTask authority immediately; the bridge carries no package list
    // or cached decision, and each attempt executes under ATMS's one global lock.
    package_owner
        .attach_package_uninstall_locked_task_source(Arc::new(PackageLockedTaskBridge {
            authority: activity_task_manager.clone(),
        }))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package ATMS locked-task attachment failed: {error}"
            ))
        });
    // UserManagerService.updateUserIds owns the process-shared UserPackage valid-user projection;
    // PackageSender owns removal invalidation of that same cache. Keep both edges on the one
    // framework-client singleton rather than copying entries into Package or Integration.
    package_owner
        .attach_system_data_loader_user_package_cache_invalidator(
            Arc::new(PackageUserPackageCacheInvalidator),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package UserPackage cache invalidator attachment failed: {error}"
            ))
        });

    // The product build associates each independently loadable Native application image with the
    // exact PackageSetting code/version and launcher selected for this image. PermissionController
    // lives inside the Permission APEX, whose API-34 install directory is suffixed by the same
    // authoritative BuildId published as `ro.build.id`. The generated metadata uses the
    // real manifest and the image's one identity JSON, so Integration neither copies
    // those values nor discovers an artifact from Package's live registry.
    // Soong names APK-in-APEX directories with Config.BuildId(), not init's optionally
    // vbmeta-qualified runtime ID. buildinfo.sh preserves that input as ro.build.legacy.id
    // on products using BOARD_USE_VBMETA_DIGEST_IN_FINGERPRINT.
    let product_build_id = rustutils::system_properties::read("ro.build.legacy.id")
        .unwrap_or_else(|error| fatal(format_args!("reading legacy BuildId failed: {error}")))
        .filter(|build_id| !build_id.is_empty())
        .or_else(|| {
            rustutils::system_properties::read("ro.build.id")
                .unwrap_or_else(|error| fatal(format_args!("reading product BuildId failed: {error}")))
        })
        .filter(|build_id| !build_id.is_empty())
        .unwrap_or_else(|| fatal("product BuildId is absent"));
    let permission_controller_code_path =
        native_permission_controller_artifact_metadata::package_code_path_for_build_id(
            &product_build_id,
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PermissionController artifact BuildId is invalid: {error:?}"
            ))
        });
    let permission_controller_artifact = NativeApplicationArtifact::new(
        native_permission_controller_artifact_metadata::PACKAGE_NAME,
        permission_controller_code_path,
        native_permission_controller_artifact_metadata::MANIFEST_VERSION_CODE,
        native_permission_controller_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_permission_controller_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_permission_controller_artifact_metadata::SELECTED_ISA,
        native_permission_controller_artifact_metadata::IMAGE_ID,
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "PermissionController Native artifact metadata failed: {error}"
        ))
    });
    let extservices_code_path =
        native_extservices_artifact_metadata::package_code_path_for_build_id(&product_build_id)
            .unwrap_or_else(|error| {
                fatal(format_args!("ExtServices artifact BuildId is invalid: {error:?}"))
            });
    let extservices_artifact = NativeApplicationArtifact::new(
        native_extservices_artifact_metadata::PACKAGE_NAME,
        extservices_code_path,
        native_extservices_artifact_metadata::MANIFEST_VERSION_CODE,
        native_extservices_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_extservices_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_extservices_artifact_metadata::SELECTED_ISA,
        native_extservices_artifact_metadata::IMAGE_ID,
    )
    .unwrap_or_else(|error| {
        fatal(format_args!("ExtServices Native artifact metadata failed: {error}"))
    });
    let settings_provider_artifact = NativeApplicationArtifact::new(
        native_settings_provider_artifact_metadata::PACKAGE_NAME,
        native_settings_provider_artifact_metadata::PACKAGE_CODE_PATH,
        native_settings_provider_artifact_metadata::MANIFEST_VERSION_CODE,
        native_settings_provider_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_settings_provider_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_settings_provider_artifact_metadata::SELECTED_ISA,
        native_settings_provider_artifact_metadata::IMAGE_ID,
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "SettingsProvider Native artifact metadata failed: {error}"
        ))
    });
    let settings_artifact = NativeApplicationArtifact::new(
        native_settings_artifact_metadata::PACKAGE_NAME,
        native_settings_artifact_metadata::PACKAGE_CODE_PATH,
        native_settings_artifact_metadata::MANIFEST_VERSION_CODE,
        native_settings_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_settings_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_settings_artifact_metadata::SELECTED_ISA,
        native_settings_artifact_metadata::IMAGE_ID,
    )
    .unwrap_or_else(|error| {
        fatal(format_args!("Settings Native artifact metadata failed: {error}"))
    });
    let launcher3_artifact = NativeApplicationArtifact::new(
        native_launcher3_artifact_metadata::PACKAGE_NAME,
        native_launcher3_artifact_metadata::PACKAGE_CODE_PATH,
        native_launcher3_artifact_metadata::MANIFEST_VERSION_CODE,
        native_launcher3_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_launcher3_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_launcher3_artifact_metadata::SELECTED_ISA,
        native_launcher3_artifact_metadata::IMAGE_ID,
    )
    .unwrap_or_else(|error| {
        fatal(format_args!("Launcher3 Native artifact metadata failed: {error}"))
    });
    let latinime_artifact = NativeApplicationArtifact::new(
        native_latinime_artifact_metadata::PACKAGE_NAME,
        native_latinime_artifact_metadata::PACKAGE_CODE_PATH,
        native_latinime_artifact_metadata::MANIFEST_VERSION_CODE,
        native_latinime_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_latinime_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_latinime_artifact_metadata::SELECTED_ISA,
        native_latinime_artifact_metadata::IMAGE_ID,
    )
    .unwrap_or_else(|error| {
        fatal(format_args!("LatinIME Native artifact metadata failed: {error}"))
    });
    let systemui_artifact = NativeApplicationArtifact::new(
        native_systemui_artifact_metadata::PACKAGE_NAME,
        native_systemui_artifact_metadata::PACKAGE_CODE_PATH,
        native_systemui_artifact_metadata::MANIFEST_VERSION_CODE,
        native_systemui_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_systemui_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_systemui_artifact_metadata::SELECTED_ISA,
        native_systemui_artifact_metadata::IMAGE_ID,
    )
    .unwrap_or_else(|error| {
        fatal(format_args!("SystemUI Native artifact metadata failed: {error}"))
    });
    // The original UserProvider package is loaded in android.process.acore. This
    // tuple comes from its same built APK, not from a live Package lookup or a
    // system-server Provider surrogate. Its default Application is Framework-owned.
    let user_dictionary_artifact = NativeApplicationArtifact::new(
        native_user_dictionary_artifact_metadata::PACKAGE_NAME,
        native_user_dictionary_artifact_metadata::PACKAGE_CODE_PATH,
        native_user_dictionary_artifact_metadata::MANIFEST_VERSION_CODE,
        native_user_dictionary_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_user_dictionary_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_user_dictionary_artifact_metadata::SELECTED_ISA,
        native_user_dictionary_artifact_metadata::IMAGE_ID,
    ).unwrap_or_else(|error| fatal(format_args!(
        "UserDictionaryProvider Native artifact metadata failed: {error}")));
    let blocked_number_artifact = NativeApplicationArtifact::new(
        native_blocked_number_artifact_metadata::PACKAGE_NAME,
        native_blocked_number_artifact_metadata::PACKAGE_CODE_PATH,
        native_blocked_number_artifact_metadata::MANIFEST_VERSION_CODE,
        native_blocked_number_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_blocked_number_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_blocked_number_artifact_metadata::SELECTED_ISA,
        native_blocked_number_artifact_metadata::IMAGE_ID,
    ).unwrap_or_else(|error| fatal(format_args!(
        "BlockedNumberProvider Native artifact metadata failed: {error}")));
    let contacts_artifact = NativeApplicationArtifact::new(
        native_contacts_provider_artifact_metadata::PACKAGE_NAME,
        native_contacts_provider_artifact_metadata::PACKAGE_CODE_PATH,
        native_contacts_provider_artifact_metadata::MANIFEST_VERSION_CODE,
        native_contacts_provider_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_contacts_provider_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_contacts_provider_artifact_metadata::SELECTED_ISA,
        native_contacts_provider_artifact_metadata::IMAGE_ID,
    ).unwrap_or_else(|error| fatal(format_args!(
        "ContactsProvider Native artifact metadata failed: {error}")));
    let calendar_artifact = NativeApplicationArtifact::new(
        native_calendar_provider_artifact_metadata::PACKAGE_NAME,
        native_calendar_provider_artifact_metadata::PACKAGE_CODE_PATH,
        native_calendar_provider_artifact_metadata::MANIFEST_VERSION_CODE,
        native_calendar_provider_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_calendar_provider_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_calendar_provider_artifact_metadata::SELECTED_ISA,
        native_calendar_provider_artifact_metadata::IMAGE_ID,
    ).unwrap_or_else(|error| fatal(format_args!(
        "CalendarProvider Native artifact metadata failed: {error}")));
    let telecom_artifact = NativeApplicationArtifact::new(
        native_telecom_artifact_metadata::PACKAGE_NAME,
        native_telecom_artifact_metadata::PACKAGE_CODE_PATH,
        native_telecom_artifact_metadata::MANIFEST_VERSION_CODE,
        native_telecom_artifact_metadata::LAUNCHER_RUNTIME_PATH,
        native_telecom_artifact_metadata::CANONICAL_IMAGE_PATH,
        native_telecom_artifact_metadata::SELECTED_ISA,
        native_telecom_artifact_metadata::IMAGE_ID,
    )
    .unwrap_or_else(|error| {
        fatal(format_args!("Telecom Native artifact metadata failed: {error}"))
    });
    let app_artifacts = vec![
            permission_controller_artifact,
            extservices_artifact,
            settings_provider_artifact,
            settings_artifact,
            launcher3_artifact,
            latinime_artifact,
            systemui_artifact,
            telecom_artifact,
            user_dictionary_artifact,
            blocked_number_artifact,
            contacts_artifact,
            calendar_artifact,
            #[cfg(native_todo_mvp_preinstalled)]
            {
                use native_todo_mvp_artifact_metadata as todo;
                NativeApplicationArtifact::new(
                    todo::PACKAGE_NAME,
                    todo::PACKAGE_CODE_PATH,
                    todo::MANIFEST_VERSION_CODE,
                    "/system/lib64/libnative_app_process_image.so",
                    todo::IMAGE_PATH,
                    native_todo_mvp_artifact_metadata::SELECTED_ISA,
                    todo::IMAGE_ID,
                )
                .unwrap_or_else(|error| {
                    fatal(format_args!("ToDo MVP Native artifact metadata failed: {error}"))
                })
            },
        ];
    #[cfg(native_todo_mvp_stress)]
    let app_artifacts = {
        let mut artifacts = app_artifacts;
        for &(package, code_path, version) in native_todo_mvp_stress_artifact_metadata::APPS {
            artifacts.push(
                NativeApplicationArtifact::new(
                    package,
                    code_path,
                    version,
                    "/system/lib64/libnative_app_process_image.so",
                    native_todo_mvp_artifact_metadata::IMAGE_PATH,
                    native_todo_mvp_artifact_metadata::SELECTED_ISA,
                    native_todo_mvp_artifact_metadata::IMAGE_ID,
                )
                .unwrap_or_else(|error| {
                    fatal(format_args!("ToDo stress artifact {package} is invalid: {error}"))
                }),
            );
        }
        artifacts
    };
    package_owner
        .attach_native_application_artifacts(app_artifacts)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package Native application artifact attachment failed: {error}"
            ))
        });

    // Package's one existing PackageHandler owns POST_INSTALL delivery.  Attach that exact gate
    // once to Backup's completion slot before any PackageInstaller effect can hand it a token.
    // This constructs neither a per-user Backup service nor a restore runtime: without the
    // mandatory real OBB/agent/widget/policy/wakelock and transport dependencies, Backup remains
    // explicitly not-ready and Package's local UserNotReady POST_INSTALL path remains in force.
    let backup_install_restore_authority = Arc::new(BackupInstallRestoreAuthority::new());
    let package_post_restore_gate =
        PackageInstallPostRestoreGate::new(package_owner.package_install_handler().unwrap_or_else(
            |error| fatal(format_args!("Package install handler unavailable: {error}")),
        ));
    backup_install_restore_authority
        .package_completion_slot()
        .attach(Arc::new(package_post_restore_gate.clone()))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Backup Package post-restore completion attachment failed: {error}"
            ))
        });
    let package_backup_restore: Arc<dyn PackageInstallBackupRestore> =
        Arc::new(PackageBackupRestoreBridge {
            authority: Arc::clone(&backup_install_restore_authority),
        });

    // SystemConfig's allowlist and Package's snapshot stay separate authorities.  This bridge
    // contains only the two live handles required by TransportManager trust evaluation; it does
    // not resolve a service, choose a transport, or make Backup ready.  The eventual typed
    // transport connector receives it only after its concrete Package resolver, DeviceConfig
    // deadlines, per-user Backup Handler, and D03 route are all available.
    let backup_transport_allowlist: Arc<dyn BackupTransportAllowlistSource> = Arc::new(
        SystemConfigBackupTransportAllowlistSource::from_process_system_config().unwrap_or_else(
            |error| {
                fatal(format_args!(
                    "Backup transport SystemConfig source failed: {error}"
                ))
            },
        ),
    );
    let backup_transport_trust_facts = Arc::new(NativeBackupTransportTrustFactsSource::new(
        package_owner.snapshot_authority(),
        backup_transport_allowlist,
    ));
    domain_package_facts
        .attach(package_owner.domain_verification_settings_authority())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DomainVerification Package facts attachment failed: {error}"
            ))
        });
    // Storage consumes these two one-shot Package capabilities only after AMS has installed its
    // real ExternalStorageService route.  They must be taken while Package is still unpublished;
    // neither handle copies Package state or creates an integration-owned observer/queue.
    let package_process_storage_facts = package_owner
        .process_storage_facts_source()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package process-storage facts handoff failed: {error}"
            ))
        });
    let package_legacy_obb_migration = package_owner
        .take_legacy_obb_migration_source()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package legacy-OBB migration handoff failed: {error}"
            ))
        });
    let package_app_data_task =
        package_owner
            .take_app_data_prepare_task()
            .unwrap_or_else(|error| {
                fatal(format_args!("Package AppData task handoff failed: {error}"))
            });
    let package_app_data_future = match SystemServerInitThreadPool::submit(
        "prepareAppData", move || package_app_data_task.run().map_err(Into::into),
    ) {
        Ok(future) => future,
        Err(error) if !error.exception().is_normal() => {
            pend_start_services_failure(error.exception().clone_failure());
            return;
        }
        Err(error) => fatal(format_args!("Package AppData task submission failed: {error}")),
    };
    package_owner.attach_app_data_prepare_future(package_app_data_future)
        .unwrap_or_else(|error| fatal(format_args!(
            "Package AppData future attachment failed: {error}")));
    system_service_manager.start_service(Arc::new(
        user_lifecycle_integration::UserLifecycleSystemService {
            service: Arc::clone(&native_user),
            package: package_owner.snapshot_authority(),
            context: system_activity_thread.application_context(),
            settings: settings_consumers.integers(),
        }))
        .unwrap_or_else(|error| fatal(format_args!("User LifeCycle start failed: {error}")));

    // This unpublished port handle is retained by DPMS's current direct projection. Its
    // service start must not be moved here merely to satisfy that construction dependency:
    // AOSP registers UsbService later in otherServices, after DevicePolicy and AdbService.
    // Replacing the direct DPMS projection with its original UsbManager client is still pending.
    let usb_port = NativeUsbPortCurrentPathOwner::new(&foreground_thread.handler());
    permission
        .attach_runtime_permission_controller_manager_factory(Arc::new(
            PermissionRuntimeControllerManagerFactoryBridge {
                component_manager: one_time_permission_controller_manager.clone(),
            },
        ))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PermissionControllerManager factory attachment failed: {error}"
            ))
        });
    permission
        .complete_package_boot()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Permission Package/runtime restore failed: {error}"
            ))
        });
    domain_permission_effects
        .attach(permission.domain_verification_permission_projection())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DomainVerification Permission attachment failed: {error}"
            ))
        });

    permission
        .bind_appops_permission_capability(appops.permission.clone())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Permission AppOps reverse attachment failed: {error}"
            ))
        });
    let permission_private_binders = permission.private_binders().unwrap_or_else(|error| {
        fatal(format_args!(
            "Permission private Binder handoff failed: {error}"
        ))
    });
    let permission_public_binders = permission.published_binders().unwrap_or_else(|error| {
        fatal(format_args!(
            "Permission public Binder release failed: {error}"
        ))
    });
    native_framework::native_framework_service_manager::add_service(
        PERMISSIONMGR_SERVICE_NAME,
        permission_public_binders.permission_manager.as_binder(),
    )
    .unwrap_or_else(|error| fatal(format_args!("publishing permissionmgr failed: {error}")));
    native_framework::native_framework_service_manager::add_service(
        PERMISSION_CHECKER_SERVICE_NAME,
        permission_public_binders.permission_checker.as_binder(),
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "publishing permission_checker failed: {error}"
        ))
    });
    permission
        .mark_public_binders_published()
        .unwrap_or_else(|error| fatal(format_args!("Permission publication failed: {error}")));
    // PMS obtains LegacyPermissionManager after PermissionManager and Settings. Construct the
    // complete Legacy owner here, including its policy thread, then publish its own Binder.
    // The earlier Package scan/Permission publication ordering still needs separate closure.
    let legacy_permission = Arc::new(legacy_permission_constructor.construct()
        .unwrap_or_else(|error| fatal(format_args!("Legacy Permission construction failed: {error}"))));
    native_framework::native_framework_service_manager::add_service(
        LEGACY_PERMISSION_SERVICE_NAME,
        legacy_permission.binder().as_binder(),
    )
    .unwrap_or_else(|error| fatal(format_args!("publishing legacy_permission failed: {error}")));
    let permission_controller_process_binders = permission
        .permission_controller_process_binders()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PermissionController process Binder handoff failed: {error}"
            ))
        });
    native_user
        .authority()
        .attach_app_ops_owner(Arc::new(appops.user.clone()))
        .unwrap_or_else(|error| fatal(format_args!("User AppOps attachment failed: {error}")));

    // PackageInstaller is nested in the one unpublished Package owner. The recorded reference
    // boot restores an empty session file, so construction includes only the real owners reached
    // by that path; install/verification/session-broadcast effects remain an explicit atomic
    // operation edge and are not pulled into this boot closure.
    let package_installer_package_environment =
        Arc::new(NativePackageInstallerPackageEnvironmentSource::new(
            package_owner
                .take_package_installer_snapshot_facts_source()
                .unwrap_or_else(|error| {
                    fatal(format_args!(
                        "PackageInstaller Package facts handoff failed: {error}"
                    ))
                }),
        ));
    let package_installer_apex = Arc::new(ApexdStagingEndpoint::new());
    let package_installer = Arc::new(
        compose_native_package_installer_for_boot_restore(
            NativePackageInstallerBootSystemServerDependencies {
                data_root: PathBuf::from("/data"),
                package_environment: package_installer_package_environment.clone(),
                system_config_environment: Arc::new(
                    SystemConfigPackageInstallerEnvironmentSource::from_process_system_config()
                        .unwrap_or_else(|error| {
                            fatal(format_args!(
                                "PackageInstaller SystemConfig source failed: {error}"
                            ))
                        }),
                ),
                apex_environment: package_installer_apex.clone(),
                app_ops_environment: appops.package_installer.clone(),
                permission_environment: Arc::new(NativePackageInstallerPermissionEnvironment::new(
                    permission.as_ref(),
                )),
                user_environment: Arc::new(native_user.package_installer_user_environment()),
                platform_environment: Arc::new(
                    NativePackageInstallerPlatformEnvironmentSource::new(),
                ),
                data_loader_manager: data_loader_manager_client.clone(),
                incremental_service: incremental_service_handle,
                android_io_handler: android_io_thread.handler(),
            },
        )
        .unwrap_or_else(|error| {
            fatal(format_args!("PackageInstaller composition failed: {error}"))
        }),
    );
    // PackageInstallerService constructs StagingManager before publishing its nested Binder.
    let staging_manager =
        NativeStagingManager::new_for_boot_restore(NativeStagingManagerBootDependencies {
            android_root: PathBuf::from("/"),
            apex: package_installer_apex,
            checkpoint: Arc::new(StorageManagerStagingCheckpointEndpoint::new()),
        })
        .unwrap_or_else(|error| fatal(format_args!("StagingManager composition failed: {error}")));
    let staging_package_installer =
        NativeStagingManagerPackageInstallerAdapter::new_for_boot_restore(staging_manager.clone());
    package_installer
        .attach_staging(staging_package_installer.clone())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PackageInstaller StagingManager attachment failed: {error}"
            ))
        });

    let package_installer_package_attachment = package_installer
        .attach_to_package_owner(&PackageInstallerPackagePublicationAdapter::new(
            package_owner.as_ref(),
        ))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PackageInstaller direct Package attachment failed: {error}"
            ))
        });
    package_installer
        .attach_gentle_update_constraints(
            Arc::new(ActivityManagerGentleUpdateUidImportanceSource::new(
                activity_manager_runtime.uid_observer_controller(),
            )),
            package_installer_package_environment,
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PackageInstaller GentleUpdate attachment failed: {error}"
            ))
        });
    if !system_service_manager
        .start_service(Arc::new(PackageInstallerLifecycleSystemService {
            owner: package_installer.clone(),
        }))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "starting PackageInstaller lifecycle failed: {error}"
            ))
        })
    {
        fatal("PackageInstaller lifecycle was already registered");
    }

    // Complete the same AMS instance with the now-live Package, Permission and AppOps owners.
    // This consumes the unique early-services owner; no second UserController, ActiveServices,
    // BroadcastQueue or PendingIntentController is constructed.
    let activity_manager_permission_source = permission
        .activity_manager_broadcast_permission_source()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Permission AMS broadcast projection failed: {error}"
            ))
        });
    let activity_manager_package = match package_owner
        .attach_activity_manager_consumer(
            activity_manager_early_services.users(),
            activity_manager_permission_source.clone(),
            Arc::new(permission.package_lifecycle_adapter().unwrap_or_else(|error| {
                fatal(format_args!("Package permission query adapter failed: {error}"))
            })),
        ) {
            Ok(consumer) => consumer,
            Err(native_package_service::PackageConstructionFailure::Legacy(error)) =>
                fatal(format_args!("Package ActivityManager consumer attachment failed: {error}")),
            Err(native_package_service::PackageConstructionFailure::Original(failure)) => {
                let completion = failure.into_future_completion();
                pend_start_services_failure(completion.clone_failure());
                return;
            }
        };
    activity_manager_internal.attach_activity_launch(activity_manager_package.clone())
        .unwrap_or_else(|error| fatal(format_args!(
            "AMS ordinary Activity process Package attachment failed: {error}")));
    // PMS is now live enough to own the one ACTION_LOAD_DATA resolver. Attach that live source
    // to the already-published DataLoaderManager; the resolver itself continues to fail closed
    // until PlatformCompat's restored override source is connected.
    data_loader_manager
        .attach_package_resolver(Arc::new(DataLoaderPackageResolverBridge::new(
            package_owner
                .data_loader_package_resolver()
                .unwrap_or_else(|error| {
                    fatal(format_args!(
                        "Package DataLoader resolver handoff failed: {error}"
                    ))
                }),
        )))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DataLoaderManager Package resolver attachment failed: {error}"
            ))
        });
    let activity_manager_components = match ActivityManagerComponentOwner::start_with_early_services(
        &activity_manager_runtime,
        watchdog.as_deref(),
        &system_activity_thread.main_thread_handler(),
        activity_manager_processes.as_ref(),
        activity_manager_early_services,
        native_user.snapshot_authority(),
        native_user.activity_manager_lifecycle_source(),
        activity_manager_package.clone(),
        activity_manager_permission_source,
        appops.activity_manager.active_services_source(),
        appops.activity_manager.usage_stats_source(),
        platform_compat.clone(),
        system_config.as_ref(),
    ) {
        Ok(owner) => Arc::new(owner),
        Err(native_activity_manager_service::owner::ActivityManagerComponentStartError::
            CameraWatcher(failure))
        | Err(native_activity_manager_service::owner::ActivityManagerComponentStartError::
            Constructor(failure)) => {
            pend_start_services_callback_failure(failure);
            return;
        }
        Err(native_activity_manager_service::owner::ActivityManagerComponentStartError::
            Existing(error)) => fatal(format_args!(
                "ActivityManager component composition failed: {error}")),
    };
    // Same explicitly authorized core-recovery selection, before boot senders receive the
    // actual queue. Only the scope-approved exact non-core boot receiver components are deferred;
    // this does not disable their APPs or any other persistent, service or provider entry.
    // Normal products retain the original manifest selection and all launch/failure behavior.
    if core_diagnostic {
        activity_manager_components.broadcasts().defer_non_core_lifecycle_receivers_for_core_diagnostic();
    }
    // UserController.Injector uses the same AMS mAtmInternal Recents authority;
    // absence must not turn into a fabricated "not Recents" permission decision.
    activity_manager_components.users().attach_recents_source(Arc::new(
        UserControllerRecentsBridge(activity_task_manager.clone())))
        .unwrap_or_else(|error| fatal(format_args!("UserController ATMI Recents attachment: {error}")));
    battery_stats_callback.broadcasts.set(activity_manager_components.broadcasts())
        .unwrap_or_else(|_| fatal("AMS BatteryCallback queue was already paired"));
    uri_grants_manager.attach_launch_sources(activity_manager_package.clone(),
        activity_manager_runtime.permission_authority(), activity_manager_components.users())
        .unwrap_or_else(|error| fatal(format_args!("UGM Package and Permission attachment: {error}")));
    activity_manager_components.attach_content_provider_access_source(Arc::new(
        SystemServerProviderAccess::new(
            package_owner.snapshot_authority(), activity_manager_package.clone(),
            activity_manager_components.users(), activity_manager_runtime.permission_authority(),
            activity_manager_components.associations(), Arc::clone(&uri_grants_manager),
        ),
    )).unwrap_or_else(|error| fatal(format_args!(
        "AMS ContentProvider access composition failed: {error}")));
    activity_manager_lifecycle
        .attach_broadcasts(activity_manager_components.broadcasts())
        .unwrap_or_else(|error| fatal(format_args!("AMS BroadcastQueue attachment failed: {error}")));
    let fgs_context = Arc::new(
        fgs_policy_context::FgsPolicyContext {
            context: system_activity_thread.application_context(),
            compat: Arc::clone(&platform_compat),
            config: system_device_config_client.clone(),
        });
    activity_manager_components.services().attach_fgs_type_context(fgs_context.clone())
        .unwrap_or_else(|error| fatal(format_args!("FGS Context attachment failed: {error}")));
    activity_manager_components.services().attach_system_context(fgs_context)
        .unwrap_or_else(|error| fatal(format_args!("ActiveServices Context attachment failed: {error}")));
    activity_manager_components.services()
        .attach_media_projection_tokens(activity_manager_runtime.media_projection_tokens())
        .unwrap_or_else(|error| fatal(format_args!("ActiveServices AMS projection tokens attachment failed: {error}")));
    // Complete the existing UserManager ↔ AMS cycle only after this single AMS component owner
    // has constructed its real UserController, BroadcastQueue and lifecycle authorities.  The
    // bridge retains no user/AMS state and never substitutes caller-supplied current/target IDs.
    user_activity_manager
        .attach_activity_manager(
            activity_manager_components.users(),
            activity_manager_components.broadcasts(),
            activity_manager_components.lifecycle(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "User ActivityManager attachment failed: {error}"
            ))
        });
    user_activity_manager.attach_persistent_effects(activity_manager_components.user_persistent_effects())
        .unwrap_or_else(|error| fatal(format_args!(
            "UserController AMS persistent/provider attachment failed: {error}")));
    user_activity_manager.attach_pre_boot_package(Arc::new(ActivityManagerPreBootPackageBridge(
        package_owner.pre_boot_package_adapter().unwrap_or_else(|error| {
            fatal(format_args!("Package PRE_BOOT query attachment failed: {error}"))
        }))))
        .unwrap_or_else(|error| fatal(format_args!(
            "UserController PRE_BOOT Package attachment failed: {error}")));
    user_activity_manager.attach_pre_boot_progress(Arc::new(
        native_activity_manager_runtime::pre_boot_notification::PreBootNotificationEffect::new(
            system_activity_thread.application_context())))
        .unwrap_or_else(|error| fatal(format_args!(
            "UserController PRE_BOOT Notification attachment failed: {error}")));
    let permission_activity_manager_lifecycle = permission
        .activity_manager_lifecycle_adapter()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Permission ActivityManager lifecycle projection failed: {error}"
            ))
        });
    activity_manager_components
        .attach_permission_uid_lifecycle(Arc::new(PermissionUidLifecycleBridge {
            permission: permission_activity_manager_lifecycle,
        }))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager Permission UID lifecycle attachment failed: {error}"
            ))
        });
    // AppOps remains the authority for the protected UID-removal transition.  This only makes
    // AMS's existing synchronous lifecycle seam point at the single composed AppOps owner.
    activity_manager_components
        .attach_app_ops_uid_lifecycle(Arc::new(appops.activity_manager.clone()))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager AppOps UID lifecycle attachment failed: {error}"
            ))
        });
    // Package's internal and PackageInstaller removal paths share the one AMS freezer/broadcast
    // authority and Permission's one two-phase package lifecycle. These attachments happen only
    // after AMS has its Permission/AppOps UID consumers, so readiness cannot acknowledge a
    // removal whose ACTION_UID_REMOVED tail would be dropped.
    package_owner
        .attach_package_uninstall_activity_manager_effects(Arc::new(
            activity_manager_components.package_removal_effects(),
        ))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package ActivityManager uninstall-effects attachment failed: {error}"
            ))
        });
    package_owner
        .attach_package_uninstall_permission_effects(
            permission.package_uninstall_permission_projection(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package Permission uninstall-effects attachment failed: {error}"
            ))
        });
    let cross_profile_apps_activity_manager =
        activity_manager_components.cross_profile_apps_activity_manager_projection();
    domain_activity_manager_effects
        .attach(
            activity_manager_components.domain_verification_shell_incoming_user_projection(),
            activity_manager_components.domain_verification_broadcast_projection(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DomainVerification ActivityManager attachment failed: {error}"
            ))
        });
    let activity_manager_binders = activity_manager_components
        .binders()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager Binder creation failed: {error}"
            ))
        });
    fn ams_wtf_uncaught_failure(message: &str) -> ! {
        native_framework::native_activity_thread_runtime::terminate_after_native_callback_failure("ActivityManager", message)
    }
    // RuntimeInit can report as soon as the real AMS service is available. DropBox's nullable
    // registry edge is resolved later, independently of this original service publication.
    let ams_build_facts = native_build_activity_manager_wtf_adapter::NativeBuildActivityManagerWtfFacts::new(
            boot_runtime_abi_facts().unwrap_or_else(|error| {
                fatal(format_args!("AMS WTF Build facts failed: {error}"))
            }),
        );
    activity_manager_components.configure_strictmode_reporting(android_io_thread.handler(),
        ams_build_facts.clone(), ams_wtf_uncaught_failure)
        .unwrap_or_else(|error| fatal(format_args!("AMS StrictMode construction failed: {error}")));
    struct WatchdogDropBoxSettings { legacy: NativeActivityManagerSettingsClient,
        original: native_framework::native_content_settings_client::NativeSettingsIntClient }
    impl SystemServerWtfSettings for WatchdogDropBoxSettings {
        fn logcat_lines_original(&self, tag: &str) -> Result<i32, CallbackFailure> {
            self.original.global(&format!("logcat_for_{tag}"), 0)
        }
        fn max_error_bytes_original(&self, tag: &str) -> Result<i32, CallbackFailure> {
            self.original.global(&format!("max_error_bytes_for_{tag}"), 192 * 1024)
        }
        fn logcat_lines(&self, tag: &str) -> Result<i32, String> {
            self.legacy.dropbox_logcat_lines(tag)
        }
        fn max_error_bytes(&self, tag: &str) -> Result<i32, String> {
            self.legacy.dropbox_max_error_bytes(tag)
        }
    }
    let ams_wtf = activity_manager_runtime.attach_system_server_wtf_authority(
        ams_build_facts,
        Arc::new(WatchdogDropBoxSettings { legacy: NativeActivityManagerSettingsClient::new(settings_consumers.system_server_settings()),
            original: settings_consumers.integers() }),
        ams_wtf_uncaught_failure,
    ).unwrap_or_else(|error| fatal(format_args!("AMS WTF construction failed: {error}")));
    let anr_ui_context=match system_activity_thread.system_ui_context(0){
        Ok(context)=>context,
        Err(failure)=>{pend_start_services_callback_failure(failure);return;}
    };
    activity_manager_components.attach_production_anr_policy(
        activity_manager_processes.as_ref(), settings_consumers.integers(),
        native_activity_manager_service::owner::ActivityManagerAnrUiInputs::new(
            &activity_manager_runtime, system_activity_thread.application_context(),
            anr_ui_context,
            system_content_resolver.clone(), Arc::clone(&package_watchdog)),
        battery_stats_device_idle.clone(), ams_wtf.clone(),
        package_owner.launcher_apps_package_adapter().unwrap_or_else(|error|
            fatal(format_args!("AMS original PackageManagerInternal source failed: {error}"))))
        .unwrap_or_else(|error| fatal(format_args!("AMS ANR policy attachment failed: {error}")));
    native_framework::native_framework_service_manager::add_service_with_options(
        "activity", activity_manager_binders.activity.as_binder(), true,
        native_framework::native_framework_service_manager::DUMP_FLAG_PRIORITY_CRITICAL
            | native_framework::native_framework_service_manager::DUMP_FLAG_PRIORITY_NORMAL
            | native_framework::native_framework_service_manager::DUMP_FLAG_PROTO)
        .unwrap_or_else(|error| fatal(format_args!("publishing activity failed: {error}")));
    ams_wtf.install_runtimeinit_route()
        .unwrap_or_else(|error| fatal(format_args!("AMS WTF publication failed: {error}")));
    cross_profile_apps_activity_manager
        .mark_activity_binder_published()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager CrossProfileApps publication acknowledgement failed: {error}"
            ))
        });
    system_activity_thread
        .attach_activity_manager(activity_manager_binders.components.clone())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "system ActivityThread ActivityManager attachment failed: {error}"
            ))
        });

    // The metadata facade uses the same User, system Context and Permission instances as PMS.
    // Attach before PlatformCompat/Domain scan reads, without a query-local fallback.
    let metadata_user = native_user.authority();
    let metadata_context = system_activity_thread.application_context();
    package_owner.attach_metadata_query_sources(native_package_service::PackageMetadataQuerySources {
        wellbeing_package: {
            let context = metadata_context.clone();
            Arc::new(move || {
                let role = context.role_manager()?.ok_or_else(|| binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER, Some("RoleManager was null")))?;
                Ok(role.role_holders_as_user("android.app.role.SYSTEM_WELLBEING",
                    context.user_id() as i32)?.into_iter().next())
            })
        },
        default_home_package: {
            let users = metadata_user.clone();
            let context = metadata_context.clone();
            Arc::new(move |user| {
                let parent = users.get_profile_parent_id(user);
                let Some(role) = context.role_manager()? else { return Ok(None); };
                let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
                Ok(role.role_holders_as_user("android.app.role.HOME", parent)?.into_iter().next())
            })
        },
        device_provisioned: {
            let settings = settings_consumers.integers();
            Arc::new(move || settings.global("device_provisioned", 0).map(|value| value == 1))
        },
        context_string: {
            let context = metadata_context.clone();
            Arc::new(move |id| context.system_context_string(id))
        },
        is_caller_recents: {
            let atms = activity_task_manager.clone();
            Arc::new(move |uid| atms.is_caller_recents(uid).map_err(|e| e.to_string()))
        },
        current_user_id: {
            let users = activity_manager_components.users();
            Arc::new(move || {
                let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
                native_activity_manager_service::ActivityManagerIncomingUserSource::current_user_id_checked(
                    users.as_ref(), caller.calling_pid(), caller.calling_uid())
            })
        },
        users: native_user.snapshot_authority(),
        user_is_unlocking_or_unlocked: Arc::new(move |user_id| {
            metadata_user.is_user_unlocking_or_unlocked(user_id).map_err(|error| error.to_string())
        }),
        check_calling_or_self_permission: Arc::new(move |permission_name| {
            metadata_context.check_calling_or_self_permission(permission_name)
        }),
        check_interact_across_profiles_preflight: {
            let context = system_activity_thread.application_context();
            Arc::new(move |uid, package| context.check_interact_across_profiles_preflight(uid, package))
        },
        permissions: Arc::new(permission.package_lifecycle_adapter()
            .unwrap_or_else(|error| fatal(format_args!("Package metadata Permission adapter failed: {error}")))),
    }).unwrap_or_else(|error| fatal(format_args!("Package metadata attachment failed: {error}")));

    // PlatformCompat reads PackageManagerInternal during the original PMS scan, before the
    // public Package Binders exist. Reuse this same restored Package/metadata source now;
    // attaching it does not certify the separate late runtime dependencies as ready.
    platform_compat
        .attach_package_source(package_owner.compat_package_source()
            .unwrap_or_else(|error| fatal(format_args!("PlatformCompat PMI source failed: {error}"))))
        .unwrap_or_else(|error| {
            fatal(format_args!("PlatformCompat restored Package attachment failed: {error}"))
        });

    // Package's verifier selection is the same live source used by DomainVerification's
    // Connection. Attach both Permission and Settings projections before the synchronous boot
    // scan completion; a missing edge must fail the Package publication rather than look like an
    // unavailable verifier.
    let domain_package_permission_source: Arc<dyn PackageDomainVerificationPermissionSource> =
        Arc::new(DomainPackagePermissionSource {
            projection: permission.domain_verification_permission_projection(),
        });
    let domain_package_timeout_source: Arc<dyn PackageDomainVerificationTimeoutSource> =
        Arc::new(DomainPackageTimeoutSource {
            client: settings_consumers.system_server_settings(),
        });
    domain_package_effects
        .attach(package_owner.snapshot_authority().domain_verification_effects_source(
            domain_package_permission_source,
            domain_package_timeout_source,
        ), native_user.snapshot_authority())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DomainVerification Package effects attachment failed: {error}"
            ))
        });

    // Complete PMS's actual scan/setProxy handoff before PackageManagerService.main publication.
    package_owner.complete_domain_verification_boot_inventory()
        .unwrap_or_else(|error| fatal(format_args!("Package DomainVerification inventory failed: {error}")));

    // Preserve Package's pre-publication controller handoff; its later AMS bundle uses
    // this exact Binder after Role is constructed.
    let package_permission_controller_binder = package_owner
        .take_permission_controller_binder()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package PermissionController Binder handoff failed: {error}"
            ))
        });
    // PackageManagerService.main publishes `package` first and `package_native` second. The
    // current empty-session path does not consume Package's install/direct/DataLoader operation
    // handoffs, so those remain exact-once late edges rather than false publication prerequisites.
    let package_binder = package_owner
        .release_package_binder_for_publication()
        .unwrap_or_else(|error| fatal(format_args!("Package Binder release failed: {error}")));
    native_framework::native_framework_service_manager::add_service(PACKAGE_SERVICE_NAME, package_binder.as_binder())
        .unwrap_or_else(|error| fatal(format_args!("publishing package failed: {error}")));
    let package_native_binder = package_owner
        .release_binder_for_publication()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PackageManagerNative Binder release failed: {error}"
            ))
        });
    native_framework::native_framework_service_manager::add_service(
        PACKAGE_NATIVE_SERVICE_NAME,
        package_native_binder.as_binder(),
    )
    .unwrap_or_else(|error| fatal(format_args!("publishing package_native failed: {error}")));
    package_owner
        .publication_complete()
        .unwrap_or_else(|error| fatal(format_args!("Package publication failed: {error}")));
    drop(package_manager_watchdog_pause);

    // Reconcile restored overrides in the original post-publication slot, after the actual
    // FIFO boot cleanup/Domain scan has completed. The earlier Package source attachment lets
    // constructor-time Compat queries use the original loaded overrides and live PMI facts.
    platform_compat.reconcile_package_overrides_after_restore()
        .unwrap_or_else(|error| {
            fatal(format_args!("PlatformCompat restored Package override reconciliation failed: {error}"))
        });
    package_owner.attach_explicit_intent_filter_compat_source(platform_compat.explicit_intent_filter_compat_source()
        .unwrap_or_else(|error| fatal(format_args!("PlatformCompat intent-filter source unavailable: {error}"))))
        .unwrap_or_else(|error| fatal(format_args!("Package intent-filter source attachment failed: {error}")));

    // Original InitAttributerCache slot after UserManager/Package startup and before
    // SetSystemProcess. ATMS uses this exact system-process AttributeCache singleton.
    native_framework::native_attribute_cache::init(system_activity_thread.application_context());

    // Original setSystemProcess publication, before installing the system Application. Native
    // SensorService's libbinder permission checks use this same AMS owner, not a local bypass.
    native_framework::native_framework_service_manager::add_service(
        "permission", activity_manager_binders.permission.clone())
        .unwrap_or_else(|error| fatal(format_args!("publishing permission failed: {error}")));

    // API-34 `setSystemProcess` updates ActivityThread's already-created framework Application
    // from one current Package generation, then installs this process and the exact returned
    // ApplicationThread Binder into AMS. AppData/Storage is deliberately absent here: AOSP does
    // not wait for Package's asynchronous AppData preparation until much later in boot.
    let system_application_package_authority = package_owner.snapshot_authority();
    let system_application_projection = system_application_package_authority
        .system_application_projection()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package system Application projection failed: {error}"
            ))
        });
    let system_process_projection = activity_manager_package
        .system_process_spec()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package system process projection failed: {error}"
            ))
        });
    if system_application_projection.package_generation
        != system_process_projection.package_generation
    {
        fatal(format_args!(
            "Package system Application generation {} does not match system process generation {}",
            system_application_projection.package_generation,
            system_process_projection.package_generation
        ));
    }
    if !system_application_package_authority
        .system_application_projection_is_current(&system_application_projection)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package system Application revalidation failed: {error}"
            ))
        })
    {
        fatal("Package system Application projection became stale before setSystemProcess");
    }
    let system_application_join_key = system_application_projection.join_key();
    let installed_package_generation = system_application_projection.package_generation;
    let system_context_target_sdk = system_application_projection.target_sdk_version;
    let system_runtime_path = PathBuf::from(&system_process_projection.process.runtime_path);
    let application_thread = system_activity_thread
        .install_system_application(SystemApplicationInfo {
            package_name: system_application_projection.package_name,
            uid: system_application_projection.uid,
            user_id: system_application_projection.user_id,
            package_generation: installed_package_generation,
            target_sdk_version: system_application_projection.target_sdk_version,
            application_flags: system_application_projection.application_flags,
            application_on_back_invoked_callback_enabled:
                system_application_projection.application_on_back_invoked_callback_enabled,
            application_process_name: system_application_projection.application_process_name,
            is_debuggable: system_application_projection.debuggable,
            shared_uid: system_application_projection.shared_uid,
            base_code_path: PathBuf::from(system_application_projection.base_code_path),
            split_code_paths: system_application_projection
                .split_code_paths
                .into_iter()
                .map(|(name, path)| (name, PathBuf::from(path)))
                .collect(),
            shared_library_files: system_application_projection.shared_library_files,
            native_runtime_path: system_runtime_path,
        })
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "system ActivityThread Application install failed: {error}"
            ))
        });
    if let Err(failure) = activity_manager_components
        .install_system_process(
            activity_manager_processes.as_ref(),
            system_process_projection,
            installed_package_generation,
            application_thread,
        ) {
            pend_start_services_callback_failure(failure);
            return;
        }
    // Watchdog.init first publishes mActivity for the timeout's nullable DropBox branch, then
    // registers the permission-protected Context receiver on systemMain's default main Handler.
    // The receiver calls the actual published IPowerManager and catches only RemoteException.
    let mut watchdog_reboot_receiver = None;
    if let Some(watchdog_effects) = &watchdog_effects {
        let watchdog_owner = watchdog.as_ref().expect("process Watchdog exists");
        match watchdog_owner.init(
            Arc::new(SystemServerWatchdogActivityManager(ams_wtf.clone())),
            |watchdog_owner| register_reboot_receiver(&system_activity_thread,
                watchdog_owner, watchdog_effects.clone())) {
            Ok(receiver) => watchdog_reboot_receiver = Some(receiver),
            Err(original) => {
                pend_start_services_callback_failure(original);
                return;
            }
        }
    }

    // Original OMS construction and publication slot after setSystemProcess.
    let overlay_package_source = package_owner.overlay_package_facts_source(Arc::new(
        crate::system_config_overlay_adapter::SystemConfigOverlaySource));
    let overlay_initial_resources =
        crate::overlay_resources::OverlayInitialResources::restore_and_initialize(
            &system_activity_thread.application_context(), &native_user.snapshot_authority(),
            &overlay_package_source,
            foreground_thread.handler())
        .unwrap_or_else(|error| fatal(format_args!("Overlay initial resources failed: {error}")));
    overlay_integration::publish(overlay_initial_resources.authority, overlay_package_source,
        &foreground_thread.handler(), activity_manager_components.users(),
        activity_manager_runtime.permission_authority(), activity_manager_processes.processes(),
        activity_manager_components.broadcasts(), activity_task_manager.clone())
        .unwrap_or_else(|error| fatal(format_args!("OverlayManager publication failed: {error}")));

    // Original bootstrap slot, shared by normal and diagnostic startup. Later Context Sensor
    // consumers wait for this actual C++ owner; a diagnostic-only launch creates a Native-only
    // missing-producer dependency. Unfinished operations remain explicit failures, not readiness.
    {
        let sensor_privacy = crate::sensor_privacy_service::SensorPrivacyLifecycle::new(
            &system_activity_thread, package_owner.snapshot_authority(),
            native_user.snapshot_authority(), settings_consumers.sensor_privacy())
            .unwrap_or_else(|error| fatal(format_args!("SensorPrivacy construction failed: {error}")));
        system_service_manager.start_service(Arc::new(sensor_privacy))
            .unwrap_or_else(|error| fatal(format_args!("SensorPrivacy onStart failed: {error}")));
        // The original C++ engine's onFirstRef queries/registers with these already-published
        // AMS/Package/AppOps/Permission/SensorPrivacy owners. No second engine or daemon.
        let sensors = crate::sensor_service::SensorService::new()
            .unwrap_or_else(|error| fatal(format_args!("SensorService construction failed: {error}")));
        system_service_manager.start_service(Arc::new(sensors))
            .unwrap_or_else(|error| fatal(format_args!("SensorService onStart failed: {error}")));
    }

    // startCoreServices first constructs SystemConfigService and publishes its original
    // `system_config` Binder from onStart. It retains the same SystemConfig singleton already
    // consumed by Package/User, before Battery and UsageStats; SettingsProvider later queries
    // this Binder for the default VR-listener migration.
    if !system_service_manager
        .start_service(SystemConfigLifecycle::new(Arc::clone(&system_config),
            system_activity_thread.application_context()))
        .unwrap_or_else(|error| fatal(format_args!("SystemConfigService onStart failed: {error}")))
    {
        fatal("SystemConfigService was already registered in SystemServiceManager");
    }

    // startCoreServices starts BatteryService before CachedDeviceState. Its onStart waits
    // for the real Health HAL callback, publishes the battery and batteryproperties Binders,
    // then the one BatteryManagerInternal owner before phase 500. CachedDeviceState and
    // PowerManagerService therefore observe the same AOSP local
    // service rather than a bootstrap value. The shutdown Activity edge is deliberately an
    // explicit diagnostic error until ActivityStarter's real framework-app binding is attached.
    let battery_service = NativeBatteryService::start_production(
        BatteryServiceProductionDependencies {
            broadcasts: activity_manager_components.broadcasts(),
            battery_stats: Arc::clone(&battery_stats_device_idle),
            shutdown_activity: Arc::new(UnavailableBatteryShutdownActivityClient),
        },
    )
    .unwrap_or_else(|error| fatal(format_args!("BatteryService construction failed: {error}")));
    system_service_manager
        .start_service(Arc::new(battery_service))
        .unwrap_or_else(|error| fatal(format_args!("BatteryService start failed: {error}")));

    // UsageStatsService is the next original core service after Battery. Its constructor only
    // retains the system Context/Injector inputs; SystemServiceManager invokes onStart on this
    // same Arc, and only that owner may construct AppStandby or publish its LocalService/Binder.
    let app_scheduling_thread =
        AppSchedulingModuleThread::process_shared().unwrap_or_else(|error| {
            fatal(format_args!(
                "AppSchedulingModuleThread construction failed: {error}"
            ))
        });
    let usage_stats = UsageStatsService::new(
        system_activity_thread.application_context(),
        Arc::clone(&system_activity_thread),
        PathBuf::from("/data"),
        android_background_thread.handler(),
        Arc::clone(&app_scheduling_thread),
    );
    // The same Settings resolver and DeviceConfig view selected for SystemServer are captured
    // by AppStandby's original constructor path. Registration and live reads remain at its
    // phase-500 entry, not at this dependency handoff.
    usage_stats.attach_app_standby_phase500_sources(
        settings_consumers.app_standby(), system_device_config.clone())
        .unwrap_or_else(|error| fatal(format_args!(
            "UsageStats AppStandby phase-500 dependency attachment failed: {error}")));
    usage_stats
        .attach_usage_phase500_settings(settings_consumers.usage_stats())
        .unwrap_or_else(|error| fatal(format_args!(
            "UsageStats phase-500 Settings dependency attachment failed: {error}")));
    system_service_manager
        .start_service(UsageStatsSystemService::new(Arc::clone(&usage_stats)))
        .unwrap_or_else(|error| fatal(format_args!("UsageStats onStart failed: {error}")));
    let usage_internal = native_usage_stats_internal_client::UsageStatsInternal::get()
        .unwrap_or_else(|| fatal("UsageStats LocalService missing after onStart"));
    activity_manager_runtime.set_usage_stats_manager(usage_internal,
        |same_usage| activity_task_manager.set_usage_stats_manager(same_usage))
        .unwrap_or_else(|error| fatal(format_args!("AMS.setUsageStatsManager failed: {error}")));
    let app_standby = usage_stats.app_standby()
        .unwrap_or_else(|error| fatal(format_args!("UsageStats AppStandby handoff failed: {error}")));

    // Only dependency routes are prepared here. The single NPMS instance is constructed
    // at its original startOtherServices position after NetworkStats publication.
    let network_policy_power_allowlist = Arc::new(NetworkPolicyPowerAllowlistBridge::new());
    let device_idle_network_policy = Arc::new(DeviceIdleNetworkPolicyBridge::new());
    let network_policy_dependencies = NativeNetworkPolicyDeviceIdleDependencies {
            users: Arc::new(NetworkPolicyUsersBridge {
                users: native_user.snapshot_authority(),
            }),
            packages: Arc::new(NetworkPolicyPackagesBridge {
                packages: package_owner.snapshot_authority(),
            }),
            usage_stats: Arc::new(NetworkPolicyUsageStatsBridge {
                app_standby: Arc::clone(&app_standby),
            }),
            activity_manager: Arc::new(NetworkPolicyActivityManagerBridge {
                uid_state: activity_manager_runtime.uid_state_authority(),
            }),
            power_allowlist: network_policy_power_allowlist.clone(),
        };

    // CachedDeviceState follows BatteryService and BinderCallsStats, matching the AOSP core
    // service ordering. Its phase-500 receiver and initial queries remain owned by that service.
    system_service_manager
        .start_service(Arc::new(
            crate::cached_device_state_service::NativeCachedDeviceStateService::new(
                system_activity_thread.application_context(),
                system_activity_thread.clone(),
            ),
        ))
        .unwrap_or_else(|error| fatal(format_args!("CachedDeviceState start failed: {error}")));

    let binder_calls_stats = Arc::new(
        crate::binder_calls_stats_lifecycle::BinderCallsStatsLifecycle::new(
            system_activity_thread.application_context(),
            &android_background_thread,
        ),
    );
    system_service_manager
        .start_service(binder_calls_stats.clone())
        .unwrap_or_else(|error| fatal(format_args!("BinderCallsStats start failed: {error}")));

    if diagnostic_ams_ready_requested {
        // PLAN.md's core-recovery-only exception: do not register TelecomLoader, so phase 550
        // cannot bind the non-core TelecomService. The normal product branch below is unchanged;
        // this is neither Telecom readiness nor a D01–D03 minimum/boot acceptance claim.
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemServer",
            "CORE DIAGNOSTIC: TelecomLoader explicitly deferred; TelecomService binding and normal Android readiness remain unfinished");
    } else {
        // Original SystemServer feature expression and short-circuit order, before Registry/Account.
        let telecom_package_manager = system_activity_thread.application_context().package_manager()
            .unwrap_or_else(|error| fatal(format_args!("TelecomLoader PackageManager lookup failed: {error}")))
            .unwrap_or_else(|| fatal("TelecomLoader Context PackageManager is null"));
        let telecom_feature = |name| telecom_package_manager.has_system_feature(Some(name), 0)
            .unwrap_or_else(|error| fatal(format_args!("TelecomLoader feature query failed: {error}")));
        if telecom_feature("android.hardware.microphone")
            || telecom_feature("android.software.telecom")
            || telecom_feature("android.hardware.telephony") {
            let telecom = crate::telecom_loader::NativeTelecomLoaderService::new(
                Arc::clone(&system_activity_thread), &legacy_permission, native_user.snapshot_authority())
                .unwrap_or_else(|error| fatal(format_args!("TelecomLoader construction failed: {error}")));
            system_service_manager.start_service(telecom)
                .unwrap_or_else(|error| fatal(format_args!("starting TelecomLoader failed: {error}")));
        }
    }

    // SystemServer constructs TelephonyRegistry before Account/Content. PermissionPolicy later
    // attaches to this same owner; its phase-520 consumer must not determine construction time.
    let telephony_manager = Arc::new(NativeTelephonyManagerCurrentPath::new(
        telephony_framework_resources,
    ));
    let telephony_registry = NativeTelephonyRegistryPermissionPolicyOwner::new(
        system_activity_thread.application_context(), system_device_config.clone())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "TelephonyRegistry PermissionPolicy owner construction failed: {error}"
            ))
        });

    native_framework::native_framework_service_manager::add_service("telephony.registry", telephony_registry.binder())
        .unwrap_or_else(|error| fatal(format_args!("publishing telephony.registry failed: {error}")));

    // AccountManagerService precedes ContentService and system Providers. Construction creates
    // its original Handler and registrations, not a user database. Injector database paths come
    // from Environment; first-user open/unlock retains Account/User checks at that operation.
    // Unreached UI, Notification and authenticator-session effects remain explicitly unattached.
    let account_storage = Arc::new(AccountDatabasePathsBridge::new().unwrap_or_else(|error| {
        fatal(format_args!("Account Environment paths failed: {error}"))
    }));
    let account = Arc::new(
        NativeAccountSystemServerComposition::compose_for_system_server(
            NativeAccountSystemServerDependencies {
                environment: Arc::new(MatchedBootAccountEnvironment::new(
                    system_activity_thread.application_context(),
                    native_user.snapshot_authority(),
                    appops.account.clone(),
                    activity_manager_components.users(),
                    activity_manager_runtime.permission_authority(),
                )),
                storage: account_storage.clone(),
                authenticator_cache: Arc::new(native_account_state::AuthenticatorCache::new(
                    account_storage.data_directory().to_path_buf(),
                    Arc::new(SystemServerRegisteredServicesEnvironment::new(
                        system_activity_thread.application_context())),
                ).unwrap_or_else(|error| fatal(format_args!(
                    "AccountAuthenticatorCache construction failed: {error}")))),
                broadcasts: Some(Arc::new(AccountBroadcastBridge(system_activity_thread.clone()))),
                notifications: None,
                ui: None,
                authenticator_connector: None,
                authenticator_services: Arc::new(AccountAuthenticatorPackageBridge::new(
                    package_owner.snapshot_authority(),
                    system_activity_thread.application_context(),
                )),
                permission_changes: Arc::new(AccountPermissionChangeSourceBridge::new(
                    permission.permission_change_source(),
                )),
                appops_lifecycle: Arc::new(AccountAppOpsLifecycleSourceBridge::new(
                    appops.account.clone(),
                    {
                        let users = activity_manager_components.users();
                        Arc::new(move || users.current_user_id())
                    },
                    system_activity_thread.application_context(),
                )),
            },
        )
        .unwrap_or_else(|error| fatal(format_args!("Account composition failed: {error}"))),
    );
    let account_local_service = account
        .local_service()
        .unwrap_or_else(|error| fatal(format_args!("Account local service failed: {error}")));
    let account_constructor_receivers = account.constructor_receivers().unwrap_or_else(|error| {
        fatal(format_args!(
            "Account constructor receivers failed: {error}"
        ))
    });

    let mut account_package_removed_filter = IntentFilter::default();
    account_package_removed_filter.add_action("android.intent.action.PACKAGE_REMOVED");
    account_package_removed_filter.add_data_scheme("package");
    let (account_package_removed_receiver, sticky) = system_activity_thread
        .register_receiver(
            Some(Box::new(AccountPackageRemovedBroadcastReceiver::new(
                account_constructor_receivers.package_removed,
            ))),
            ReceiverRegistrationSpec {
                filter: account_package_removed_filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Account PACKAGE_REMOVED receiver registration failed: {error}"
            ))
        });
    if sticky.is_some() {
        fatal("Account PACKAGE_REMOVED registration unexpectedly returned a sticky broadcast");
    }
    let account_package_removed_receiver = account_package_removed_receiver.unwrap_or_else(|| {
        fatal("Account PACKAGE_REMOVED registration omitted its receiver handle")
    });

    let mut account_user_removed_filter = IntentFilter::default();
    account_user_removed_filter.add_action(ACTION_USER_REMOVED);
    let (account_user_removed_receiver, sticky) = system_activity_thread
        .register_receiver(
            Some(Box::new(AccountUserRemovedBroadcastReceiver::new(
                account_constructor_receivers.user_removed,
            ))),
            ReceiverRegistrationSpec {
                filter: account_user_removed_filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Account USER_REMOVED receiver registration failed: {error}"
            ))
        });
    if sticky.is_some() {
        fatal("Account USER_REMOVED registration unexpectedly returned a sticky broadcast");
    }
    let account_user_removed_receiver = account_user_removed_receiver
        .unwrap_or_else(|| fatal("Account USER_REMOVED registration omitted its receiver handle"));

    let mut account_package_monitor_data_filter = IntentFilter {
        priority: 1_000,
        ..IntentFilter::default()
    };
    for action in [
        "android.intent.action.PACKAGE_ADDED",
        "android.intent.action.PACKAGE_REMOVED",
        "android.intent.action.PACKAGE_CHANGED",
        "android.intent.action.QUERY_PACKAGE_RESTART",
        "android.intent.action.PACKAGE_RESTARTED",
        "android.intent.action.PACKAGE_DATA_CLEARED",
    ] {
        account_package_monitor_data_filter.add_action(action);
    }
    account_package_monitor_data_filter.add_data_scheme("package");
    let (account_package_monitor_receiver, sticky) = system_activity_thread
        .register_receiver_on_handler(
            Box::new(AccountPackageMonitorBroadcastReceiver::new(
                account_constructor_receivers.package_monitor,
            )),
            ReceiverRegistrationSpec {
                filter: account_package_monitor_data_filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
            &account.owner_handler(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Account PackageMonitor data registration failed: {error}"
            ))
        });
    if sticky.is_some() {
        fatal("Account PackageMonitor data registration unexpectedly returned sticky");
    }
    let account_package_monitor_receiver = account_package_monitor_receiver;
    let mut account_package_monitor_non_data_filter = IntentFilter {
        priority: 1_000,
        ..IntentFilter::default()
    };
    for action in [
        "android.intent.action.UID_REMOVED",
        "android.intent.action.USER_STOPPED",
        "android.intent.action.PACKAGES_SUSPENDED",
        "android.intent.action.PACKAGES_UNSUSPENDED",
    ] {
        account_package_monitor_non_data_filter.add_action(action);
    }
    if system_activity_thread
        .register_additional_receiver_filter(
            &account_package_monitor_receiver,
            ReceiverRegistrationSpec {
                filter: account_package_monitor_non_data_filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Account PackageMonitor non-data registration failed: {error}"
            ))
        })
        .is_some()
    {
        fatal("Account PackageMonitor non-data registration unexpectedly returned sticky");
    }
    let mut account_package_monitor_external_filter = IntentFilter {
        priority: 1_000,
        ..IntentFilter::default()
    };
    account_package_monitor_external_filter
        .add_action("android.intent.action.EXTERNAL_APPLICATIONS_AVAILABLE");
    account_package_monitor_external_filter
        .add_action("android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE");
    if system_activity_thread
        .register_additional_receiver_filter(
            &account_package_monitor_receiver,
            ReceiverRegistrationSpec {
                filter: account_package_monitor_external_filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Account PackageMonitor external registration failed: {error}"
            ))
        })
        .is_some()
    {
        fatal("Account PackageMonitor external registration unexpectedly returned sticky");
    }

    let mut account_authenticator_package_filter = IntentFilter {
        priority: 1_000,
        ..IntentFilter::default()
    };
    account_authenticator_package_filter.add_action("android.intent.action.PACKAGE_ADDED");
    account_authenticator_package_filter.add_action("android.intent.action.PACKAGE_CHANGED");
    account_authenticator_package_filter.add_action("android.intent.action.PACKAGE_REMOVED");
    account_authenticator_package_filter.add_data_scheme("package");
    let (account_authenticator_package_receiver, sticky) = system_activity_thread
        .register_receiver_on_handler(
            Box::new(AccountAuthenticatorPackageBroadcastReceiver::new(
                account_constructor_receivers.authenticator_cache.clone(),
            )),
            ReceiverRegistrationSpec {
                filter: account_authenticator_package_filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
            &android_background_thread.handler(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Account authenticator Package receiver registration failed: {error}"
            ))
        });
    if sticky.is_some() {
        fatal("Account authenticator Package registration unexpectedly returned sticky");
    }

    let mut account_authenticator_external_filter = IntentFilter {
        priority: 1_000,
        ..IntentFilter::default()
    };
    account_authenticator_external_filter
        .add_action("android.intent.action.EXTERNAL_APPLICATIONS_AVAILABLE");
    account_authenticator_external_filter
        .add_action("android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE");
    let (account_authenticator_external_receiver, sticky) = system_activity_thread
        .register_receiver_on_handler(
            Box::new(AccountAuthenticatorExternalBroadcastReceiver::new(
                account_constructor_receivers.authenticator_cache.clone(),
            )),
            ReceiverRegistrationSpec {
                filter: account_authenticator_external_filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
            &android_background_thread.handler(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Account authenticator external receiver registration failed: {error}"
            ))
        });
    if sticky.is_some() {
        fatal("Account authenticator external registration unexpectedly returned sticky");
    }

    let mut account_authenticator_user_removed_filter = IntentFilter {
        priority: 1_000,
        ..IntentFilter::default()
    };
    account_authenticator_user_removed_filter.add_action(ACTION_USER_REMOVED);
    let (account_authenticator_user_removed_receiver, sticky) = system_activity_thread
        .register_receiver_on_handler(
            Box::new(AccountAuthenticatorUserRemovedBroadcastReceiver::new(
                account_constructor_receivers.authenticator_cache,
            )),
            ReceiverRegistrationSpec {
                filter: account_authenticator_user_removed_filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
            &android_background_thread.handler(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Account authenticator USER_REMOVED receiver registration failed: {error}"
            ))
        });
    if sticky.is_some() {
        fatal("Account authenticator USER_REMOVED registration unexpectedly returned sticky");
    }
    account
        .constructor_receivers_complete()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Account constructor receiver topology failed: {error}"
            ))
        });
    if !system_service_manager
        .start_service(Arc::new(AccountLifecycleSystemService::new(
            account.clone(),
        )))
        .unwrap_or_else(|error| fatal(format_args!("starting Account lifecycle failed: {error}")))
    {
        fatal("Account lifecycle was already registered in SystemServiceManager");
    }

    // ContentService is constructed and published after Account and before system Providers. The
    // observer authority and the late SyncManager edge remain on this one lifecycle object;
    // phase 550 enters the same attachment and cannot be replaced by empty-account scheduling.
    let content_factory_test = native_framework::native_factory_test::get_mode()
        .unwrap_or_else(|error| fatal(format_args!("ContentService FactoryTest mode failed: {error}")))
        == native_framework::native_factory_test::FACTORY_TEST_LOW_LEVEL;
    let content_observer_registry = Arc::new(ServerObserverRegistry::default());
    let content_observer_death =
        ContentObserverBinderDeathAuthority::new(content_observer_registry.clone());
    let content_service = NativeContentObserverServiceProductionComposition::new(
        NativeContentObserverServiceProductionDependencies {
            binder_identity: Arc::new(SystemServerContentBinderIdentity),
            users: Arc::new(SystemServerContentUsers::new(
                activity_manager_components.users(),
            )),
            cross_user_permissions: Arc::new(SystemServerContentCrossUserPermissions::new(
                activity_manager_runtime.permission_authority(),
            )),
            uri_grants: Arc::new(SystemServerContentUriGrants::new()),
            activity_manager: Arc::new(SystemServerContentActivityManager::new(
                activity_manager_components.content_service_projection(),
            )),
            packages: Arc::new(SystemServerContentPackages::new(
                system_activity_thread.application_context(),
            )),
            observer_death: Arc::new(content_observer_death),
            observer_dispatch: Arc::new(SystemServerContentObserverDispatch::new(
                android_background_thread.handler(),
            )),
        },
    );
    let content_binder = export_content_service(content_service.service(), &content_observer_registry);
    let system_content_service = connect_content_service(content_binder.clone());
    // Bind the real SyncManager constructor to this exact ContentService instance before its
    // lifecycle is published. Phase 550 remains the construction point; this attachment only
    // supplies the original Context, shared observer endpoint, and already-live local owners.
    let sync_sources = Arc::new(SystemServerSyncSources::new(
        system_activity_thread.application_context(),
        Arc::clone(&system_activity_thread),
        system_content_resolver.clone(),
        settings_consumers.integers(),
        Arc::clone(&system_content_service),
        system_context_target_sdk,
        system_device_config.clone(),
        account_local_service.clone(),
        Arc::clone(&activity_manager_internal),
        uri_system_dir,
        debuggable_build,
        sync_build_fingerprint,
    ));
    // Complete only this services.jar class-loader capability. Registration does not create
    // a Service, logger, SyncManager or execution owner; ActivityThread's real CREATE_SERVICE
    // delivery remains the constructor/attachment/onCreate boundary.
    system_activity_thread
        .attach_sync_job_service_constructor(Arc::new(SystemServerSyncJobServiceConstructor::new(
            sync_sources.as_ref(),
        )))
        .unwrap_or_else(|error| fatal(format_args!(
            "SyncJobService class constructor attachment failed: {error}"
        )));
    let sync_constructor = Arc::new(SystemServerSyncConstructor::new(
        system_activity_thread.application_context(),
        Arc::clone(&system_activity_thread),
        android_background_thread.handler(),
        power_stats_environment.data_directory().to_path_buf(),
        sync_sources,
        content_factory_test,
    ));
    content_service
        .attach_sync_manager_constructor(
            sync_constructor,
            Arc::new(SystemServerContentActivityManager::new(
                activity_manager_components.content_service_projection(),
            )),
            Arc::new(SystemServerSyncDiagnostics),
        )
        .unwrap_or_else(|error| fatal(format_args!(
            "ContentService SyncManager attachment failed: {error}"
        )));
    // Finish the original constructor before lifecycle publication: provider registration,
    // same receiver's package and locale filters, then the AccountManagerInternal capture.
    // The preceding Sync attachment only supplies a lazy constructor, so the provider can
    // call the real owner even during construction without an eager manager or readiness flag.
    content_service.complete_constructor(
        &system_activity_thread.application_context(),
        &system_activity_thread,
        &SystemServerContentConstructorTailSources::new(
            system_activity_thread.application_context(), &legacy_permission, &account,
        ),
    ).unwrap_or_else(|error| fatal(format_args!(
        "ContentService constructor tail failed: {error}"
    )));
    let device_policy_content_service = Arc::clone(&system_content_service);
    activity_manager_lifecycle
        .attach_broadcast_observer_inputs(
            settings_consumers.broadcast(),
            Arc::clone(&system_content_service),
            system_device_config.clone(),
            activity_manager_runtime.main_handler(),
            system_context_target_sdk,
            activity_manager_runtime.uid_observer_controller(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!("AMS Broadcast observer inputs attachment failed: {error}"))
        });
    if !system_service_manager
        .start_service(Arc::new(ContentLifecycleSystemService {
            binder: content_binder,
            notify_effects: content_service.notify_effects_attachment(),
        }))
        .unwrap_or_else(|error| fatal(format_args!("starting ContentService failed: {error}")))
    {
        fatal("ContentService lifecycle was already registered in SystemServiceManager");
    }

    // ActivityThread's system-process ContentProvider client is the same already-attached
    // `activity` Binder.  Only StrictMode's stateless startup lease is injected here; lifecycle,
    // publication, Binder death and LoadedPackage/component ownership remain inside the existing
    // ActivityThread/AMS owners and no second Binder endpoint or queue is constructed.
    system_activity_thread
        .attach_content_provider_runtime(NativeSystemContentProviderRuntimeDependencies {
            startup_policy: Arc::new(NativeStrictModeContentProviderStartupPolicy::new()),
        })
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "system ActivityThread ContentProvider runtime attachment failed: {error}"
            ))
        });

    // API-34 installs the Package-selected `system` process providers before any system-server
    // ContentResolver consumer can acquire Settings. Close exactly the two components present on
    // this product's real bind path: cross-package SettingsProvider and framework-owned
    // IconsContentProvider. The Icons provider's lifecycle is live here; its D04-only rendering
    // authority remains call-gated because the matched D01-D03 boot workload does not open icon
    // files. No other provider or owner domain is inferred from this batch.
    let system_provider_batch = activity_manager_components
        .take_system_provider_install_batch(activity_manager_processes.as_ref())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager system-provider selection failed: {error}"
            ))
        })
        .into_activity_thread_batch();
    const SETTINGS_PROVIDER_PACKAGE: &str = "com.android.providers.settings";
    const SETTINGS_PROVIDER_CLASS: &str = "com.android.providers.settings.SettingsProvider";
    const ICONS_PROVIDER_PACKAGE: &str = "android";
    const ICONS_PROVIDER_CLASS: &str = "com.android.server.textclassifier.IconsContentProvider";
    for provider in &system_provider_batch.providers {
        if !((provider.package_name == SETTINGS_PROVIDER_PACKAGE
            && provider.class_name == SETTINGS_PROVIDER_CLASS)
            || (provider.package_name == ICONS_PROVIDER_PACKAGE
                && provider.class_name == ICONS_PROVIDER_CLASS))
        {
            fatal(format_args!(
                "system-provider path reached unscoped component {}/{}",
                provider.package_name, provider.class_name
            ));
        }
    }
    let settings_provider = system_provider_batch
        .providers
        .iter()
        .find(|provider| {
            provider.package_name == SETTINGS_PROVIDER_PACKAGE
                && provider.class_name == SETTINGS_PROVIDER_CLASS
        })
        .cloned()
        .unwrap_or_else(|| fatal("Package omitted SettingsProvider from the system bind path"));
    let settings_provider_endpoint = allocate_content_provider_endpoint_id()
        .unwrap_or_else(|error| fatal(format_args!("SettingsProvider endpoint failed: {error}")));
    let settings_provider_backup = NativeBackupSettingsProviderProjection::new(
        Arc::clone(&backup_install_restore_authority),
        BackupDataChangedCallerIdentity {
            pid: service_pid,
            uid: SYSTEM_UID,
            user_id: USER_SYSTEM,
        },
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "SettingsProvider Backup projection failed: {error}"
        ))
    });
    let settings_provider_factory = SettingsProviderImageHostFactory::new(
        PathBuf::from(native_settings_provider_artifact_metadata::CANONICAL_IMAGE_PATH),
        settings_provider_max_supported_users,
        settings_provider.package_generation,
        SettingsProviderImageDependencies {
            resource_assets: package_owner.resource_asset_facts_source(),
            main_handler: runtime.main_handler(),
            content_service: Arc::clone(&system_content_service),
            activity_thread: Arc::clone(&system_activity_thread),
            background_handler: activity_manager_runtime.background_handler(),
            permissions: permission.settings_provider_permission_projection(),
            packages: package_owner.settings_provider_facts_source(),
            activity_manager: activity_manager_components
                .settings_provider_activity_manager_projection()
                .unwrap_or_else(|error| {
                    fatal(format_args!(
                        "SettingsProvider AMS projection failed: {error}"
                    ))
                }),
            users: native_user.settings_provider_user_projection(),
            // The restored-state onCreate path does not evaluate a compat change. Preserve the
            // real callback slot and fail closed if a later call reaches it before PlatformCompat
            // has its D06 UsageStats late source; do not expand that unrelated domain here.
            compat: None,
            app_ops: appops.settings_provider.clone(),
            backup: settings_provider_backup,
        },
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "SettingsProvider image factory failed: {error}"
        ))
    });
    if let Err(error) = system_activity_thread
        .register_settings_system_provider(NativeSettingsSystemProviderRegistration {
            native_libraries: settings_provider.application_info.native_libraries.clone(),
            provider: settings_provider,
            selected_isa: native_settings_provider_artifact_metadata::SELECTED_ISA.to_owned(),
            native_image_path: PathBuf::from(
                native_settings_provider_artifact_metadata::CANONICAL_IMAGE_PATH,
            ),
            native_image_id: native_settings_provider_artifact_metadata::IMAGE_ID,
            endpoint_id: settings_provider_endpoint,
            host_factory: Arc::new(settings_provider_factory),
        })
    {
        match error {
            native_framework::native_activity_thread_runtime::ActivityThreadStartupError::Original(failure) => {
                pend_start_services_callback_failure(failure);
                return;
            }
            error => fatal(format_args!(
                "system ActivityThread SettingsProvider registration failed: {error}")),
        }
    }

    let icons_provider = system_provider_batch
        .providers
        .iter()
        .find(|provider| {
            provider.package_name == ICONS_PROVIDER_PACKAGE
                && provider.class_name == ICONS_PROVIDER_CLASS
        })
        .cloned()
        .unwrap_or_else(|| fatal("Package omitted IconsContentProvider from the system bind path"));
    let icons_provider_endpoint = allocate_content_provider_endpoint_id().unwrap_or_else(|error| {
        fatal(format_args!(
            "IconsContentProvider endpoint failed: {error}"
        ))
    });
    system_activity_thread
        .register_icons_system_provider(NativeIconsSystemProviderRegistration {
            provider: icons_provider,
            endpoint_id: icons_provider_endpoint,
            host_factory: NativeIconsContentProviderHostFactory::new_pending_resources(),
        })
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "system ActivityThread IconsContentProvider registration failed: {error}"
            ))
        });
    let system_provider_detach_receipts = match system_activity_thread
        .install_system_providers(system_provider_batch) {
        Ok(receipts) => receipts,
        Err(error) => {
            // The original startOtherServices core-service catch logs and rethrows before
            // SystemServer.run's StartServices catch; neither replaces the provider Throwable.
            native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
                "******************************************");
            native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
                "************ Failure starting core service");
            pend_start_services_callback_failure(error.into_callback_failure());
            return;
        }
    };
    activity_manager_components
        .attach_published_system_provider_detach_receipts(system_provider_detach_receipts)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager system-provider detach handoff failed: {error}"
            ))
        });

    if let Err(failure) = activity_manager_components.start_constants(
        activity_manager_processes.as_ref(), &system_activity_thread.application_context(), NativeActivityManagerSettingsClient::new(settings_consumers.system_server_settings()),
        system_content_service.clone(), &system_device_config, &runtime.main_handler(),
        &system_activity_thread.main_thread_handler(), system_context_target_sdk) {
        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
            "******************************************");
        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
            "************ Failure starting core service");
        pend_start_services_callback_failure(failure);
        return;
    }

    if let Err(failure) = activity_manager_runtime.on_settings_provider_published(&rescue_observer) {
        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
            "******************************************");
        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
            "************ Failure starting core service");
        pend_start_services_callback_failure(failure);
        return;
    }

    // SystemServer.java's InstallSystemProviders slot unconditionally starts this original
    // Lifecycle before the WAL reset/DropBox sequence. The same system Context crosses its
    // actual constructor API; false Framework readiness does not skip registration/onStart.
    let device_config_lifecycle = match native_device_config_init_lifecycle::Lifecycle::new(
        system_context_sdk.clone()) {
        Ok(owner) => Arc::new(DeviceConfigLifecycleSystemService { owner }),
        Err(failure) => {
            native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
                "******************************************");
            native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
                "************ Failure starting core service");
            pend_start_services_callback_failure(failure);
            return;
        }
    };
    if let Err(error) = system_service_manager.start_service(device_config_lifecycle) {
        // The manager retains the registered instance if onStart throws, as in AOSP.
        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
            "******************************************");
        native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM, "System",
            "************ Failure starting core service");
        pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
        return;
    }

    // Original SQLiteCompatibilityWalFlags.reset after Config Lifecycle, before DropBox.
    // This changes only the original process fields; it performs no I/O or DB reconfiguration.
    native_framework::native_sqlite_runtime::compatibility_wal_reset();

    // Role's legacy Settings reads use the system Context's one D05 ContentResolver. The
    // resolver is constructed only after SettingsProvider publication, and every read traverses
    // AMS acquisition/publication.

    activity_manager_lifecycle.attach_ready_inputs(
        native_battery_stats_device_idle::BatteryStatsSystemServicesReadyDependencies {
            context: system_activity_thread.application_context(),
            settings: settings_consumers.battery_stats(),
            device_config: system_device_config.clone(),
            content_service: Arc::clone(&system_content_service),
            target_sdk: system_context_target_sdk,
            activity_thread: Arc::clone(&system_activity_thread),
            uncaught_failure: |message| native_framework::native_activity_thread_runtime::terminate_after_native_callback_failure(
                "BatteryStatsService", message),
        }).unwrap_or_else(|error| fatal(format_args!("AMS BatteryStats Settings attachment failed: {error}")));

    // BCS was started in startCoreServices. Attach the same real resolver/ContentService now;
    // its owner still performs LocalServices queries, trustlist initialization, and Settings
    // register-before-read only when SystemServiceManager delivers the original phase 500.
    binder_calls_stats
        .attach_system_services_ready_inputs(
            settings_consumers.binder_calls_stats(),
            Arc::clone(&system_content_service),
            system_context_target_sdk,
        )
        .unwrap_or_else(|error| {
            fatal(format_args!("BinderCallsStats Settings attachment failed: {error}"))
        });

    // Original SystemServer installs Providers before DropBox, and DropBox before Storage.
    // Entry-added delivery uses this same system Context/AMS. Read-side permission/AppOps
    // remain unattached and are not replaced by permissive access.
    fn dropbox_uncaught_failure(message: &str) -> ! {
        native_framework::native_activity_thread_runtime::terminate_after_native_callback_failure("DropBox", message)
    }
    let dropbox = dropbox::NativeDropBoxManagerService::new(dropbox::DropBoxDependencies {
        directory: PathBuf::from("/data/system/dropbox"),
        low_ram_device,
        settings: settings_consumers.dropbox(),
        access: None,
        broadcasts: Some(Arc::clone(&system_activity_thread)),
        foreground: foreground_thread.handler().create_handler(false, false),
        uncaught_failure: dropbox_uncaught_failure,
    });
    if !system_service_manager.start_service(Arc::new(
        dropbox::NativeDropBoxLifecycle::new(
            Arc::clone(&dropbox),
            dropbox::NativeDropBoxLifecycleDependencies {
                activity_thread: Arc::clone(&system_activity_thread),
                content_service: Arc::clone(&system_content_service),
                main_handler: runtime.main_handler().create_handler(false, false),
                target_sdk: system_context_target_sdk,
                uncaught_failure: dropbox_uncaught_failure,
            },
        ),
    )).unwrap_or_else(|error| fatal(format_args!("starting DropBox lifecycle failed: {error}"))) {
        fatal("DropBox lifecycle was already registered");
    }
    let ams_dropbox: Arc<dyn SystemServerWtfDropBox> = dropbox;
    activity_manager_components.attach_strictmode_dropbox(ams_dropbox.clone())
        .unwrap_or_else(|error| fatal(format_args!("AMS StrictMode DropBox attachment failed: {error}")));
    ams_wtf.attach_published_dropbox(ams_dropbox)
        .unwrap_or_else(|error| fatal(format_args!("AMS DropBox WTF attachment failed: {error}")));

    // RoleService is the Permission-module owner. Its controller route is the already-created
    // AMS ActiveServices authority, its per-user work uses android.bg, and its listeners use the
    // existing Permission ForegroundThread. No Role state or callback is hosted in Integration.
    let role_controller_route = Arc::new(
        NativeRoleControllerActiveServicesRoute::new(
            system_activity_thread.clone(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "RoleController ActiveServices route failed: {error}"
            ))
        }),
    );
    let role = match NativeRoleSystemServerComposition::compose_for_system_server(
        NativeRoleSystemServerDependencies {
            activity_manager_permissions: activity_manager_runtime.permission_authority(),
            appops: appops.role.clone(),
            packages: package_owner.snapshot_authority(),
            users: native_user.snapshot_authority(),
            service_pid,
            legacy_secure_settings: Arc::new(RoleLegacySecureSettingsBridge {
                client: settings_consumers.role_legacy_secure_settings(),
            }),
            legacy_packages: Arc::new(RoleLegacyPackageBridge {
                package: package_owner.role_legacy_package_adapter(),
            }),
            legacy_resources: Arc::new(RoleLegacyResourcesBridge {
                resources: role_legacy_resources,
            }),
            role_controller_route: role_controller_route.clone(),
            activity_manager_background_handler: activity_manager_runtime.background_handler(),
            system_server_main_handler: runtime.main_handler(),
        },
    ) {
        Ok(role) => role,
        Err(error) => {
            pend_start_services_callback_failure(error.into_callback_failure());
            return;
        }
    };
    let role_constructor_hooks = role
        .constructor_hooks()
        .unwrap_or_else(|error| fatal(format_args!("Role constructor hooks failed: {error}")));
    let role_local_manager = role_constructor_hooks.local_manager();
    let mut role_user_filter = IntentFilter::default();
    role_user_filter.add_action(ACTION_USER_REMOVED);
    let (role_user_receiver, role_user_sticky) = system_activity_thread
        .register_receiver(
            Some(Box::new(RoleUserRemovedReceiver {
                role: role_constructor_hooks.user_lifecycle(),
            })),
            ReceiverRegistrationSpec {
                filter: role_user_filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Role USER_REMOVED receiver registration failed: {error}"
            ))
        });
    if role_user_sticky.is_some() {
        fatal("Role USER_REMOVED registration unexpectedly returned a sticky broadcast");
    }
    let role_user_receiver = role_user_receiver
        .unwrap_or_else(|| fatal("Role USER_REMOVED registration omitted its receiver handle"));
    role.constructor_complete()
        .unwrap_or_else(|error| fatal(format_args!("Role constructor completion failed: {error}")));
    let role_binder = role
        .unpublished_binder()
        .unwrap_or_else(|error| fatal(format_args!("Role Binder release failed: {error}")));
    native_framework::native_framework_service_manager::add_service(ROLE_SERVICE_NAME, role_binder.as_binder())
        .unwrap_or_else(|error| fatal(format_args!("publishing role failed: {error}")));
    role.publication_complete()
        .unwrap_or_else(|error| fatal(format_args!("Role publication failed: {error}")));
    let role_package_lifecycle = role.on_start_package_lifecycle().unwrap_or_else(|error| {
        fatal(format_args!(
            "Role Package lifecycle release failed: {error}"
        ))
    });
    let mut role_package_filter = IntentFilter {
        priority: 1_000,
        ..IntentFilter::default()
    };
    role_package_filter.add_action("android.intent.action.PACKAGE_ADDED");
    role_package_filter.add_action("android.intent.action.PACKAGE_CHANGED");
    role_package_filter.add_action("android.intent.action.PACKAGE_REMOVED");
    role_package_filter.add_data_scheme("package");
    let (role_package_receiver, role_package_sticky) = system_activity_thread
        .register_receiver(
            Some(Box::new(RolePackageReceiver {
                role: role_package_lifecycle,
            })),
            ReceiverRegistrationSpec {
                filter: role_package_filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Role Package receiver registration failed: {error}"
            ))
        });
    if role_package_sticky.is_some() {
        fatal("Role Package registration unexpectedly returned a sticky broadcast");
    }
    let role_package_receiver = role_package_receiver
        .unwrap_or_else(|| fatal("Role Package registration omitted its receiver handle"));
    role.package_lifecycle_complete().unwrap_or_else(|error| {
        fatal(format_args!(
            "Role Package lifecycle completion failed: {error}"
        ))
    });

    // AOSP SystemServer: DropBox -> Role -> VibratorManager -> DynamicSystem -> conditional
    // ConsumerIr -> ResourceEconomy -> Alarm -> Input -> DeviceState/CameraProxy -> phase 200/WMS.
    // Missing normal owners cannot be skipped because a later phase happens to run. This
    // unfinished-path diagnostic is not an implementation or a readiness condition.
    // UiMode's phase-500 changed-configuration path also needs the real WMS in core
    // recovery. Keep unrelated diagnostic omissions, not a second/local WMS substitute.
    let window_setup = {
        let context = system_activity_thread.application_context();
        let disable_camera_service = native_framework::native_system_properties::get_boolean(
            "config.disable_cameraservice", false)
            .unwrap_or_else(|error| fatal(format_args!("Camera disable property failed: {error}")));
        if !core_diagnostic {
            system_service_manager.start_service(Arc::new(unsafe {
                crate::vibrator_controller::service::lifecycle::Lifecycle::new(
                    Arc::clone(&system_activity_thread), settings_consumers.power().integers())
            })).unwrap_or_else(|error| fatal(format_args!("VibratorManager start failed: {error}")));
            let dynamic_system = crate::dynamic_system_service::DynamicSystemService::new_binder(context.clone())
                .unwrap_or_else(|error| fatal(format_args!("DynamicSystem construction failed: {error}")));
            native_framework::native_framework_service_manager::add_service("dynamic_system", dynamic_system)
                .unwrap_or_else(|error| fatal(format_args!("DynamicSystem publication failed: {error}")));
        }
        let packages = context.package_manager()
            .unwrap_or_else(|error| fatal(format_args!("ConsumerIr feature PackageManager failed: {error}")))
            .unwrap_or_else(|| fatal("ConsumerIr feature PackageManager is null"));
        let is_watch = packages.has_system_feature(Some("android.hardware.type.watch"), 0)
            .unwrap_or_else(|error| fatal(format_args!("Watch feature query failed: {error}")));
        let enable_vr_service = packages.has_system_feature(
            Some("android.hardware.vr.high_performance"), 0)
            .unwrap_or_else(|error| fatal(format_args!("VR feature query failed: {error}")));
        if !core_diagnostic && packages.has_system_feature(Some("android.hardware.consumerir"), 0)
            .unwrap_or_else(|error| fatal(format_args!("ConsumerIr feature query failed: {error}"))) {
            let consumer_ir = crate::consumer_ir_service::ConsumerIrService::construct(context.clone())
                .unwrap_or_else(|error| fatal(format_args!("ConsumerIr construction failed: {error}")));
            native_framework::native_framework_service_manager::add_service("consumer_ir", consumer_ir.binder())
                .unwrap_or_else(|error| fatal(format_args!("ConsumerIr publication failed: {error}")));
        }
        (context, disable_camera_service, is_watch, enable_vr_service)
    };
    // Both entries need the original ResourceEconomy -> Alarm -> Input order. Alarm is a
    // real StatsCompanion phase-600 dependency, not a diagnostic cancellation substitute.
    let economy = native_tare_service::InternalResourceService::construct(
            system_activity_thread.application_context(),
            native_tare_service::TarePhaseSources {
                device_config: system_device_config.clone(),
                settings: settings_consumers.tare(),
                content_service: Arc::clone(&system_content_service),
                target_sdk: system_context_target_sdk,
            })
            .unwrap_or_else(|error| fatal(format_args!("ResourceEconomy construction failed: {error}")));
        system_service_manager.start_service(economy)
            .unwrap_or_else(|error| fatal(format_args!("ResourceEconomy start failed: {error}")));
        // Original SystemServer starts Alarm immediately after ResourceEconomy. The owner itself
        // performs the ordered receiver/AlarmThread/LocalService/Binder onStart; its phase-500
        // dependencies are not preconditions of this original construction edge.
        let alarm = native_alarm::compose_native_alarm(
            native_alarm::NativeAlarmDependencies {
                permissions: Arc::new(AlarmPermissionBridge::new(
                    system_activity_thread.application_context(), appops.alarm.clone(),
                    permission.appops_management_projection(),
                    Arc::clone(&activity_manager_processes),
                )),
                framework: Arc::clone(&system_activity_thread),
            },
            native_alarm::AlarmConstants::default(),
        ).unwrap_or_else(|error| fatal(format_args!("AlarmManager construction failed: {error}")));
        alarm.owner.attach_operational_dependencies(native_alarm::NativeAlarmOperationalDependencies {
            activity: Arc::new(alarm_integration::AlarmWakeupBridge::new(&activity_manager_internal)),
        }).unwrap_or_else(|error| fatal(format_args!("Alarm wakeup effects attachment failed: {error}")));
        alarm.owner.attach_handler_effects(Arc::new(AlarmNextClockBridge::new(
            system_activity_thread.application_context(), Arc::clone(&system_activity_thread),
            settings_consumers.alarm_clock(),
        ))).unwrap_or_else(|error| fatal(format_args!("Alarm Handler effects failed: {error}")));
        if !system_service_manager.start_service(Arc::new(AlarmLifecycleSystemService {
            composition: alarm,
            device_config: system_device_config.clone(),
        })).unwrap_or_else(|error| fatal(format_args!("AlarmManager onStart failed: {error}"))) {
            fatal("AlarmManager lifecycle was already registered");
        }
    // API-34 constructs Input after Alarm and before DeviceState. Core diagnosis also needs
    // this real constructor-end LocalService for Dream's pulse gesture call. Publication
    // and Input.start remain below, after WMS.main; Alarm's later phase is independent.
    // NativeInit still queries the original DisplayThread queue and ActivityThread settings.
    let input_core_settings = Arc::clone(&system_activity_thread);
    let wms_device_config = system_device_config.clone();
    let input_device_config = system_device_config.clone();
    let input_manager = native_input_configuration::InputManagerService::construct(
        system_activity_thread.application_context(),
        display_thread.queue(),
        Arc::new(move || input_core_settings.get_int_core_setting(
            "long_press_timeout", 400)),
        move || match input_device_config
            .read_property("input_native_boot", "velocitytracker_strategy")
            .map_err(|error| error.to_string())? {
            NativeDeviceConfigValue::Present(value) => Ok(value),
            NativeDeviceConfigValue::Absent => Ok(None),
        },
    ).unwrap_or_else(|error| fatal(format_args!("InputManager construction failed: {error}")));
    let watch_feature = Some(window_setup.2);
    let window_manager = {
        let (context, disable_camera_service, is_watch, enable_vr_service) = window_setup;
        // API-34 starts DeviceState as a SystemService immediately after Input construction.
        // Its own onStart publishes Binder and LocalService before app/folded resources and
        // ATMS task/screen listeners. It does not wait for WMS or Input.start.
        let device_state = crate::device_state_service::DeviceStateManagerService::construct(
            system_activity_thread.application_context(),
            Arc::clone(&system_activity_thread),
            Arc::clone(&activity_task_manager),
        ).unwrap_or_else(|error| fatal(format_args!("DeviceState construction failed: {error}")));
        if !system_service_manager.start_service(device_state)
            .unwrap_or_else(|error| fatal(format_args!("DeviceState onStart failed: {error}"))) {
            fatal("DeviceState lifecycle was already registered");
        }
        if !core_diagnostic && !disable_camera_service {
            let camera = crate::camera_proxy_service::CameraServiceProxy::construct(
                system_activity_thread.application_context(), Arc::clone(&system_activity_thread))
                .unwrap_or_else(|error| fatal(format_args!("CameraServiceProxy construction failed: {error}")));
            if !system_service_manager.start_service(camera)
                .unwrap_or_else(|error| fatal(format_args!("CameraServiceProxy onStart failed: {error}"))) {
                fatal("CameraServiceProxy lifecycle was already registered");
            }
        }
        // WMS.main is entered only after the phase-200 SensorService startup Future has
        // completed. Both entries keep this phase at its original SystemServer slot.
        if let Err(error) = system_service_manager.start_boot_phase(&mut startup_trace.timing, native_system_service::PHASE_WAIT_FOR_SENSOR_SERVICE) {
            pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
            return;
        }
        let show_boot_messages = !first_boot;
        // Java evaluates every WMS.main argument before active use of that class.
        // Retain this Policy object for the eventual DisplayThread constructor;
        // its init/registrations happen later at WMS.onInitReady on UiThread.
        let policy = Arc::new(native_phone_window_manager::PhoneWindowManager::construct());
        let atm_argument = Arc::clone(&activity_task_manager);
        let input_manager_for_publication = Arc::clone(&input_manager);
        let wms_main_prefix = crate::window_manager::begin_main(
            context, Arc::clone(&input_manager), show_boot_messages, policy, atm_argument)
            .unwrap_or_else(|error| fatal(format_args!("WMS.main provider construction failed: {error}")));
        let window_manager = wms_main_prefix.construct_unpublished_on_display_thread(
            Arc::clone(&system_activity_thread), wms_device_config,
            settings_consumers.integers(),
        ).unwrap_or_else(|error| fatal(format_args!("WMS.main DisplayThread constructor failed: {error}")))
            .unwrap_or_else(|| fatal("WMS.main DisplayThread runWithScissors returned null"));
        // WMS.main returned the exact instance constructed on DisplayThread. SystemServer owns
        // both original ServiceManager publications before AMS.setWindowManager enters ATMS.
        native_framework::native_framework_service_manager::add_service_with_options(
            "window", window_manager.binder_handle(), false,
            native_framework::native_framework_service_manager::DUMP_FLAG_PRIORITY_CRITICAL
                | native_framework::native_framework_service_manager::DUMP_FLAG_PROTO,
        ).unwrap_or_else(|error| fatal(format_args!("publishing window failed: {error}")));
        native_framework::native_framework_service_manager::add_service_with_options(
            "input", input_manager_for_publication.binder_handle(), false,
            native_framework::native_framework_service_manager::DUMP_FLAG_PRIORITY_CRITICAL,
        ).unwrap_or_else(|error| fatal(format_args!("publishing input failed: {error}")));
        if let Err(error) = activity_manager_runtime.set_window_manager(
            &activity_manager_processes.processes(), Arc::clone(&window_manager),
            |same_wms, display| same_wms.get_base_display_size_for_ams(display),
            |same_wms| activity_task_manager.set_window_manager(same_wms),
        ) {
            let failure = match error.downcast::<
                native_framework::native_handler_runtime::CallbackFailure>() {
                Ok(failure) => *failure,
                Err(error) => native_framework::native_handler_runtime::CallbackFailure::from_boxed(error),
            };
            pend_start_services_callback_failure(failure);
            return;
        }
        window_manager.on_init_ready(&settings_consumers.integers())
            .unwrap_or_else(|error| fatal(format_args!("WMS.onInitReady failed: {error}")));
        // The original SystemServer submits these two independent tasks to its one boot-only
        // executor after onInitReady. Their mature C++ owners publish the original AIDL/HIDL
        // SensorManager interfaces and scheduling-policy service, without a JavaVM or sidecar.
        let _sensor_manager_start = SystemServerInitThreadPool::submit(
            "StartISensorManagerService", || {
                unsafe {
                    native_sensorservice_hidl_start();
                    native_sensorservice_aidl_start();
                }
                Ok(())
            },
        ).unwrap_or_else(|error| fatal(format_args!("SensorManager init task failed: {error}")));
        let _hidl_services_start = SystemServerInitThreadPool::submit(
            "StartHidlServices", || {
                unsafe { native_system_server_start_hidl_services(); }
                Ok(())
            },
        ).unwrap_or_else(|error| fatal(format_args!("HIDL init task failed: {error}")));
        if !is_watch && enable_vr_service {
            fatal("Normal SystemServer VrManagerService feature branch is unfinished");
        }
        input_manager_for_publication.set_window_manager_callbacks(
            window_manager.input_manager_callback())
            .unwrap_or_else(|error| fatal(format_args!("Input.setWindowManagerCallbacks failed: {error}")));
        input_manager_for_publication.start()
            .unwrap_or_else(|error| fatal(format_args!("Input.start failed: {error}")));
        display_manager.window_manager_and_input_ready()
            .unwrap_or_else(|error| fatal(format_args!("DMS.windowManagerAndInputReady failed: {error}")));
        // Bluetooth's real feature branch and the later startOtherServices suffix are required
        // for normal boot. Preserve the gate until those owners are paired with this entry.
        if !core_diagnostic {
            fatal("Normal SystemServer startOtherServices is unfinished after DMS ready");
        }
        // Dormant normal slot: the earlier normal-startup prefix and existing
        // gate remain unpaired. This does not authorize changing that gate.
        if !core_diagnostic {
            native_framework::native_trace_client::trace_begin(1 << 19, Some("IpConnectivityMetrics"));
            if let Err(error) = system_service_manager.start_service_factory(
                crate::ip_connectivity_metrics::IpConnectivityMetrics::CLASS_NAME,
                || crate::ip_connectivity_metrics::IpConnectivityMetrics::new(
                    system_activity_thread.application_context())) {
                native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                    "System", "******************************************");
                native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                    "System", "************ Failure starting core service");
                let error = error.into_init_task_error();
                pend_start_services_failure(error.exception().clone_failure());
                return;
            }
            native_framework::native_trace_client::trace_end(1 << 19);
        }
        window_manager
    };
    // Original detectSafeMode/airplane-mode slot, after the core-service try and before
    // UI-service construction. WMS/Input now exist in both startup paths; keep
    // their actual result for the later Display/SSM calls in the original order.
    let safe_mode = {
        let safe_mode = match window_manager.detect_safe_mode(&settings_consumers.integers()) {
            Ok(mode) => mode,
            Err(error) => {
                let failure = match error.downcast::<CallbackFailure>() {
                    Ok(failure) => *failure,
                    Err(error) => CallbackFailure::from_boxed(error),
                };
                pend_start_services_callback_failure(failure);
                return;
            }
        };
        let airplane_mode = if safe_mode {
            Some(1)
        } else {
            match system_activity_thread.application_context().context_boolean_classified(
                system_server_resource_ids::CONFIG_AUTORESETAIRPLANEMODE) {
                Ok(true) => Some(0),
                Ok(false) => None,
                Err(error) => {
                    pend_start_services_callback_failure(error.into_callback_failure());
                    return;
                }
            }
        };
        if let Some(value) = airplane_mode {
            // Settings.Global.putInt's boolean result is intentionally ignored, as in AOSP.
            if let Err(failure) = settings_consumers.integers()
                .global_put_int("airplane_mode_on", value) {
                pend_start_services_callback_failure(failure);
                return;
            }
        }
        safe_mode
    };
    // Original UI-services interval: the same SystemServer Context constructs one IMMS
    // Lifecycle and SSM publishes/registers it before MakeDisplayReady. Phase550 is later
    // delivered by the original SSM list, not invoked manually from this construction site.
    if !content_factory_test {
        native_framework::native_trace_client::trace_begin(1 << 19,
            Some("StartInputMethodManagerLifecycle"));
        let context = system_activity_thread.application_context();
        let class = match context.context_string_classified(
            system_server_resource_ids::CONFIG_DEVICESPECIFICINPUTMETHODMANAGERSERVICE) {
            Ok(class) => class,
            Err(mut error) => {
                let failure = match error.original.take() {
                    Some(original) => native_framework::native_binder_death::failure::status_to_callback_failure(
                        binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
                    None => CallbackFailure::new(error),
                };
                pend_start_services_callback_failure(failure);
                return;
            },
        };
        if !class.is_empty() {
            pend_start_services_callback_failure(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                format!("Original custom IMMS Lifecycle {class} startup is not yet paired"))));
            return;
        }
        let lifecycle = match crate::input_method::Lifecycle::new(context, &system_device_config,
            Arc::clone(&system_activity_thread)) {
            Ok(lifecycle) => lifecycle,
            Err(failure) => { pend_start_services_callback_failure(failure); return; },
        };
        if let Err(error) = system_service_manager.start_service(lifecycle) {
            let error = error.into_init_task_error();
            pend_start_services_failure(error.exception().clone_failure());
            return;
        }
        native_framework::native_trace_client::trace_end(1 << 19);
    }

    // The non-low-level-factory UI group starts Accessibility after IMMS, before displayReady.
    if !content_factory_test {
        native_framework::native_trace_client::trace_begin(1 << 19,
            Some("StartAccessibilityManagerService"));
        let accessibility = native_accessibility_service::Lifecycle::new(
            native_accessibility_service::Dependencies {
                context: system_activity_thread.application_context(),
                thread: system_activity_thread.clone(),
                main: system_activity_thread.main_thread_handler(),
                resolver: system_content_resolver.clone(),
                content: system_content_service.clone(),
                settings: settings_consumers.integers(),
                users: native_user.authority(),
                permissions: activity_manager_runtime.permission_authority(),
                target_sdk: system_context_target_sdk,
            });
        let result = accessibility.and_then(|lifecycle| system_service_manager.start_service(lifecycle)
            .map_err(|error| match error.original_failure() {
                Some(original) => original.clone(),
                None => CallbackFailure::new(error),
            }));
        if let Err(original) = result {
            if let Err(error) = ready_tail_integration::report_caught_failure(
                "starting Accessibility Manager", Box::new(original)) {
                pend_start_services_failure(error.exception().clone_failure());
                return;
            }
        }
        native_framework::native_trace_client::trace_end(1 << 19);
    }

    // Original MakeDisplayReady precedes Storage and UiMode construction. Its failure is
    // reported at SystemServer's Throwable boundary, not turned into display readiness.
    if let Err(error) = window_manager.display_ready(&settings_consumers.integers()) {
        if let Err(report_failure) = ready_tail_integration::report_caught_failure(
            "making display ready", error,
        ) {
            // A reporting failure escapes this catch to SystemServer.run's original outer
            // StartServices catch. Preserve its owned failure; do not stringify and continue.
            pend_start_services_failure(report_failure.exception().clone_failure());
            return;
        }
    }

    // Pair AMS's one ActiveServices route with Storage's one concrete reset transport before
    // Storage starts its IVold producer.  The host retains only the two opaque receipts needed to
    // prove that both owners still refer to this exact attachment.
    let external_storage_service_route =
        activity_manager_components.external_storage_service_route();
    let external_storage_reset_projection = external_storage_service_route
        .take_reset_projection()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager ExternalStorageService reset projection failed: {error}"
            ))
        });
    let external_storage_reset_transport = NativeExternalStorageSessionResetBinder::attach(
        external_storage_reset_projection.connection_closer(),
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "Storage ExternalStorageService reset transport failed: {error}"
        ))
    });
    let storage_reset_attachment = external_storage_reset_transport.receipt;
    let activity_manager_reset_attachment = external_storage_reset_projection
        .attach_connection_sink(
            external_storage_reset_transport.connection_sink.clone(),
            storage_reset_attachment,
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager ExternalStorageService reset attachment failed: {error}"
            ))
        });
    let external_storage_ams_bridge = Arc::new(ExternalStorageResetFailureKillerBridge {
        route: Arc::clone(&external_storage_service_route),
        activity_manager_attachment: activity_manager_reset_attachment,
        storage_attachment: storage_reset_attachment,
    });
    let external_storage_reset_failure_killer: Arc<dyn ExternalStorageServiceResetFailureKiller> =
        external_storage_ams_bridge.clone();
    let app_data_isolation_enabled =
        rustutils::system_properties::read_bool("persist.zygote.app_data_isolation", true)
            .unwrap_or_else(|error| {
                fatal(format_args!(
                    "reading persist.zygote.app_data_isolation failed: {error}"
                ))
            });
    let vold_app_data_isolation_enabled = rustutils::system_properties::read_bool(
        "persist.sys.vold_app_data_isolation_enabled",
        false,
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "reading persist.sys.vold_app_data_isolation_enabled failed: {error}"
        ))
    });
    let storage_start = StorageManagerProductionComposition::start_with_dependencies(
        ProcessStorageConfig {
            app_data_isolation_enabled,
            vold_app_data_isolation_enabled,
            app_data_isolation_allowlist: system_config.app_data_isolation_allowlist().clone(),
        },
        StorageManagerProductionDependencies {
            context: system_activity_thread.application_context(),
            main_executor: system_activity_thread.main_executor(),
            uncaught_failure: |message| native_framework::native_activity_thread_runtime::terminate_after_native_callback_failure("StorageManagerService", message),
            external_storage_binding: external_storage_ams_bridge,
            external_storage_packages: package_owner
                .external_storage_service_package_facts_source()
                .unwrap_or_else(|error| {
                    fatal(format_args!("Storage Package source failed: {error}"))
                }),
            background_handler: activity_manager_runtime.background_handler(),
            foreground_handler: foreground_thread.handler(),
            internal_broadcasts: Arc::new(storage_broadcast_integration::StorageBroadcastBridge(
                Arc::clone(&system_activity_thread),
            )),
            external_storage_session_reset: external_storage_reset_transport,
            reset_failure_killer: Arc::clone(&external_storage_reset_failure_killer),
        },
    )
    .unwrap_or_else(|error| fatal(format_args!("Storage composition failed: {error}")));
    let storage_manager = storage_start.composition;
    let storage_lifecycle = storage_manager.lifecycle(
        package_owner.system_provider_metadata_source().unwrap_or_else(|error| {
            fatal(format_args!("Storage Package provider source failed: {error}"))
        }),
        package_owner.snapshot_authority().storage_local_queries(),
        crate::storage_package_monitor_adapter::package_monitor_factory(
            Arc::clone(&system_activity_thread)),
    );
    storage_lifecycle
        .attach_screen_observer_source(Arc::new(StorageActivityTaskManagerScreenObserverSource {
            authority: Arc::clone(&activity_task_manager),
        }))
        .unwrap_or_else(|error| fatal(format_args!("Storage ActivityTaskManager observer attachment failed: {error}")));
    if !system_service_manager.start_service(storage_lifecycle.clone())
        .unwrap_or_else(|error| fatal(format_args!("starting Storage lifecycle failed: {error}"))) {
        fatal("Storage lifecycle was already registered");
    }
    // StorageManagerInternal is now published. AppOps' synchronous mode-change notification
    // must reach it even before DevicePolicy's later reset/management bundle is attached.
    appops.management.attach_storage(Arc::new(AppOpsStorageObserverBridge {
        storage: storage_manager.mutation_endpoint(),
        processes: activity_manager_processes.clone(),
    })).unwrap_or_else(|error| fatal(format_args!(
        "AppOps Storage observer attachment failed: {error}"
    )));
    // AOSP starts StorageStatsService.Lifecycle immediately after StorageManagerService, before
    // LockSettings. Registration precedes onStart; only onStart constructs its Binder,
    // Installer, IoThread H and asynchronous CacheQuota work. A caught startup failure is
    // reported by SystemServer, not promoted to readiness or replaced with another owner.
    let storage_stats_lifecycle = Arc::new(StorageStatsLifecycleSystemService {
        dependencies: Mutex::new(Some(StorageStatsDependencies {
            context: system_activity_thread.application_context(),
            activity_thread: Arc::clone(&system_activity_thread),
            device_config: Arc::new(system_device_config.clone()),
            settings: settings_consumers.storage_stats(),
            defer_cache_quota_calculations: core_diagnostic,
        })),
        service: Mutex::new(None),
    });
    if let Err(error) = system_service_manager.start_service(storage_stats_lifecycle) {
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemServer",
            "***********************************************");
        native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "SystemServer",
            "BOOT FAILURE starting StorageStatsService", Some(&error.to_string()));
    }
    // AOSP starts UiModeManagerService after StorageStats, before Locale/Grammar and
    // AppHibernation. The original onStart owns its Settings observer, resources, feature
    // queries, async initial configuration and Binder/LocalServices publication.
    if !system_service_manager.start_service(Arc::new(UiModeLifecycle::new(
        system_activity_thread.application_context(),
        settings_consumers.integers().ui_mode_settings(),
        system_activity_thread.main_thread_handler(),
        Arc::clone(&system_activity_thread),
    ))).unwrap_or_else(|error| fatal(format_args!("UiModeManagerService onStart failed: {error}"))) {
        fatal("UiModeManagerService lifecycle was already registered");
    }
    // The diagnostic still skips unrelated Locale/Grammar construction and retains AOSP's
    // AppHibernation-before-LockSettings slot. Its constructor observes the already-published
    // UsageStats LocalService, Context-cached StorageStats manager and same Package/User/AMS
    // authorities; SystemServiceManager then publishes the Binder through onStart.
    let app_hibernation_user: UserSnapshotAuthority = native_user.snapshot_authority();
    let system_user_has_profile: SystemUserProfileSource = Arc::new(move ||
        app_hibernation_user.system_user_has_profile());
    let app_hibernation = AppHibernationService::new(
        system_activity_thread.application_context(), system_activity_thread.as_ref(),
        package_owner.snapshot_authority(), system_user_has_profile,
        Arc::new(AppHibernationActivityManagerBridge {
            queue: activity_manager_components.broadcasts(),
        }),
    ).unwrap_or_else(|error| fatal(format_args!(
        "AppHibernation construction failed: {error}")));
    system_service_manager.start_service(Arc::new(AppHibernationLifecycleSystemService {
        owner: app_hibernation,
        device_config: system_device_config.clone(),
        main_executor: system_activity_thread.main_executor(),
    })).unwrap_or_else(|error| fatal(format_args!(
        "AppHibernation onStart failed: {error}")));
    // AOSP starts LockSettings after Storage and before DeviceIdle. Use the same restored
    // Settings/Context; no synthetic USER_STARTING or readiness is introduced here.
    let lock_settings = unsafe {
        Arc::new(crate::locksettings_storage::LockSettingsLifecycle::new(
            Arc::clone(&system_activity_thread), settings_consumers.recoverable_key_store(),
            settings_consumers.lock_settings()))
    };
    system_service_manager.start_service(lock_settings.clone())
        .unwrap_or_else(|error| fatal(format_args!("LockSettings onStart failed: {error}")));
    // Original ServiceManager.getService/asInterface; retains the returned local interface,
    // not the Lifecycle's private owner reference. A missing service remains nullable.
    let lock_settings_binder = native_framework::native_locksettings_client::LockSettingsClient::get_service()
        .unwrap_or_else(|error| fatal(format_args!("LockSettings Binder lookup failed: {error:?}")));
    native_user.authority().attach_lock_settings_owner(
        Arc::new(native_user_service::NativeUserLockSettingsBridge))
        .unwrap_or_else(|error| fatal(format_args!("User LockPatternUtils attachment failed: {error}")));

    let device_idle_context = system_activity_thread.application_context();
    let device_idle_injector = Arc::new(NativeDeviceIdleInjector::new(&device_idle_context)
        .unwrap_or_else(|error| fatal(format_args!("DeviceIdle Injector construction failed: {error}"))));
    let device_idle_raw_handler = app_scheduling_thread.new_handler()
        .unwrap_or_else(|error| fatal(format_args!("DeviceIdle Handler construction failed: {error}")));
    let device_idle_handler = DeviceIdleHandlerBridge::new(device_idle_raw_handler.clone());
    // The tracker constructor creates its own Handler on this same Looper.
    let app_state_tracker = NativeAppStateTrackerDeviceIdleOwner::new(
        &device_idle_raw_handler, device_idle_context.clone(),
        Arc::clone(&system_activity_thread), settings_consumers.integers());
    // DeviceIdleController's constructor publishes this exact tracker, before the earlier
    // AMS Lifecycle receives phase 500 and ActiveServices registers its listener.  The
    // tracker starts observing AppOps only at DeviceIdleController's own phase 500.
    app_state_tracker.publish().unwrap_or_else(|error| {
        fatal(format_args!("publishing AppStateTracker failed: {error}"))
    });
    let power_device_idle = power.owner.local_service();
    let device_idle_activity = activity_manager_components.device_idle_projection();
    let phase_power = Arc::clone(&power_device_idle);
    let phase_atms = Arc::clone(&activity_task_manager);
    let phase_tracker = app_state_tracker.clone();
    let phase_tracker_lists = app_state_tracker.clone();
    let phase_appops = appops.app_state_tracker.clone();
    let unpublished_device_idle = compose_native_device_idle_verification_allowlist(
        NativeDeviceIdleVerificationAllowlistDependencies {
            clock: Arc::new(SystemElapsedRealtime),
            handler: device_idle_handler.clone(),
            package: Arc::new(DeviceIdlePackageBridge {
                package: package_owner.snapshot_authority(),
            }),
            system_config: Arc::new(DeviceIdleSystemConfigBridge {
                system_config: Arc::clone(&system_config),
            }),
            activity_manager: Arc::new(DeviceIdleActivityManagerBridge {
                authority: device_idle_activity.clone(),
            }),
            power: Arc::new(DeviceIdlePowerBridge {
                owner: power_device_idle,
            }),
            network_policy: device_idle_network_policy.clone(),
            battery_stats: Arc::new(DeviceIdleBatteryStatsBridge {
                owner: Arc::clone(&battery_stats_device_idle),
            }),
            app_standby: Arc::new(DeviceIdleAppStateBridge {
                owner: app_state_tracker,
            }),
            broadcasts: Arc::new(DeviceIdleBroadcastBridge {
                projection: activity_manager_components.device_idle_broadcast_projection(),
            }),
            diagnostics: Arc::new(SystemServerDeviceIdleDiagnostics),
        },
        NativeDeviceIdleVerificationAllowlistConfiguration {
            config_file: PathBuf::from("/data/system/deviceidle.xml"),
        },
        DeviceIdleSystemServicesConstruction {
            context: device_idle_context,
            injector: device_idle_injector,
            handler: device_idle_raw_handler,
            app_scheduling_executor: AppSchedulingModuleThread::get_executor()
                .unwrap_or_else(|error| fatal(format_args!("AppScheduling executor lookup failed: {error}")))
                .unwrap_or_else(|| fatal(format_args!("AppScheduling executor is null"))),
            app_scheduling_executor_handler: AppSchedulingModuleThread::get_handler()
                .unwrap_or_else(|error| fatal(format_args!("AppScheduling Handler lookup failed: {error}")))
                .unwrap_or_else(|| fatal(format_args!("AppScheduling Handler is null"))),
            resource_ids: DeviceIdleResourceIds::framework(),
            system_thread: Arc::clone(&system_activity_thread),
            device_config: system_device_config.clone(),
            tracker_system_services_ready: Arc::new(move ||
                phase_tracker.on_system_services_ready(&phase_appops)),
            // These are the same immutable-registry owners published earlier in this Host.
            // DeviceIdle retains the selected LocalService and controls lookup/call ordering;
            // these adapters contain neither alternate state nor an extra executor.
            set_activity_allowlists: Arc::new(move |_selected, all, except_idle|
                device_idle_activity.set_device_idle_allowlist(all, except_idle)
                    .map_err(|error| CallbackFailure::from_boxed(error.into()))),
            set_power_allowlist: Arc::new(move |_selected, all|
                phase_power.set_device_idle_whitelist(all).map_err(|error| match error {
                    native_power::PowerError::LocalService(failure)
                    | native_power::PowerError::Persistence(failure)
                    | native_power::PowerError::Construction(failure) => failure,
                    native_power::PowerError::Context(status) =>
                        native_framework::native_binder_death::failure::status_to_callback_failure(status),
                    error => CallbackFailure::new(error),
                })),
            pass_tracker_allowlists: Arc::new(move |except_idle, user, temporary|
                phase_tracker_lists.set_power_save_exemption_list_app_ids(
                    except_idle, user, temporary)
                    .map_err(|error| CallbackFailure::from_boxed(error.into()))),
            register_screen_observer: Arc::new(move |_selected, observer|
                phase_atms.register_screen_observer(Arc::new(DeviceIdleScreenObserverBridge(observer)))
                    .map_err(CallbackFailure::new)),
        },
    )
    .unwrap_or_else(|error| fatal(format_args!("DeviceIdle composition failed: {error}")));
    let device_idle = unpublished_device_idle.mark_published();
    let device_idle_local = device_idle.local_service();
    let activity_manager_device_idle = Arc::new(device_idle_local.clone());
    device_idle_handler
        .attach(device_idle.callbacks())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DeviceIdle Handler callback attachment failed: {error}"
            ))
        });
    network_policy_power_allowlist
        .attach(device_idle_local.clone())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "NetworkPolicy DeviceIdle snapshot attachment failed: {error}"
            ))
        });
    domain_device_idle_route
        .attach(device_idle_local)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DomainVerification DeviceIdle attachment failed: {error}"
            ))
        });
    match system_service_manager.start_service(Arc::new(DeviceIdleLifecycleSystemService {
        owner: device_idle,
    })) {
        Ok(true) => {}
        Ok(false) => fatal("DeviceIdle lifecycle was already registered"),
        Err(error) => {
            // Original startService has no local catch here; retain its failure through
            // SystemServer.run's outer catch instead of replacing it with a fatal string.
            pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
            return;
        }
    }
    let storage_session_controller = storage_start.storage_session_controller;
    // Original synchronous StorageManagerInternal queries under AMS's startProcessLocked.
    // Storage calls its live Package/AppOps references; no all-owner snapshot readiness gate.
    activity_manager_processes
        .attach_storage_source(storage_lifecycle)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager Storage process-start attachment failed: {error}"
            ))
        });
    package_owner
        .attach_free_storage_storage_source(Arc::new(NativePackageFreeStorageSource::new(
            storage_manager.snapshot_adapter(),
            Arc::clone(&storage_session_controller.free_cache),
        )))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package Storage free-storage attachment failed: {error}"
            ))
        });

    // Publish one complete Package generation mechanically into Storage, then attach the two
    // live owner sources needed by its existing vold/legacy-OBB lifecycle.  No observer or
    // integration cache is introduced; later Package/User lifecycle wiring will republish from
    // these same authorities.
    let package_storage_projection =
        package_process_storage_facts
            .snapshot()
            .unwrap_or_else(|error| {
                fatal(format_args!(
                    "Package process-storage snapshot failed: {error}"
                ))
            });
    let package_storage_generation = package_storage_projection.generation();
    let package_storage_facts = package_storage_projection
        .uids()
        .map(|uid_facts| {
            let packages = uid_facts
                .packages()
                .map(|package| {
                    let name = package.package_name().to_owned();
                    (
                        name.clone(),
                        native_storage_process::PackageProcessStorageFacts {
                            package_name: name,
                            uid: package.uid(),
                            installed: package.installed(),
                            instant_app: package.instant_app(),
                            signed_with_platform_key: package.signed_with_platform_key(),
                            no_app_data_storage: package.no_app_data_storage(),
                            volume_uuid: package.volume_uuid().map(str::to_owned),
                            ce_data_inode: package.ce_data_inode(),
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>();
            native_storage_process::UidProcessStorageFacts {
                uid: uid_facts.uid(),
                packages,
            }
        })
        .collect::<Vec<_>>();
    // The original Package projection has served its one boot-time handoff.
    drop(package_storage_projection);
    if !package_process_storage_facts
        .generation_is_current(package_storage_generation)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package process-storage revalidation failed: {error}"
            ))
        })
    {
        fatal("Package process-storage projection became stale before Storage publication");
    }
    storage_manager
        .mutation_endpoint()
        .replace_package_facts(package_storage_generation, package_storage_facts)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Storage Package facts publication failed: {error}"
            ))
        });
    let user_storage_reset_facts = native_user.storage_reset_facts_source();
    let user_storage_snapshot = user_storage_reset_facts
        .snapshot()
        .unwrap_or_else(|error| fatal(format_args!("User Storage reset snapshot failed: {error}")));
    if !user_storage_reset_facts
        .is_current(&user_storage_snapshot)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "User Storage reset snapshot revalidation failed: {error}"
            ))
        })
    {
        fatal("User Storage reset projection became stale before Storage publication");
    }
    storage_manager
        .mutation_endpoint()
        .replace_known_users(
            user_storage_snapshot
                .users
                .into_iter()
                .map(|user| user.user_id)
                .collect::<BTreeSet<_>>(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Storage known-user publication failed: {error}"
            ))
        });
    storage_manager
        .attach_user_storage_reset_facts_source(Arc::clone(&user_storage_reset_facts))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Storage User reset-facts attachment failed: {error}"
            ))
        });
    // The inverse edge is UserDataPreparer's original Storage/Environment/installd contract.
    // Use this same Storage composition; do not turn an unattached owner into an empty scan.
    native_user.attach_user_data_storage_production(native_user_service::NativeUserStorageProductionInputs {
        storage_keys: crate::storage_user_key_effects::compose_user_storage_key_effects(&storage_manager),
        storage_vold: storage_manager.user_storage_vold_producer(),
        completion: storage_manager.user_data_preparer_completion_producer(),
        environment: native_framework::AndroidUserStorageEnvironment::from_process_environment()
            .unwrap_or_else(|error| fatal(format_args!("UserDataPreparer Environment: {error}"))),
        // reconcileUsers never invokes the final prepare-failure RecoverySystem path. That
        // future operation remains explicit, not a success/no-op or a reason to expand Power now.
        recovery: None,
    }).unwrap_or_else(|error| fatal(format_args!("UserDataPreparer Storage attachment: {error}")));
    storage_manager
        .attach_package_legacy_obb_migration_source(package_legacy_obb_migration)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Storage Package legacy-OBB attachment failed: {error}"
            ))
        });
    let application_bind_package_facts: Arc<dyn ApplicationBindPackageFactsSource> =
        activity_manager_package.clone();
    activity_manager_components.users()
        .attach_key_state_source(Arc::new(ActivityManagerUserKeyStateBridge))
        .unwrap_or_else(|error| fatal(format_args!(
            "UserController StorageManager key-state attachment failed: {error}")));
    let application_storage_source: Arc<dyn ActivityManagerApplicationStorageSource> =
        Arc::new(ApplicationStorageBridge {
            packages: application_bind_package_facts,
            storage: storage_manager.snapshot_adapter(),
            keys: storage_manager.user_storage_vold_producer(),
        });
    activity_manager_components
        .attach_application_storage_source(Arc::clone(&application_storage_source))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager Package/Storage join attachment failed: {error}"
            ))
        });

    package_owner
        .attach_free_storage_settings_source(Arc::new(PackageFreeStorageSettingsBridge {
            client: settings_consumers.system_server_settings(),
        }))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package Settings free-storage attachment failed: {error}"
            ))
        });
    let package_installer_install_volume_storage =
        Arc::new(NativePackageInstallerInstallVolumeStorageSource::new(
            NativePackageInstallerInstallVolumeStorageDependencies {
                storage: storage_manager.snapshot_adapter(),
                app_ops_storage_stats: appops.storage_stats.clone(),
                permissions: permission.settings_provider_permission_projection(),
                cache_reserve_device_config: NativeStorageCacheReserveDeviceConfigProjection::new(
                    system_device_config_client.clone(),
                ),
                low_full_reserve_settings: Arc::new(StorageLowFullReserveSettingsBridge {
                    client: settings_consumers.storage_low_full_reserve(),
                }),
                installer: Arc::clone(&installer),
                user_storage_reset_facts: Arc::clone(&user_storage_reset_facts),
                package_process_storage_facts: Arc::clone(&package_process_storage_facts),
            },
        ));
    let package_installer_stage_allocator = Arc::new(NativePackageInstallerStageAllocator::new(
        Arc::clone(&package_installer_install_volume_storage),
        package_owner
            .free_storage_authority()
            .unwrap_or_else(|error| {
                fatal(format_args!(
                    "Package free-storage authority handoff failed: {error}"
                ))
            }),
    ));
    let package_installer_stage_authority = PackageInstallerStageAuthority::new_live_production(
        storage_manager.snapshot_adapter(),
        package_installer_stage_allocator,
        Arc::clone(&incremental_stage_cleanup),
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "Storage PackageInstaller stage authority construction failed: {error}"
        ))
    });
    package_installer
        .attach_storage_for_boot_restore(Arc::new(package_installer_stage_authority.clone()))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PackageInstaller Storage stage attachment failed: {error}"
            ))
        });

    // Assemble the fixed five already-real owner endpoints once, then let AMS revalidate the
    // live Package receipt at the final PermissionController bind boundary.

    let role_permission_controller_binder = role
        .permission_controller_private_binder()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Role PermissionController Binder handoff failed: {error}"
            ))
        });
    let appops_permission_controller_binder = appops
        .take_permission_controller_binder(package_owner.snapshot_authority())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "AppOps PermissionController Binder handoff failed: {error}"
            ))
        });
    let permission_controller_binders = ActivityManagerPermissionControllerBindersBundle {
        package_service: package_permission_controller_binder.as_binder(),
        permission_service: permission_controller_process_binders
            .permission_controller_backend
            .as_binder(),
        permission_manager: permission_controller_process_binders
            .permission_manager
            .as_binder(),
        app_ops_service: appops_permission_controller_binder.as_binder(),
        role_service: role_permission_controller_binder.as_binder(),
    };
    activity_manager_components
        .attach_permission_controller_binders_source(Arc::new(PermissionControllerBindersSource {
            packages: activity_manager_package.clone(),
            binders: permission_controller_binders,
        }))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager PermissionController Binder attachment failed: {error}"
            ))
        });

    // PermissionController receives the fixed five-owner capability only through AMS's real
    // bindApplication path above; releasing those local endpoints does not itself publish app
    // process readiness.
    // The later provider/backup system-application storage join remains gated on D05 and must
    // consume `system_application_join_key`; it does not gate this installed ProcessRecord.

    // AppOps registers its two Settings.Global observers and privacy DeviceConfig listener only
    // when AMS reaches AppOpsService.systemReady. Both inputs below are clones of the exact
    // process-shared clients already used by the other system_server consumers; AppOps creates
    // no SettingsProvider, ContentService endpoint, executor, or Looper.
    let appops_live_settings = Arc::new(NativeAppOpsLiveSettingsSource::new(
        settings_consumers.app_ops_global(),
        Arc::clone(&system_content_service),
        system_device_config.clone(),
    ));
    let appops_package_receiver = NativeBroadcastReceiverObject::new(Box::new(
        AppOpsPackageUpdatedReceiver(appops.package.clone())));
    let register_appops_package_receiver = {
        let activity_thread = system_activity_thread.clone();
        Arc::new(move || {
            let context = activity_thread.application_context();
            let receiver = activity_thread.broadcast_receiver_in_context(
                &context, &appops_package_receiver, None).map_err(|error| error.to_string())?;
            let mut filter = IntentFilter::default();
            filter.add_action("android.intent.action.PACKAGE_REPLACED");
            filter.add_data_scheme("package");
            // Context/LoadedApk retains the dispatcher, including when AMS registration fails.
            // The original receiver ignores the returned sticky Intent; do not add a fatal gate.
            receiver.register_filter(ReceiverRegistrationSpec {
                filter, package_name: "android".to_owned(), feature_id: None, receiver_id: None,
                required_permission: None, user_id: -1, flags: 0,
            }).map(|_| ()).map_err(|error| error.to_string())
        })
    };
    let register_appops_suspend_receiver = {
        let activity_thread = system_activity_thread.clone();
        let package = appops.package.clone();
        Arc::new(move || {
            let context = activity_thread.application_context();
            let object = NativeBroadcastReceiverObject::new(Box::new(
                AppOpsPackagesSuspendedReceiver(package.clone())));
            let receiver = activity_thread.broadcast_receiver_in_context(&context, &object, None)
                .map_err(|error| error.to_string())?;
            let mut filter = IntentFilter::default();
            filter.add_action("android.intent.action.PACKAGES_UNSUSPENDED");
            filter.add_action("android.intent.action.PACKAGES_SUSPENDED");
            receiver.register_filter(ReceiverRegistrationSpec {
                filter, package_name: "android".to_owned(), feature_id: None, receiver_id: None,
                required_permission: None, user_id: -1, flags: 0,
            }).map(|_| ()).map_err(|error| error.to_string())
        })
    };
    let appops_system_ready = appops
        .take_activity_manager_system_ready_endpoint(appops_live_settings, register_appops_package_receiver,
            register_appops_suspend_receiver)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "AppOps ActivityManager systemReady handoff failed: {error}"
            ))
        });
    // API-34 AMS resolves DeviceIdleInternal, calls this exact ATMS instance, then UserController
    // and AppOps while holding its systemReady monitor. Construction waits until all four exact
    // runtime handles exist; finishBooting-only owners remain later attachments.
    let activity_manager_boot_lifecycle = activity_manager_components
        .attach_boot_lifecycle(
            system_activity_thread.application_context(),
            &runtime.main_handler(),
            &activity_manager_runtime,
            activity_manager_processes.as_ref(),
            activity_manager_device_idle,
            activity_task_manager.clone(),
            appops_system_ready,
            Arc::new(ActivityManagerBatteryStatsSystemReadyBridge(
                Arc::clone(&battery_stats_device_idle))),
            Arc::new(ActivityManagerSystemUserBootBridge(native_user.authority())),
            activity_manager_package,
            system_device_config.clone(),
            NativeActivityManagerSettingsClient::new(settings_consumers.system_server_settings()),
            system_content_service.clone(),
            system_context_target_sdk,
            Arc::new(ActivityManagerSettingsResources(system_activity_thread.application_context())),
            platform_compat.clone(),
            settings_consumers.compat(),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "ActivityManager boot lifecycle construction failed: {error}"
            ))
        });

    activity_manager_internal.attach_boot_lifecycle(&activity_manager_boot_lifecycle)
        .unwrap_or_else(|error| fatal(format_args!(
            "ActivityManager LocalService boot lifecycle attachment failed: {error}")));
    activity_manager_components.attach_boot_animation_completion(Arc::new(
        ActivityManagerBootAnimationRegistrar(Arc::clone(&window_manager))))
        .unwrap_or_else(|error| fatal(format_args!(
            "ActivityManager WMS boot-animation callback attachment failed: {error}")));

    // The original DevicePolicy Lifecycle precedes notification construction in both paths.
    // Retain its one composition and ordered registration/publication prefix in diagnostics.
    let device_policy_boot_services = {

    // API-34 constructs DPMS by restoring its one /data authority and immediately replaying
    // Owners.load() into User, Package, AMS, then ATMS. The restored sample has no DO/PO, but
    // retains its permission-based admin and role-engine state; neither is an empty authority.
    // The public Binder is released only by the real
    // Lifecycle below after its required User/Role/receiver edges attach. The same instance
    // receives boot phases through the actual matched effects attachment below; organization
    // profile and non-empty engine paths retain their existing unfinished owner ports.
    // The original DPMS Injector receives one derived attribution Context before constructing
    // any of its managers. Its LPU and UserStarting source retain this same Context instance.
    let device_policy_constructor_context = match system_activity_thread.application_context()
        .create_attribution_context(Some("DevicePolicyManagerService")) {
        Ok(context) => context,
        Err(failure) => {
            pend_start_services_callback_failure(failure);
            return;
        }
    };
    // Original first DPMS constructor statement, after the Injector's attribution Context.
    native_framework::native_context_impl::NativeContextDevicePolicyManager::disable_local_caches();
    let device_policy_content_resolver = match device_policy_constructor_context.content_resolver() {
        Ok(resolver) => resolver,
        Err(diagnostic) => {
            pend_start_services_callback_failure(
                native_framework::native_context_impl::resource_context_boundary(diagnostic));
            return;
        }
    };
    let device_policy_constants_settings = match native_framework::native_content_settings_client::
        NativeDevicePolicyConstantsSettingsClient::from_resolver(device_policy_content_resolver.clone()) {
        Ok(settings) => settings,
        Err(error) => {
            pend_start_services_callback_failure(
                native_framework::native_handler_runtime::CallbackFailure::new(error));
            return;
        }
    };
    let device_policy_constants = DevicePolicyConstantsState::new();
    let device_policy_constants_observer = DevicePolicyConstantsObserver::new(
        device_policy_constants_settings, Arc::clone(&device_policy_constants));
    device_policy_constants_observer.register_and_load(
        Arc::clone(&device_policy_content_service), &runtime.main_handler(),
        system_context_target_sdk).unwrap_or_else(|error|
            fatal(format_args!("DevicePolicy constants observer/load failed: {error}")));
    // The original DPMS constructor owns a distinct LPU, before its feature query/recovery.
    // No UserManager or LockSettings is looked up here: those remain this same instance's
    // original lazy per-user manager and service queries at handleStartUser.
    let device_policy_lock_pattern_utils = match
        native_framework::native_lock_pattern_utils::LockPatternUtils::new(
            &device_policy_constructor_context.native_reference()) {
            Ok(utils) => utils,
            Err(failure) => {
                pend_start_services_callback_failure(failure);
                return;
            },
        };
    let device_policy_constructor_pm = device_policy_constructor_context.package_manager()
        .unwrap_or_else(|error| fatal(format_args!("DevicePolicy PackageManager failed: {error}")))
        .unwrap_or_else(|| fatal("DevicePolicy PackageManager is null"));
    let device_policy_has_feature = device_policy_constructor_pm
        .has_system_feature(Some("android.software.device_admin"), 0)
        .unwrap_or_else(|error| fatal(format_args!("DevicePolicy admin feature query failed: {error}")));
    let device_policy_known_users = native_user
        .snapshot_authority()
        .live_user_ids()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DevicePolicy alive-user recovery inventory failed: {error}"
            ))
        })
        .into_iter()
        .map(|user_id| {
            i32::try_from(user_id).unwrap_or_else(|_| {
                fatal(format_args!(
                    "DevicePolicy user ID {user_id} exceeds Android's signed range"
                ))
            })
        })
        .collect::<Vec<_>>();
    let device_policy_package_snapshot = package_owner.snapshot_authority();
    let device_policy_account_compatibility =
        // SystemServer's original attached main Thread/group is established before DPMS.
        Arc::new(unsafe { NativeDevicePolicyAccountCompatibilityRuntime::new(
            Arc::new(DevicePolicyAccountCompatibilityBridge::new(
                native_user.snapshot_authority(),
                device_policy_constructor_context.clone(),
            )),
        ) });
    let device_policy_system_ready_runtime = NativeDevicePolicySystemReadyRuntime::new(
        runtime.main_handler(),
        android_background_thread.handler(),
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "DevicePolicy main/background runtime construction failed: {error}"
        ))
    });
    let device_policy_recovery_users;
    let device_policy = Arc::new(match NativeDevicePolicySystemServerComposition::compose_for_system_server(
            NativeDevicePolicySystemServerDependencies {
            has_device_admin_feature: device_policy_has_feature,
            android_data: DevicePolicyAndroidDataBinding::Available(PathBuf::from("/data")),
            known_users: device_policy_known_users,
            system_server_identity: DevicePolicyCaller {
                uid: 1_000,
                pid: service_pid,
            },
            package_identity: Arc::new(DevicePolicyRecoveryIdentity::new(
                device_policy_package_snapshot.clone(),
                system_device_config.clone(),
                device_policy_constructor_context.clone(),
                service_pid,
            )),
            users: {
                let users = Arc::new(DevicePolicyRecoveryUsers::new(
                    native_user.snapshot_authority(),
                    device_policy_constructor_context.user_manager()
                        .unwrap_or_else(|error| fatal(format_args!("DevicePolicy UserManager construction failed: {error}")))
                        .unwrap_or_else(|| fatal(format_args!("DevicePolicy UserManager is null"))),
                ));
                device_policy_recovery_users = Arc::clone(&users);
                users
            },
            package_device_admin_inventory: native_user
                .authority()
                .package_device_admin_inventory(),
            roles: Arc::new(DevicePolicyRecoveryRoles::new(role_local_manager.clone())),
            device_policy_management_role: role.device_policy_management_role_projection(),
            package_owner: Arc::new(DevicePolicyPackageOwnerBridge::new(
                package_owner.device_policy_mirror(),
            )),
            user_owner: Arc::new(DevicePolicyUserOwnerBridge::new(
                native_user.device_policy_mirror(),
            )),
            activity_manager_owner: Arc::new(DevicePolicyActivityManagerOwnerBridge::new(
                device_policy_package_snapshot.clone(),
                activity_manager_components.device_policy_owner_mirror(),
            )),
            activity_task_manager_owner: DevicePolicyActivityTaskManagerOwnerBinding::Available(
                Arc::new(DevicePolicyActivityTaskManagerOwnerBridge::new(
                    device_policy_package_snapshot,
                    Arc::clone(&activity_task_manager),
                )),
            ),
            owner_changed_broadcasts:
                DevicePolicyOwnerChangedBroadcastBinding::UnavailableUntilOwnerMutationPath,
            user_policy: DevicePolicyUserPolicyBinding::UnavailableUntilUserPolicyPath,
            permission_policy:
                DevicePolicyPermissionPolicyBinding::UnavailableUntilPermissionPolicyPath,
            security_policy:
                DevicePolicySecurityPolicyBinding::UnavailableUntilCredentialAndSecurityOwners,
            logging_policy: DevicePolicyLoggingPolicyBinding::UnavailableUntilLoggingOwner,
            backup_policy: DevicePolicyBackupServiceBinding::UnavailableUntilBackupManager,
            package_and_user_policy:
                DevicePolicyPackageAndUserPolicyBinding::UnavailableUntilPackageAndUserPolicyPath,
            provisioning_policy:
                DevicePolicyProvisioningPolicyBinding::UnavailableUntilProvisioningPath,
            engine_policy: DevicePolicyEnginePolicyBinding::Available(Arc::new(
                DevicePolicyRecoveryEnginePolicies::new(
                    package_owner.device_policy_mirror(), Arc::clone(&app_standby)),
            )),
            admin_lifecycle: DevicePolicyAdminLifecycleBinding::Available(Arc::new(
                native_device_policy_service::DeviceAdminServiceController::new(
                    &android_background_thread.handler()),
            )),
            policy_update: DevicePolicyPolicyUpdateBinding::Available(Arc::new(
                device_policy_integration::DevicePolicyExistingPolicyUpdateSource::new(
                    package_owner.device_policy_profile_broadcast_package_adapter()
                        .unwrap_or_else(|error| fatal(format_args!("DevicePolicy policy-update Package source failed: {error}"))),
                ),
            )),
            cache: DevicePolicyCacheBinding::Available(Arc::new(
                device_policy_integration::DevicePolicyBinderCacheSource)),
            system_ready: DevicePolicySystemReadyBinding::Available(
                device_policy_system_ready_runtime.clone(),
            ),
            account_compatibility: DevicePolicyAccountCompatibilityBinding::Available(
                device_policy_account_compatibility,
            ),
            app_ops_reset_defaults: DevicePolicyAppOpsResetDefaultsBinding::Available(Arc::new(
                DevicePolicyCrossProfileDefaults::new(device_policy_framework_resources),
            )),
            },
        ) {
            Ok(owner) => owner,
            Err(native_device_policy_state::DevicePolicyError::PersistenceFailure(failure)) => {
                pend_start_services_callback_failure(failure);
                return;
            }
            Err(error) => fatal(format_args!(
                "DevicePolicy constructor recovery and owner mirror fanout failed: {error}")),
        });

    // AppOps obtains this exact five-owner bundle only after DPMS has recovered and installed
    // its local service. Each adapter remains a live view of the original AMS, Package, User,
    // Permission, or DevicePolicy authority; the host retains no reset or migration state.
    appops
        .management
        .attach_dependencies(NativeAppOpsManagementDependencies::new_production(
            Arc::new(NativeAppOpsManagementActivityManagerSource::new(
                activity_manager_components.appops_reset_all_modes_incoming_user_projection(),
            )),
            package_owner.snapshot_authority(),
            native_user.snapshot_authority(),
            Arc::new(NativeAppOpsManagementPermissionSource::new(
                permission.appops_management_projection())),
            Arc::new(DevicePolicyAppOpsManagementBridge::new(
                device_policy.app_ops_management_adapter(),
            )),
        ))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "AppOps management owner attachment failed: {error}"
            ))
        });

    // `onLockSettingsReady()` invokes the same owner-local `handleStartUser(0)` path as user
    // lifecycle delivery. Retain one adapter identity for that phase call and for later
    // SystemService user callbacks; the host does not duplicate its policy state or effects.
    let device_policy_user_lifecycle =
        device_policy
            .attach_user_lifecycle()
            .unwrap_or_else(|error| {
                fatal(format_args!(
                    "DevicePolicy User lifecycle attachment failed: {error}"
                ))
            });

    let device_policy_target_sdk = package_owner
        .snapshot_authority()
        .permission_package_target_sdk("android", 0)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DevicePolicy system target-SDK projection failed: {error}"
            ))
        })
        .unwrap_or_else(|| fatal("DevicePolicy system package has no target SDK"));
    let device_policy_setup_settings = match native_framework::native_content_settings_client::
        NativeDevicePolicySetupSettingsClient::from_resolver(device_policy_content_resolver.clone()) {
        Ok(settings) => settings,
        Err(error) => {
            pend_start_services_callback_failure(
                native_framework::native_handler_runtime::CallbackFailure::new(error));
            return;
        }
    };
    let device_policy_setup_observer = DevicePolicySetupContentObserver::new(
        Arc::clone(&device_policy),
        native_user.snapshot_authority(),
        device_policy_setup_settings,
        device_policy_content_resolver,
        device_policy_content_service,
        device_policy_target_sdk,
    )
    .unwrap_or_else(|error| {
        fatal(format_args!(
            "DevicePolicy SetupContentObserver construction failed: {error}"
        ))
    });
    let device_policy_user_start_source = match DevicePolicyUserStartSource::new(
        device_policy_constructor_context.clone(), device_policy_lock_pattern_utils,
        package_owner.device_policy_mirror(), Arc::clone(&app_standby),
        system_device_config.clone(), Arc::clone(&device_policy_recovery_users),
        device_policy_system_ready_runtime.main_handler()) {
        Ok(source) => source,
        Err(original) => {
            pend_start_services_callback_failure(original);
            return;
        }
    };
    if let Err(error) = device_policy.attach_user_starting_receiver(device_policy_user_start_source) {
        match error.downcast::<native_framework::native_handler_runtime::CallbackFailure>() {
            Ok(original) => pend_start_services_callback_failure(*original),
            Err(diagnostic) => pend_start_services_callback_failure(
                native_framework::native_handler_runtime::CallbackFailure::from_boxed(diagnostic)),
        }
        return;
    }
    device_policy_system_ready_runtime
        .attach_boot_phase_effects(DevicePolicyMatchedBootPhaseEffects::new(
            Arc::clone(&device_policy),
            Arc::clone(&device_policy_setup_observer),
            runtime.main_handler(),
            Arc::clone(&app_standby),
            Arc::clone(&usb_port),
            device_policy_user_lifecycle.clone(),
            system_device_config.clone(),
            device_policy_recovery_users,
        ))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DevicePolicy boot-phase owner attachment failed: {error}"
            ))
        });

    // DevicePolicyManagerService's constructor registers exactly one USER_ALL Role listener on
    // Context.getMainExecutor().  RoleManager itself does not construct RoleControllerManager for
    // this API, and does not query PermissionController metadata at construction. The
    // Binder callback clears the incoming Role identity before HandlerExecutor enqueues the
    // owner callback on system_server's existing main Looper.
    let device_policy_role_client = device_policy_constructor_context.role_manager()
        .unwrap_or_else(|error| fatal(format_args!("DevicePolicy RoleManager lookup failed: {error}")))
        .unwrap_or_else(|| fatal(format_args!("DevicePolicy RoleManager is null")));
    let device_policy_role_lifecycle =
        device_policy
            .attach_role_lifecycle()
            .unwrap_or_else(|error| {
                fatal(format_args!(
                    "DevicePolicy Role lifecycle attachment failed: {error}"
                ))
            });
    let device_policy_role_listener: Arc<dyn RoleHoldersChangedListener> = Arc::new(
        move |role_name: &str, user_id: i32| {
            if let Err(error) = device_policy_role_lifecycle.on_role_changed(role_name, user_id) {
                // AOSP's listener is post-commit notification.  Failure is observable but cannot
                // roll back Role's already-committed holder mutation or request a retry.
                log::error!(
                    "DevicePolicy Role holder callback failed for {role_name:?} user {user_id}: {error:?}"
                );
            }
        },
    );
    device_policy_role_client
        .add_holders_changed_listener(
            Arc::new(HandlerExecutor::new(&runtime.main_handler())),
            Arc::clone(&device_policy_role_listener),
            -1,
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DevicePolicy USER_ALL Role listener registration failed: {error:?}"
            ))
        });

    // The API-34 constructor registers the same BroadcastReceiver/ReceiverDispatcher identity
    // three times with the same DPMS main Handler. D03 retains that one callback object on the
    // system application main Looper and adds all three filters to its canonical BroadcastQueue.
    // Package and Account actions already route to their owner-specific DPMS endpoints; the
    // remaining action branches fail explicitly until their current-path DPMS runtime is wired.
    let device_policy_account_broadcast = device_policy
        .registered_broadcast_lifecycle_adapter()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DevicePolicy Account registered-receiver endpoint failed: {error}"
            ))
        });
    let device_policy_package_broadcast = device_policy
        .registered_package_broadcast_adapter()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DevicePolicy Package registered-receiver endpoint failed: {error}"
            ))
        });
    let mut device_policy_primary_filter = IntentFilter {
        priority: 1_000,
        ..IntentFilter::default()
    };
    for action in [
        "android.intent.action.BOOT_COMPLETED",
        "com.android.server.ACTION_EXPIRED_PASSWORD_NOTIFICATION",
        "com.android.server.ACTION_TURN_PROFILE_ON_NOTIFICATION",
        "com.android.server.ACTION_PROFILE_OFF_DEADLINE",
        "android.intent.action.USER_ADDED",
        "android.intent.action.USER_REMOVED",
        "android.intent.action.USER_STARTED",
        "android.intent.action.USER_STOPPED",
        "android.intent.action.USER_SWITCHED",
        "android.intent.action.USER_UNLOCKED",
        "android.accounts.LOGIN_ACCOUNTS_CHANGED",
        "android.intent.action.MANAGED_PROFILE_UNAVAILABLE",
        "android.intent.action.MANAGED_PROFILE_AVAILABLE",
    ] {
        device_policy_primary_filter.add_action(action);
    }
    let device_policy_receiver_object = NativeBroadcastReceiverObject::new(
        Box::new(DevicePolicyRegisteredReceiver::new(
            device_policy_account_broadcast, device_policy_package_broadcast)));
    let device_policy_receiver = match system_activity_thread.broadcast_receiver_in_context(
        &device_policy_constructor_context, &device_policy_receiver_object,
        Some(&runtime.main_handler())) {
        Ok(receiver) => receiver,
        Err(error) => {
            pend_start_services_callback_failure(error.into_callback_failure());
            return;
        }
    };
    let device_policy_primary_sticky = match device_policy_receiver.register_filter(
            ReceiverRegistrationSpec {
                filter: device_policy_primary_filter,
                package_name: "android".to_owned(),
                feature_id: device_policy_constructor_context.attribution_tag().map(str::to_owned),
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
        ) {
        Ok(sticky) => sticky,
        Err(error) => {
            pend_start_services_callback_failure(error.into_callback_failure());
            return;
        }
    };
    if device_policy_primary_sticky.is_some() {
        fatal("DevicePolicy primary registration unexpectedly returned a sticky broadcast");
    }
    let mut device_policy_package_filter = IntentFilter::default();
    for action in [
        "android.intent.action.PACKAGE_CHANGED",
        "android.intent.action.PACKAGE_REMOVED",
        "android.intent.action.EXTERNAL_APPLICATIONS_UNAVAILABLE",
        "android.intent.action.PACKAGE_ADDED",
    ] {
        device_policy_package_filter.add_action(action);
    }
    device_policy_package_filter.add_data_scheme("package");
    let device_policy_package_sticky = match system_activity_thread
        .register_additional_receiver_filter(
            &device_policy_receiver,
            ReceiverRegistrationSpec {
                filter: device_policy_package_filter,
                package_name: "android".to_owned(),
                feature_id: device_policy_constructor_context.attribution_tag().map(str::to_owned),
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
        ) {
        Ok(sticky) => sticky,
        Err(error) => {
            pend_start_services_callback_failure(error.into_callback_failure());
            return;
        }
    };
    if device_policy_package_sticky.is_some() {
        fatal("DevicePolicy Package registration unexpectedly returned a sticky broadcast");
    }
    let mut device_policy_time_profile_filter = IntentFilter::default();
    for action in [
        "android.intent.action.MANAGED_PROFILE_ADDED",
        "android.intent.action.TIME_SET",
        "android.intent.action.DATE_CHANGED",
    ] {
        device_policy_time_profile_filter.add_action(action);
    }
    let device_policy_time_profile_sticky = match system_activity_thread
        .register_additional_receiver_filter(
            &device_policy_receiver,
            ReceiverRegistrationSpec {
                filter: device_policy_time_profile_filter,
                package_name: "android".to_owned(),
                feature_id: device_policy_constructor_context.attribution_tag().map(str::to_owned),
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
        ) {
        Ok(sticky) => sticky,
        Err(error) => {
            pend_start_services_callback_failure(error.into_callback_failure());
            return;
        }
    };
    if device_policy_time_profile_sticky.is_some() {
        fatal("DevicePolicy time/profile registration unexpectedly returned a sticky broadcast");
    }
    device_policy
        .registered_broadcasts_complete()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DevicePolicy registered-receiver attachment failed: {error}"
            ))
        });
    // API-34 registers its full DevicePolicyManagerInternal only after those three receiver
    // filters. Resource values are read from this same Context's live ResourcesImpl only if an
    // owner candidate exists under DPMS's monitor. IDs are the Android 14 framework-res R ids.
    let default_supervision_context = device_policy_constructor_context.clone();
    let system_supervision_context = device_policy_constructor_context;
    let _device_policy_supervision_local = device_policy.publish_supervision_internal(
        device_policy_has_feature, Arc::clone(&device_policy_constants),
        Arc::new(move || default_supervision_context.context_string_classified(0x0104_0223)
            .map_err(|error| error.into_callback_failure())),
        Arc::new(move || system_supervision_context.context_string_classified(0x0104_003c)
            .map_err(|error| error.into_callback_failure())),
    ).unwrap_or_else(|error| fatal(format_args!("DevicePolicy supervision LocalService failed: {error}")));
    if let Err(failure) = device_policy.load_updated_resources() {
        pend_start_services_callback_failure(failure);
        return;
    }
    // API-34 publishes `device_policy` from this owner's `Lifecycle.onStart`, after constructor
    // recovery and the required User/Role/receiver attachments.  The same lifecycle instance
    // later receives phases 480/550/1000 and user callbacks; Integration does not split those
    // authority turns into manual host calls.
    if !system_service_manager
        .start_service(Arc::new(DevicePolicyLifecycleSystemService {
            owner: Arc::clone(&device_policy),
            users: device_policy_user_lifecycle,
        }))
        .unwrap_or_else(|error| fatal(format_args!("starting DevicePolicy failed: {error}")))
    {
        fatal("DevicePolicy lifecycle was already registered in SystemServiceManager");
    }
    native_accessibility_service::manager_service::AccessibilityManagerService::attach_device_policy(
        Arc::clone(&device_policy));

    Some((device_policy_system_ready_runtime, device_policy, device_policy_role_client,
        device_policy_role_listener, device_policy_receiver))
    };

    let mut status_bar = None;
    if !content_factory_test {
        // Original constructor, policy provider and Binder publication order.
        native_framework::native_trace_client::trace_begin(1 << 19, Some("StartStatusBarManagerService"));
        let start: Result<(), CallbackFailure> = (|| {
            status_bar = Some(native_statusbar::service::StatusBarManagerService::new(
                Arc::new(system_activity_thread.application_context()))?);
            if !watch_feature.expect("original watch feature from WMS construction") {
                status_bar.as_ref().expect("assigned original StatusBar")
                    .publish_global_actions_provider()?;
            }
            native_framework::native_framework_service_manager::add_service_with_options(
                "statusbar", status_bar.as_ref().expect("assigned original StatusBar").service_binder().as_binder(),
                false, native_framework::native_framework_service_manager::DUMP_FLAG_PRIORITY_NORMAL
                    | native_framework::native_framework_service_manager::DUMP_FLAG_PROTO)
                .map_err(CallbackFailure::new)
        })();
        if let Err(failure) = start {
            if let Err(report_failure) = ready_tail_integration::report_caught_failure(
                "starting StatusBarManagerService", Box::new(failure)) {
                pend_start_services_failure(report_failure.exception().clone_failure());
                return;
            }
        }
        native_framework::native_trace_client::trace_end(1 << 19);
    }

    // Original ContentCapture slot follows DevicePolicy/StatusBar/MusicRecognition and
    // precedes NetworkManagement. Preserve its actual DeviceConfig/resource guard here.
    if let Err(failure) = start_content_capture_usage_provider(
        &system_activity_thread.application_context(), &system_device_config,
        &activity_manager_runtime, core_diagnostic) {
        pend_start_services_callback_failure(failure);
        return;
    }

    // Original startOtherServices: NetworkManagement follows DevicePolicy and precedes
    // NetworkStats/NetworkPolicy and the later USB interval. Retain the constructed object
    // even if addService fails: Java assigns networkManagement before entering that call.
    let mut network_management = None;
    let network_management_start: Result<(), Box<dyn std::error::Error + Send + Sync>> = (|| {
        network_management = Some(crate::network_management_service::NetworkManagementService::create(
            system_activity_thread.application_context())?);
        native_framework::native_framework_service_manager::add_service("network_management",
            network_management.as_ref().expect("constructed NMS").as_binder())?;
        Ok(())
    })();
    if let Err(error) = network_management_start {
        if let Err(report_failure) = ready_tail_integration::report_caught_failure(
            "starting NetworkManagement Service", error,
        ) {
            pend_start_services_failure(report_failure.exception().clone_failure());
            return;
        }
    }
    // Its later systemReady and the same NetworkPolicy constructor reference are paired
    // with the complete network startup batch, not inferred from Binder publication.

    if !content_factory_test {
        // Original object overload: construct FontManager before SSM registers
        // it. Its same LocalServices map is then consumed by AMS bindApplication.
        native_framework::native_trace_client::trace_begin(1 << 19, Some("StartFontManagerService"));
        let font_manager = match native_graphics_fonts_service::Lifecycle::new(
            system_activity_thread.application_context(), safe_mode) {
            Ok(owner) => owner,
            Err(failure) => {
                pend_start_services_callback_failure(failure);
                return;
            }
        };
        if let Err(error) = system_service_manager.start_service(font_manager) {
            pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
            return;
        }
        native_framework::native_trace_client::trace_end(1 << 19);
        // Original TSMS slot within the non-low-level-factory group follows
        // NetworkManagement/FontManager, before NetworkScore/Stats.
        // TextServicesManagerInternal.get uses the original NOP only on actual absence.
        native_framework::native_trace_client::trace_begin(1 << 19, Some("StartTextServicesManager"));
        if core_diagnostic {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "SystemServer",
                "CORE DIAGNOSTIC: entire TextServicesManagerService startup explicitly deferred");
        } else if let Err(error) = system_service_manager.start_service_factory(
            crate::textservices::Lifecycle::CLASS_NAME,
            || crate::textservices::Lifecycle::new(system_activity_thread.application_context()),
        ) {
            pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
            return;
        }
        native_framework::native_trace_client::trace_end(1 << 19);
    }

    // Original Connectivity-module initializer constructs before SystemServiceManager
    // registration. Its onStart publishes that same owner and initializes shared TrafficStats;
    // phase550 is dispatched later by the original service list, never called early here.
    let connectivity_context =
        native_framework::native_context_sdk::Context::from_borrowed(&system_context_sdk);
    let network_stats_initializer = match
        native_network_stats_service::initializer::NetworkStatsServiceInitializer::new(
            connectivity_context.clone(), SystemServerDeviceConfig::new(
                connectivity_context.clone(), system_config_sdk.clone())) {
        Ok(initializer) => initializer,
        Err(error) => {
            pend_start_services_callback_failure(error.into_callback_failure());
            return;
        }
    };
    if let Err(error) = system_service_manager.start_service(Arc::new(network_stats_initializer)) {
        let error = error.into_init_task_error();
        pend_start_services_failure(error.exception().clone_failure());
        return;
    }

    // Original constructor/publication catch retains the assigned instance if publication
    // fails. DeviceIdle and LocalServices consumers share this single NPMS authority.
    let mut network_policy = None;
    let network_policy_start: Result<(), Box<dyn std::error::Error + Send + Sync>> = (|| {
        let owner = Arc::new(NetworkPolicyProduction::new(
            system_activity_thread.application_context(), Arc::clone(&system_activity_thread),
            activity_manager_binders.activity.as_binder(),
            network_management.as_ref().map(|owner| owner.as_binder()),
            network_policy_dependencies,
            NativeNetworkPolicyDeviceIdleConfiguration {
                device_idle_mode: false, restrict_power: false, low_power_standby_active: false,
            }, native_network_policy_device_idle::NativeNetworkPolicySettingsClient::new(settings_consumers.system_server_settings()),
            native_network_policy_device_idle::NetworkPolicyAdminWaitMode::Original,
        )?);
        network_policy = Some(owner.clone());
        device_idle_network_policy.attach(owner.clone())
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::Other, error))?;
        native_framework::native_framework_service_manager::add_service("netpolicy", owner.as_binder())?;
        Ok(())
    })();
    if let Err(error) = network_policy_start {
        if let Err(report_failure) = ready_tail_integration::report_caught_failure(
            "starting NetworkPolicy Service", error,
        ) {
            pend_start_services_failure(report_failure.exception().clone_failure());
            return;
        }
    }

    // Original PacProxyService slot precedes ConnectivityService construction, whose
    // ProxyTracker registers against this same Binder authority.
    let mut pac_proxy = None;
    let pac_proxy_start: Result<(), Box<dyn std::error::Error + Send + Sync>> = (|| {
        pac_proxy = Some(crate::pac_proxy_service::PacProxyProduction::new(
            system_activity_thread.application_context(), &system_activity_thread,
        )?);
        native_framework::native_framework_service_manager::add_service("pac_proxy",
            pac_proxy.as_ref().expect("constructed PacProxyService").as_binder())?;
        Ok(())
    })();
    if let Err(error) = pac_proxy_start {
        if let Err(report_failure) = ready_tail_integration::report_caught_failure(
            "starting PacProxyService", error,
        ) {
            pend_start_services_failure(report_failure.exception().clone_failure());
            return;
        }
    }

    // Retain the same instance for the original post-phase550 direct systemReady call.
    // Publication is not evidence of readiness.
    if core_diagnostic {
        let connectivity_initializer = match
            native_connectivity_service::initializer::ConnectivityServiceInitializer::new(
                connectivity_context.clone(),
                settings_consumers.integers().as_sdk(),
                SystemServerDeviceConfig::new(connectivity_context, system_config_sdk.clone()),
                core_diagnostic) {
            Ok(initializer) => initializer,
            Err(error) => {
                pend_start_services_callback_failure(error);
                return;
            }
        };
        if let Err(error) = system_service_manager.start_service(Arc::new(connectivity_initializer)) {
            pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
            return;
        }
        // The original direct call follows successful Initializer publication, not an early
        // fabricated ConnectivityManager or a second policy authority.
        let bind_result = match &network_policy {
            Some(owner) => owner.bind_connectivity_manager(),
            None => Err(Box::new(binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("networkPolicy")))
                as Box<dyn std::error::Error + Send + Sync>),
        };
        if let Err(error) = bind_result {
            pend_start_services_callback_failure(native_framework::native_handler_runtime::CallbackFailure::from_boxed(error));
            return;
        }
    } else {
        fatal("Normal ConnectivityInitializer independent service composition is unfinished; diagnostic deferral is not enabled");
    }

    // Original StartNotificationManager interval. Unlike TimeDetector below, this sequence
    // has no per-service reportWtf catch. Do not publish in Host or move channel creation
    // ahead of successful owner initialization. createAll uses the same DPMS and original
    // SystemServer DeviceConfig source; channel resources are not diagnostic substitutes.
    let notification_owner = match
        crate::notification_manager_service::NotificationManagerServiceProduction::construct(
            system_activity_thread.application_context(), Arc::clone(&system_activity_thread),
            package_owner.launcher_apps_package_adapter().unwrap_or_else(|error|
                fatal(format_args!("NMS original PackageManager activity query source failed: {error}")))) {
        Ok(owner) => owner,
        Err(failure) => {
            pend_start_services_callback_failure(failure);
            return;
        }
    };
    if core_diagnostic {
        notification_owner.defer_history_cleanup_job_for_core_diagnostic();
    }
    if let Err(error) = system_service_manager.start_service(Arc::new(
        NotificationLifecycleSystemService {
            owner: notification_owner,
            settings: settings_consumers.integers(),
            device_config: system_device_config.clone(),
            quota_boot_state: Arc::new(job_integration::SystemServerQuotaBootState(
                system_service_manager.boot_state())),
        },
    )) {
        pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
        return;
    }
    let notification_lookup = (|| {
        let context = system_activity_thread.application_context();
        native_framework::native_internal_notification::remove_deprecated(&context)?;
        native_framework::native_internal_notification::create_all(&context, &system_device_config)?;
        let binder = native_framework::native_framework_service_manager::get_service("notification")
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?;
        binder.map(native_framework::native_notification_manager_client::as_interface).transpose()
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    })();
    let _notification = match notification_lookup {
        Ok(notification) => notification,
        Err(failure) => {
            pend_start_services_callback_failure(failure);
            return;
        }
    };

    // Original later network-services interval, before USB/JobScheduler and any phase550
    // consumer of SystemClock.currentNetworkTimeMillis. The owner publishes its real
    // LocalService/Binder onStart; no Host UTC substitute or early phase delivery.
    if let Err(error) = system_service_manager.start_service(Arc::new(
        crate::time_detector_service::TimeDetectorLifecycle::new(
            system_activity_thread.application_context(), Arc::clone(&system_activity_thread),
            time_detector_service::NativeTimeDetectorSettingsClient::new(settings_consumers.system_server_settings()), system_device_config.clone()),
    )) {
        let error = error.into_init_task_error();
        if let Err(report_failure) = ready_tail_integration::report_caught_failure(
            "starting TimeDetectorService service", Box::new(unsafe {
                native_framework::native_handler_runtime::CallbackFailure::from_uncaught(
                    error.exception().clone_failure())
            }),
        ) {
            pend_start_services_failure(report_failure.exception().clone_failure());
            return;
        }
    }

    // Original !isWatch Search slot immediately precedes Wallpaper in the
    // non-LOW_LEVEL factory branch. Lifecycle owns construction and publication.
    if !content_factory_test
        && !watch_feature.expect("original watch feature from WMS construction") {
        native_framework::native_trace_client::trace_begin(1 << 19,
            Some("StartSearchManagerService"));
        if let Err(error) = system_service_manager.start_service(Arc::new(
            crate::search_manager_service::Lifecycle::new(
                system_activity_thread.application_context()))) {
            let error = error.into_init_task_error();
            if let Err(report_failure) = ready_tail_integration::report_caught_failure(
                "starting Search Service", Box::new(unsafe {
                    native_framework::native_handler_runtime::CallbackFailure::from_uncaught(
                        error.exception().clone_failure())
                })) {
                pend_start_services_failure(report_failure.exception().clone_failure());
                return;
            }
        }
        native_framework::native_trace_client::trace_end(1 << 19);
    }

    // Original SystemServer Wallpaper slot is inside the non-LOW_LEVEL factory
    // branch, after TimeDetector and before the later USB interval. No synthetic
    // Globals or publication occurs outside the real Lifecycle.onStart.
    if !content_factory_test {
        let context = system_activity_thread.application_context();
        let enabled = match context.context_boolean_classified(
            system_server_resource_ids::CONFIG_ENABLEWALLPAPERSERVICE) {
            Ok(enabled) => enabled,
            Err(error) => {
                pend_start_services_callback_failure(error.into_callback_failure());
                return;
            }
        };
        if enabled {
            native_framework::native_trace_client::trace_begin(1 << 19,
                Some("StartWallpaperManagerService"));
            if let Err(error) = system_service_manager.start_service(Arc::new(
                crate::wallpaper::Lifecycle::new(
                    context, Arc::clone(&system_activity_thread)))) {
                pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
                return;
            }
            native_framework::native_trace_client::trace_end(1 << 19);
        } else if let Err(failure) = native_framework::native_log_output::info_nullable(3,
            Some(&"SystemServer".to_utf16_vec()),
            Some(&"Wallpaper service disabled by config".to_utf16_vec())) {
            pend_start_services_callback_failure(failure);
            return;
        }
    }

    // Preserve the original conditional USB slot. CrossProfileApps stays at
    // its actual later slot, after Shortcut/LauncherApps, below.
    if device_policy_boot_services.is_some() {
    // UsbService belongs to the later otherServices interval, after DevicePolicy and
    // before CrossProfileApps, not in the Package/User bootstrap interval. AdbService must be
    // registered immediately before this at its original entry once the real confirmation client is
    // attached. This partial prefix still does not advance phase 550 or claim USB readiness.
    if !system_service_manager
        .start_service(Arc::new(UsbPortLifecycleSystemService::new(Arc::clone(
            &usb_port,
        ))))
        .unwrap_or_else(|error| fatal(format_args!("starting UsbService failed: {error}")))
    {
        fatal("UsbService lifecycle was already registered in SystemServiceManager");
    }
    }

    // AOSP non-watch SystemServer starts Twilight immediately before ColorDisplay. Reuse the
    // earlier feature fact on the normal path; core diagnosis obtains that same PackageManager
    // fact at this slot because its earlier non-core feature block was not entered.
    let is_watch = watch_feature.unwrap_or_else(|| {
        system_activity_thread.application_context().package_manager()
            .unwrap_or_else(|error| fatal(format_args!("Twilight feature PackageManager failed: {error}")))
            .unwrap_or_else(|| fatal("Twilight feature PackageManager is null"))
            .has_system_feature(Some("android.hardware.type.watch"), 0)
            .unwrap_or_else(|error| fatal(format_args!("Twilight watch feature query failed: {error}")))
    });
    if !is_watch {
        let twilight = TwilightLifecycle::new(system_activity_thread.application_context(),
            system_activity_thread.main_thread_handler())
            .unwrap_or_else(|error| fatal(format_args!("Twilight construction failed: {error}")));
        system_service_manager.start_service(Arc::new(twilight))
            .unwrap_or_else(|error| fatal(format_args!("Twilight start failed: {error}")));
    }

    // Original StartColorDisplay follows USB/Twilight and precedes Dream/Power500. It is a
    // real ColorDisplayService with its original Binder/LocalServices and DisplayThread,
    // not a DPC-local setting substitute; core diagnostic consumers need this owner too.
    let color_display = crate::display_service::color::ColorDisplayLifecycle::new(
        system_activity_thread.application_context(), settings_consumers.integers(), core_diagnostic)
        .unwrap_or_else(|error| fatal(format_args!("ColorDisplay construction failed: {error}")));
    system_service_manager.start_service(Arc::new(color_display))
        .unwrap_or_else(|error| fatal(format_args!("ColorDisplay start failed: {error}")));

    // Original StartJobScheduler immediately follows ColorDisplay, before phase480.
    // JobStore receives Environment.getDataDirectory(); it owns the system/job suffix.
    let job_context = system_activity_thread.application_context();
    let job_scheduler = match native_job_store::JobSchedulerService::new(
        job_context.clone(), Arc::clone(&system_activity_thread), settings_consumers.integers(),
        system_device_config.clone(),
        Arc::new(job_integration::SystemServerQuotaBootState(system_service_manager.boot_state())),
        power_stats_environment.data_directory().to_path_buf(),
        native_job_store::JobSchedulerSourceInputs {
            packages: Arc::new(job_integration::SystemServerJobPackages(
                package_owner.snapshot_authority())),
            caller: Arc::new(job_integration::SystemServerJobCaller::new(
                job_context, package_owner.snapshot_authority(), Arc::clone(&platform_compat))),
        },
    ) {
        Ok(owner) => owner,
        Err(error) => {
            pend_start_services_callback_failure(error.into_callback_failure());
            return;
        }
    };
    if core_diagnostic {
        if let Err(error) = job_scheduler
            .defer_permission_controller_maintenance_for_core_diagnostic() {
            pend_start_services_callback_failure(error.into_callback_failure());
            return;
        }
    }
    if let Err(error) = system_service_manager.start_service(Arc::new(
        JobSchedulerLifecycleSystemService { owner: job_scheduler },
    )) {
        let error = error.into_init_task_error();
        pend_start_services_failure(error.exception().clone_failure());
        return;
    }

    if system_ui_validation && !content_factory_test {
        native_framework::native_trace_client::trace_begin(1 << 19, Some("StartTrustManager"));
        let owner = match native_framework::native_handler_runtime::Looper::main_handler()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
            .and_then(|handler| trust::TrustManagerService::new(system_activity_thread.application_context(),
                &handler, window_manager.clone(), native_user.authority().snapshot_authority(),
                activity_manager_components.users(), safe_mode)) {
            Ok(owner) => owner,
            Err(original) => { pend_start_services_callback_failure(original); return; }
        };
        if let Err(error) = system_service_manager.start_service(Arc::new(trust::TrustManagerLifecycle(owner))) {
            let error = error.into_init_task_error();
            pend_start_services_failure(error.exception().clone_failure());
            return;
        }
        native_framework::native_trace_client::trace_end(1 << 19);
    }

    // Original AppWidget slot follows Job/SoundTrigger/Trust/conditional Backup,
    // before Voice. These other owners' migration does not change Widget's real
    // non-LOW_LEVEL feature/config condition or construct a substitute service.
    if !content_factory_test {
        let context = system_activity_thread.application_context();
        let widget_feature = match context.package_manager() {
            Ok(Some(manager)) => match manager.has_system_feature(Some("android.software.app_widgets"), 0) {
                Ok(value) => value,
                Err(original) => { pend_start_services_callback_failure(
                    native_framework::native_binder_failure_sdk::status_to_callback_failure(original)); return; },
            },
            Ok(None) => { pend_start_services_callback_failure(native_throwable_sdk::null_pointer_failure()); return; },
            Err(original) => { pend_start_services_callback_failure(
                native_framework::native_binder_failure_sdk::status_to_callback_failure(original)); return; },
        };
        let enabled = if widget_feature { true } else {
            match context.context_boolean_classified(system_server_resource_ids::CONFIG_ENABLEAPPWIDGETSERVICE) {
                Ok(value) => value,
                Err(original) => { pend_start_services_callback_failure(original.into_callback_failure()); return; },
            }
        };
        if enabled {
            native_framework::native_trace_client::trace_begin(1 << 19, Some("StartAppWidgetService"));
            if let Err(original) = system_service_manager.start_service(Arc::new(
                crate::appwidget_service::AppWidgetService::new(context, system_device_config.clone(),
                    system_service_manager.safe_mode_state()))) {
                pend_start_services_failure(original.into_init_task_error().exception().clone_failure()); return;
            }
            native_framework::native_trace_client::trace_end(1 << 19);
        }
    }

    // Original unconditional VoiceRecognitionManager follows Job/Trust/Backup/AppWidget,
    // before Dream. This diagnosis explicitly defers the whole startup/provider/callback;
    // it neither infers a null service nor silently bypasses the normal startup failure.
    if let Err(failure) = start_voice_usage_provider(&activity_manager_runtime, core_diagnostic) {
        pend_start_services_callback_failure(failure);
        return;
    }

    // Original StartDreamManager (after BlobStore, before GraphicsStats/StatsCompanion and
    // phase 480/500). Core diagnostics also need its real Power500 LocalService listener.
    let dreams = native_dream_manager_service::DreamLifecycle::new(
        system_activity_thread.application_context(), Arc::clone(&system_activity_thread),
        settings_consumers.integers())
        .unwrap_or_else(|error| fatal(format_args!("DreamManager construction failed: {error}")));
    system_service_manager.start_service(Arc::new(dreams))
        .unwrap_or_else(|error| fatal(format_args!("DreamManager start failed: {error}")));

    // Original SystemServer StartGraphicsStatsService lies between Dream and
    // StatsCompanion. Only the authorized core diagnosis defers this independent
    // service; the normal path constructs and publishes the same original Stub.
    if core_diagnostic {
        log::warn!("core diagnosis defers GraphicsStatsService startup");
    } else {
        native_framework::native_trace_client::trace_begin(1 << 19, Some("AddGraphicsStatsService"));
        let graphics_stats = (|| {
            let binder = native_framework::native_graphics_stats_service::new_service(
                system_activity_thread.application_context())?;
            native_framework::native_framework_service_manager::add_service_original(
                &"graphicsstats".to_utf16_vec(), &binder)
        })();
        if let Err(failure) = graphics_stats {
            pend_start_services_callback_failure(failure);
            return;
        }
        native_framework::native_trace_client::trace_end(1 << 19);
    }

    if !content_factory_test {
        // Original Face/Iris/Fingerprint feature-query and startup order. Only the
        // authorized core diagnosis defers FaceService, not its feature or any
        // other sensor owner. Fingerprint -> Biometric -> Auth remains unchanged.
        let biometric_start: Result<(), native_system_service::SystemServerInitTaskError> = (|| {
            let context = Arc::new(system_activity_thread.application_context());
            let package = context.package_manager()
                .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
                .map_err(|failure| native_system_service::SystemServerInitTaskError::from_callback_failure(
                    "biometric feature PackageManager".to_owned(), failure))?
                .ok_or_else(|| native_system_service::SystemServerInitTaskError::from_callback_failure(
                    "biometric feature PackageManager is null".to_owned(), native_framework::native_throwable_sdk::null_pointer_failure()))?;
            let query = |name| package.has_system_feature(Some(name), 0)
                    .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
                    .map_err(|failure| native_system_service::SystemServerInitTaskError::from_callback_failure(
                        "biometric feature query".to_owned(), failure));
            let features = [query("android.hardware.biometrics.face")?,
                query("android.hardware.biometrics.iris")?, query("android.hardware.fingerprint")?];
            if features[0] {
                if core_diagnostic {
                    // The whole Face startup/registration is explicitly deferred.
                    // Auth/LSS still query the real Binder; no service, empty sensor
                    // registration or feature=false is manufactured here.
                    native_framework::native_log_output::warning(
                        native_framework::native_log_output::SYSTEM, "SystemServer",
                        "core diagnosis defers FaceService startup; Face feature unchanged and normal Face implementation remains unfinished");
                } else {
                    return Err(native_system_service::SystemServerInitTaskError::from_callback_failure(
                        "Face SystemService startup is not yet paired".to_owned(),
                        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                            "positive Face feature requires its original service owner"))));
                }
            }
            if features[1] {
                // No Iris diagnostic exception was authorized. A positive query
                // keeps its explicit unpaired-owner error in every configuration.
                return Err(native_system_service::SystemServerInitTaskError::from_callback_failure(
                    "Iris SystemService startup is not yet paired".to_owned(),
                    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "positive Iris feature requires its original service owner"))));
            }
            if features[2] {
                native_framework::native_trace_client::trace_begin(1 << 19, Some("StartFingerprintSensor"));
                let service = crate::fingerprint_provider::service::FingerprintService::new(
                    Arc::clone(&context), &context)
                    .map_err(|failure| native_system_service::SystemServerInitTaskError::from_callback_failure(
                        "constructing FingerprintService".to_owned(), failure))?;
                system_service_manager.start_service(Arc::new(service))
                    .map_err(native_system_service::SystemServiceManagerError::into_init_task_error)?;
                native_framework::native_trace_client::trace_end(1 << 19);
            }
            native_framework::native_trace_client::trace_begin(1 << 19, Some("StartBiometricService"));
            let service = crate::biometric_service::service::BiometricService::new(
                Arc::clone(&context), &context, system_device_config.clone())
                .map_err(|failure| native_system_service::SystemServerInitTaskError::from_callback_failure(
                    "constructing BiometricService".to_owned(), failure))?;
            system_service_manager.start_service(Arc::new(service))
                .map_err(native_system_service::SystemServiceManagerError::into_init_task_error)?;
            native_framework::native_trace_client::trace_end(1 << 19);
            native_framework::native_trace_client::trace_begin(1 << 19, Some("StartAuthService"));
            let service = crate::biometric_service::auth_service::AuthService::new(
                Arc::clone(&context), &context)
                .map_err(|failure| native_system_service::SystemServerInitTaskError::from_callback_failure(
                    "constructing AuthService".to_owned(), failure))?;
            system_service_manager.start_service(Arc::new(service))
                .map_err(native_system_service::SystemServiceManagerError::into_init_task_error)?;
            native_framework::native_trace_client::trace_end(1 << 19);
            Ok(())
        })();
        if let Err(failure) = biometric_start {
            pend_start_services_failure(failure.exception().clone_failure());
            return;
        }
    }

    // Original non-LOW_LEVEL slot: Shortcut Lifecycle precedes LauncherApps;
    // both precede CrossProfileApps and the later 480 delivery. No readiness
    // gate or phase is synthesized, and the pre-existing normal gates remain.
    let _non_core_boot_services = if !content_factory_test {
        native_framework::native_trace_client::trace_begin(1 << 19, Some("StartShortcutServiceLifecycle"));
        let shortcut = match native_shortcut_service::ShortcutLifecycle::new(
            system_activity_thread.application_context(), system_device_config.clone()) {
            Ok(service) => service,
            Err(cause) => { pend_start_services_callback_failure(cause); return; },
        };
        if let Err(error) = system_service_manager.start_service(Arc::new(shortcut)) {
            pend_start_services_failure(error.into_init_task_error().exception().clone_failure()); return;
        }
        native_framework::native_trace_client::trace_end(1 << 19);
        native_framework::native_trace_client::trace_begin(1 << 19, Some("StartLauncherAppsService"));
        let launcher_apps = match native_launcher_apps_owner::LauncherAppsLifecycle::new(
            system_activity_thread.application_context(), package_installer.launcher_callback_target()) {
            Ok(service) => service,
            Err(cause) => { pend_start_services_callback_failure(cause); return; },
        };
        if let Err(error) = system_service_manager.start_service(Arc::new(launcher_apps)) {
            pend_start_services_failure(error.into_init_task_error().exception().clone_failure()); return;
        }
        native_framework::native_trace_client::trace_end(1 << 19);
    if let Some((device_policy_system_ready_runtime,
        device_policy, device_policy_role_client, device_policy_role_listener,
        device_policy_receiver)) = device_policy_boot_services {

    // SystemServer starts the Package-owned CrossProfileApps SystemService after USB and
    // before PackageManagerService.systemReady. Construction reads only the
    // already-live Package/User/Permission/AppOps/DPMS/AMS authorities. Activity launch remains
    // the explicit D04 edge and fails closed if an operation reaches it before ATMS migration.
    let cross_profile_apps =
        compose_native_cross_profile_apps(NativeCrossProfileAppsSystemServerDependencies {
            package: Arc::new(CrossProfileAppsPackageBridge::new(
                package_owner.cross_profile_apps_package_adapter(),
                native_user.authority(),
            )),
            users: Arc::new(CrossProfileAppsUserBridge::new(
                native_user.cross_profile_apps_user_projection(),
            )),
            permissions: Arc::new(CrossProfileAppsPermissionBridge::new(
                permission.cross_profile_apps_permission_projection(),
                system_activity_thread.application_context(),
            )),
            app_ops: Arc::new(CrossProfileAppsAppOpsBridge::new(
                appops.cross_profile_apps.clone(),
            )),
            device_policy: Arc::new(CrossProfileAppsDevicePolicyBridge::new(
                device_policy.cross_profile_apps_projection(),
            )),
            activity_manager: Arc::new(CrossProfileAppsActivityManagerBridge::new(
                cross_profile_apps_activity_manager,
            )),
            metrics: Arc::new(NativeCrossProfileAppsMetricsSource),
            activity_task_manager: CrossProfileAppsActivityTaskManagerBinding::UnavailableUntilD04,
        })
        .unwrap_or_else(|error| {
            fatal(format_args!("CrossProfileApps composition failed: {error}"))
        });
    let cross_profile_apps_binder = cross_profile_apps
        .release_binder_for_publication()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "CrossProfileApps Binder publication handoff failed: {error}"
            ))
        });
    native_framework::native_framework_service_manager::add_service(
        native_cross_profile_apps_owner::UnpublishedNativeCrossProfileAppsService::service_name(),
        cross_profile_apps_binder.as_binder(),
    )
    .unwrap_or_else(|error| fatal(format_args!("publishing crossprofileapps failed: {error}")));
    cross_profile_apps
        .mark_binder_published()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "CrossProfileApps Binder publication acknowledgement failed: {error}"
            ))
        });
    let cross_profile_apps_local = cross_profile_apps
        .release_local_service_for_publication()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "CrossProfileApps LocalServices handoff failed: {error}"
            ))
        });
    cross_profile_apps
        .mark_local_service_published()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "CrossProfileApps LocalServices publication acknowledgement failed: {error}"
            ))
        });

    // AppOps' systemReady reset path is the only CrossProfileApps local-service consumer reached
    // during the matched no-owner boot. DPMS selects Allowed/Default from its live resources and
    // delegates the mutation to this exact published endpoint. The managed-profile-removal
    // broadcast consumer is operation-scoped and remains unattached until that event is reached.
    let cross_profile_apps_reset = cross_profile_apps
        .app_ops_reset_local_service()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "CrossProfileApps AppOps-reset local lookup failed: {error}"
            ))
        })
        .unwrap_or_else(|| {
            fatal("published CrossProfileApps local service omitted AppOps reset endpoint")
        });
    device_policy
        .app_ops_management_adapter()
        .attach_cross_profile_apps(Arc::new(DevicePolicyAppOpsResetCrossProfileBridge::new(
            cross_profile_apps_reset,
        )))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "DevicePolicy CrossProfileApps AppOps-reset attachment failed: {error}"
            ))
        });

    // Retain the same original owners, Binder references and receiver/client lifetimes. This
    // tuple is only host lifetime bookkeeping, not a combined service or authority.
    Some((cross_profile_apps, cross_profile_apps_binder, cross_profile_apps_local,
        device_policy_system_ready_runtime, device_policy, device_policy_role_client,
        device_policy_role_listener, device_policy_receiver))
    } else { None }
    } else { None };

    if !core_diagnostic || system_ui_validation {
        let enabled = match slice::integration::feature_enabled(&system_activity_thread.application_context()) {
            Ok(enabled) => enabled,
            Err(original) => { pend_start_services_callback_failure(original); return; }
        };
        if enabled {
            native_framework::native_trace_client::trace_begin(1 << 19, Some("StartSliceManagerService"));
            let service = slice::integration::Lifecycle::new(Arc::clone(&system_activity_thread),
                Arc::clone(&package_owner), settings_consumers.integers());
            let started = system_service_manager.start_service(Arc::new(service));
            native_framework::native_trace_client::trace_end(1 << 19);
            if let Err(error) = started {
                pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
                return;
            }
        }
    }

    // The standalone StatsD SystemService executes from its original APEX, not a copy of the
    // service linked into this host. SystemServiceManager retains the image lifecycle and
    // dispatches its real phase-600/1000 callbacks in service-registration order; neither phase
    // is advanced here. The image owns concrete service construction and Binder publication.
    let stats_companion = match stats_companion_image_host::StatsCompanionLifecycle::new(
        Arc::clone(&system_activity_thread),
        system_device_config.clone(),
    ) {
        Ok(service) => service,
        Err(native_framework::native_activity_thread_runtime::ActivityThreadStartupError::Original(failure)) => {
            pend_start_services_callback_failure(failure);
            return;
        }
        Err(error) => fatal(format_args!("StatsCompanion APEX lifecycle failed: {error}")),
    };

    system_service_manager
        .start_service(Arc::new(stats_companion))
        .unwrap_or_else(|error| fatal(format_args!("StatsCompanion start failed: {error}")));

    // Original MakeLockSettingsServiceReady position, after service construction and before
    // 480. Catch only an actual original Throwable from the same queried Binder; unfinished
    // Native work or an opaque owner error is not a caught Throwable and cannot advance a phase.
    if core_diagnostic && lock_settings_binder.is_none() {
        fatal("CORE DIAGNOSTIC: LockSettings absent; recovery readiness not established");
    }
    if let Some(service) = &lock_settings_binder {
        if let Err(error) = service.system_ready() {
            match error.into_original_failure() {
                Ok(failure) => {
                    if let Err(report_failure) = ready_tail_integration::report_caught_failure(
                        "making Lock Settings Service ready", Box::new(failure),
                    ) {
                        pend_start_services_failure(report_failure.exception().clone_failure());
                        return;
                    }
                }
                Err(error) => fatal(format_args!("LockSettings systemReady: {error:?}; original Throwable unavailable or Native readiness unfinished")),
            }
        }
    }

    // AOSP dispatches 480/500 before constructing PermissionPolicy or invoking PMS.systemReady.
    // Keep original registration order; late services do not receive replayed earlier phases.
    if let Err(error) = system_service_manager
        .start_boot_phase(&mut startup_trace.timing, PHASE_LOCK_SETTINGS_READY) {
        pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
        return;
    }
    hsum_boot_user::create_and_init(&system_activity_thread.application_context())
        .unwrap_or_else(|error| fatal(format_args!("boot user initialization failed: {error}")));
    if let Err(error) = system_service_manager
        .start_boot_phase(&mut startup_trace.timing, PHASE_SYSTEM_SERVICES_READY) {
        pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
        return;
    }
    // Original MakeWindowManagerServiceReady after phase 500 and before PermissionPolicy.
    if let Err(failure) = startup_trace.timing.trace_begin("MakeWindowManagerServiceReady") {
        pend_start_services_callback_failure(failure);
        return;
    }
    if let Err(failure) = window_manager.system_ready() {
        if let Err(report_failure) = ready_tail_integration::report_caught_failure(
            "making Window Manager Service ready", Box::new(failure),
        ) {
            pend_start_services_failure(report_failure.exception().clone_failure());
            return;
        }
    }
    if let Err(failure) = startup_trace.timing.trace_end() {
        pend_start_services_callback_failure(failure);
        return;
    }
    if core_diagnostic {
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemServer",
            "CORE DIAGNOSTIC: phase 500 returned; entering original PermissionPolicy/PMS readiness; Window/Display/UI and other deferred services remain incomplete; NOT a completed Android boot");
    }

    // Attach PermissionPolicy's Package observer delivery only at its original late startup
    // position, after phases 480/500 and before PMS.systemReady. Retain the same receiver and
    // owner acknowledgement; registration is not a user-start or a replay of old phases.
    let permission_policy_broadcast_endpoint = package_owner
        .take_permission_policy_broadcast_delivery_endpoint()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package PermissionPolicy broadcast endpoint handoff failed: {error}"
            ))
        });
    let mut permission_policy_package_filter = IntentFilter::default();
    permission_policy_package_filter.add_action("android.intent.action.PACKAGE_ADDED");
    permission_policy_package_filter.add_action("android.intent.action.PACKAGE_CHANGED");
    permission_policy_package_filter.add_data_scheme("package");
    let (permission_policy_receiver, permission_policy_sticky) = system_activity_thread
        .register_receiver(
            Some(Box::new(PermissionPolicyPackageReceiver::new(
                permission_policy_broadcast_endpoint,
            ))),
            ReceiverRegistrationSpec {
                filter: permission_policy_package_filter,
                package_name: "android".to_owned(),
                feature_id: None,
                receiver_id: None,
                required_permission: None,
                user_id: -1,
                flags: 0,
            },
        )
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PermissionPolicy Package receiver registration failed: {error}"
            ))
        });
    if permission_policy_sticky.is_some() {
        fatal("PermissionPolicy Package registration unexpectedly returned a sticky broadcast");
    }
    let permission_policy_receiver = permission_policy_receiver.unwrap_or_else(|| {
        fatal("PermissionPolicy Package registration omitted its receiver handle")
    });
    package_owner
        .acknowledge_permission_policy_broadcast_delivery_attachment()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package PermissionPolicy broadcast attachment acknowledgement failed: {error}"
            ))
        });
    let permission_policy_context = system_activity_thread.application_context();
    let permission_policy_user_id = i32::try_from(permission_policy_context.user_id())
        .unwrap_or_else(|_| fatal("PermissionPolicy Context user ID overflow"));
    let permission_policy_package_manager = permission_policy_context.package_manager()
        .unwrap_or_else(|error| fatal(format_args!(
            "PermissionPolicy Context PackageManager construction failed: {error}"
        )))
        .unwrap_or_else(|| fatal("PermissionPolicy Context PackageManager is null"));
    let permission_policy =
        NativePermissionPolicyService::new(NativePermissionPolicyDependencies {
            package: Arc::new(PermissionPolicyPackageBridge::new(
                package_permission_policy_projection,
            )),
            package_manager: Arc::new(PermissionPolicyPackageManagerBridge::new(
                permission_policy_package_manager,
                permission_policy_user_id,
            )),
            users: Arc::new(PermissionPolicyUserBridge::new(
                native_user.permission_policy_user_projection(),
            )),
            permission: permission
                .permission_policy_permission_authority(&legacy_permission)
                .unwrap_or_else(|error| {
                    fatal(format_args!(
                        "PermissionPolicy Permission authority handoff failed: {error}"
                    ))
                }),
            appops: Arc::new(PermissionPolicyAppOpsBridge::new(
                appops.permission_policy.clone(),
            )),
            controller: Arc::new(PermissionPolicyControllerBridge::new(
                one_time_permission_controller_manager.permission_policy_projection(),
            )),
            device_config: Arc::new(PermissionPolicyDeviceConfigBridge(
                system_device_config.clone(),
            )),
            foreground_handler: foreground_thread.handler(),
            main_handler: runtime.main_handler(),
        }).unwrap_or_else(|error| fatal(format_args!("PermissionPolicy construction failed: {error}")));
    permission_policy
        .attach_setup_complete_authority(Arc::new(PermissionPolicySetupCompleteBridge {
            settings: settings_consumers.integers(),
            user_id: permission_policy_user_id,
        }))
        .unwrap_or_else(|error| fatal(format_args!(
            "PermissionPolicy Settings authority attachment failed: {error}"
        )));
    permission_policy
        .attach_storage_authority(Arc::new(PermissionPolicyStorageBridge(
            storage_manager.snapshot_adapter(),
        )))
        .unwrap_or_else(|error| fatal(format_args!(
            "PermissionPolicy Storage authority attachment failed: {error}"
        )));
    permission_policy
        .attach_activity_task_authority(Arc::new(PermissionPolicyActivityTaskBridge::new(
            Arc::clone(&activity_task_manager),
        )))
        .unwrap_or_else(|error| fatal(format_args!(
            "PermissionPolicy ATMS authority attachment failed: {error}"
        )));
    permission_policy
        .attach_activity_theme_source(Arc::new(PermissionPolicyAttributeCacheThemeSource))
        .unwrap_or_else(|error| fatal(format_args!(
            "PermissionPolicy Activity theme source attachment failed: {error}"
        )));
    let permission_policy_system_service: Arc<dyn SystemService> =
        Arc::new(PermissionPolicySystemService::new(
            permission.clone(),
            permission_policy,
            system_activity_thread.clone(),
        ));
    if !system_service_manager
        .start_service(permission_policy_system_service)
        .unwrap_or_else(|error| fatal(format_args!("starting PermissionPolicy failed: {error}")))
    {
        fatal("PermissionPolicy was already registered in SystemServiceManager");
    }
    let permission_policy_telephony = Arc::new(PermissionPolicyTelephonyCurrentPath::new(
        telephony_manager,
        system_activity_thread.application_context(),
        runtime.main_handler(),
    ));
    permission
        .attach_permission_policy_telephony_authority(permission_policy_telephony.clone())
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PermissionPolicy Telephony attachment failed: {error}"
            ))
        });

    // PMS sets mSystemReady, registers the same ContentObserver identity for both USER_ALL
    // Settings URIs on its existing PackageManager Handler, then invokes that callback once.
    // This is only the first reached PMS systemReady segment; the owner does not advance past
    // AppsFilter until its real DeviceConfig/PlatformCompat listeners are connected next.
    let package_system_ready_settings = package_owner
        .start_system_ready_settings(Arc::new(
            PackageSystemReadySettingsBridge::new(
                settings_consumers.system_server_settings(),
                Arc::clone(&system_content_service),
                package_manager_threads.package_handler.clone(),
                system_context_target_sdk,
            )
            .unwrap_or_else(|error| {
                fatal(format_args!(
                    "Package systemReady Settings bridge construction failed: {error}"
                ))
            }),
        ))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package systemReady Settings observation failed: {error}"
            ))
        });
    package_system_ready_settings
        .start_apps_filter(Arc::new(PackageSystemReadyAppsFilterBridge::new(
            system_device_config.clone(),
            foreground_thread.handler(),
            Arc::clone(&platform_compat),
        )))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package systemReady AppsFilter initialization failed: {error}"
            ))
        });
    package_system_ready_settings
        .finish_pre_settings_steps(&PackageSystemReadyCarrierAppsBridge::new(Arc::clone(
            &system_config,
        )))
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package pre-Settings systemReady steps failed: {error}"
            ))
        });

    package_system_ready_settings
        .clean_dangling_preferred_activities()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package Settings systemReady cleanup failed: {error}"
            ))
        });

    // PMS invokes User only after Settings preferred-activity cleanup. User acquires AppOps,
    // posts restrictions, registers both receivers on its own MainHandler, then marks ephemeral
    // users. The BackgroundThread handle is the existing process-shared android.bg endpoint.
    native_user
        .authority()
        .system_ready(
            &user_system_ready_integration::UserSystemReadyReceiverBridge::new(Arc::clone(
                &system_activity_thread,
            )),
            &activity_manager_runtime.background_handler(),
        )
        .unwrap_or_else(|error| fatal(format_args!("User systemReady failed: {error}")));

    let package_storage_manager = system_activity_thread.application_context()
        .storage_manager(system_activity_thread.main_executor())
        .unwrap_or_else(|error| fatal(format_args!("PMS StorageManager constructor: {error}")))
        .unwrap_or_else(|| fatal("PMS StorageManager is null"));
    package_system_ready_settings
        .register_storage_listener(&package_storage_manager)
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "Package Storage listener registration failed: {error}"
            ))
        });

    // Original PMS order: PackageInstaller, internal User/app reconciliation, then Permission.
    // The Package owner selects all upgrade users before granting through this same Permission
    // owner. Receiver and ModuleInfo effects still belong before final staged restore; this
    // prefix is not boot-verified.
    package_installer.on_system_ready().unwrap_or_else(|error| {
        fatal(format_args!("PackageInstaller systemReady failed: {error}"))
    });
    native_user.authority().reconcile_storage_users(None).unwrap_or_else(|error| {
        fatal(format_args!("Package systemReady user-directory reconciliation failed: {error}"))
    });
    package_owner.reconcile_storage_apps(None, native_package_installer::is_stage_name)
        .unwrap_or_else(|error| fatal(format_args!("Package app-directory reconciliation failed: {error}")));
    permission.system_ready()
        .unwrap_or_else(|error| fatal(format_args!("Permission systemReady failed: {error}")));
    package_system_ready_settings
        .finish_default_permission_grants(
            &native_user.snapshot_authority(),
            &package_system_ready_integration::PackageSystemReadyDefaultPermissionBridge::new(
                legacy_permission.clone(),
            ),
        )
        .unwrap_or_else(|error| {
            fatal(format_args!("Package default-permission systemReady failed: {error}"))
        });
    let _package_ready_overlay_receiver = package_system_ready_integration::register_ready_receivers(
        &system_activity_thread, &package_owner, Arc::clone(&package_system_ready_settings),
    ).unwrap_or_else(|error| fatal(format_args!("PMS systemReady receivers: {error}")));
    if let Err(failure) = package_owner.module_info_system_ready(&package_system_ready_integration::ModuleInfoContextBridge {
        thread: &system_activity_thread, context: &system_activity_thread.application_context(),
    }) {
        pend_start_services_callback_failure(failure);
        return;
    }
    let package_installer_is_device_upgrading = package_owner
        .role_legacy_package_adapter()
        .is_device_upgrading()
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PackageInstaller Package upgrade fact failed: {error}"
            ))
        });
    let package_installer_boot_completed =
        rustutils::system_properties::read_bool("sys.boot_completed", false).unwrap_or_else(
            |error| {
                fatal(format_args!(
                    "PackageInstaller sys.boot_completed read failed: {error}"
                ))
            },
        );
    package_installer
        .restore_and_apply_staged_sessions(StagedRestoreBootFacts {
            is_device_upgrading: package_installer_is_device_upgrading,
            boot_completed: package_installer_boot_completed,
        })
        .unwrap_or_else(|error| {
            fatal(format_args!(
                "PackageInstaller final staged restore failed: {error}"
            ))
        });

    let _pms_read_timeout_listener = package_system_ready_integration::register_read_timeout_invalidation(
        &system_device_config, &package_owner, Arc::clone(&package_system_ready_settings))
        .unwrap_or_else(|error| fatal(format_args!("PMS systemReady cache tail: {error}")));
    package_owner.schedule_system_ready_shared_library_prune(package_storage_manager)
        .unwrap_or_else(|error| fatal(format_args!("PMS shared-library prune schedule: {error}")));

    native_framework::native_trace_client::trace_begin(1 << 19, Some("MakeDisplayManagerServiceReady"));
    if let Err(original) = display_manager.system_ready(safe_mode) {
        let original = match original.downcast::<CallbackFailure>() {
            Ok(original) => *original,
            Err(original) => CallbackFailure::from_boxed(original),
        };
        if let Err(failure) = report_boot_original("making Display Manager Service ready", original) {
            pend_start_services_callback_failure(failure);
            return;
        }
    }
    native_framework::native_trace_client::trace_end(1 << 19);
    system_service_manager.set_safe_mode(safe_mode);

    native_framework::native_trace_client::trace_begin(1 << 19, Some("StartDeviceSpecificServices"));
    let boot_context = system_activity_thread.application_context();
    let device_services = boot_context
        .system_context_string_array(system_server_resource_ids::CONFIG_DEVICESPECIFICSYSTEMSERVICES)
        .unwrap_or_else(|error| fatal(format_args!("device-specific service Resources: {error}")));
    if !device_services.is_empty() {
        fatal(format_args!("configured device-specific owners need native construction: {device_services:?}"));
    }
    native_framework::native_trace_client::trace_end(1 << 19);

    native_framework::native_trace_client::trace_begin(1 << 19, Some("GameManagerService"));
    let game_manager = system_service_manager.start_service_factory(game_manager_integration::NAME, || {
        game_manager_integration::GameManagerLifecycle::construct(system_activity_thread.clone(),
            system_device_config.clone(), HandlerExecutor::new(&runtime.main_handler()),
            android_background_thread.executor())
    });
    native_framework::native_trace_client::trace_end(1 << 19);
    if let Err(error) = game_manager {
        pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
        return;
    }

    let uwb = boot_context.package_manager().and_then(|manager| {
        manager.ok_or_else(|| binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
            Some("PackageManager is null")))?.has_system_feature(Some("android.hardware.uwb"), 0)
    });
    match uwb {
        Ok(false) => {},
        Ok(true) => fatal("configured UwbService needs native construction"),
        Err(status) => {
            pend_start_services_callback_failure(native_framework::native_binder_failure_sdk::status_to_callback_failure(status));
            return;
        }
    }
    native_framework::native_trace_client::trace_begin(1 << 19, Some("StartBootPhaseDeviceSpecificServicesReady"));
    let phase = system_service_manager.start_boot_phase(&mut startup_trace.timing, PHASE_DEVICE_SPECIFIC_SERVICES_READY);
    native_framework::native_trace_client::trace_end(1 << 19);
    if let Err(error) = phase {
        pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
        return;
    }

    if core_diagnostic {
        // The original prune is asynchronous on PackageHandler, not a main-thread barrier.
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemServer",
            "CORE DIAGNOSTIC: PMS systemReady tail returned; PackageHandler prune queued; NOT completed Android boot");
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemServer",
            "CORE DIAGNOSTIC: WMS safe-mode detection, Display readiness and GameManager startup returned; phase520 reached");
        // Original unconditional AppSearchModule slot is after phase520/SafetyCenter.
        // This existing diagnostic continuation does not implement the omitted
        // SafetyCenter or normal pre/post520 services; do not claim normal boot.
        native_framework::native_trace_client::trace_begin(1 << 19, Some("AppSearchModule"));
        let storage_stats = Arc::new(|| {
            native_local_manager_registry::get_typed_manager::<
                dyn native_storage_stats_local::StorageStatsManagerLocal>(
                "com.android.server.usage.StorageStatsManagerLocal")
        });
        let contacts_register = Arc::new(|manager: Arc<
            native_appsearch_manager_service::contacts_indexer::ContactsIndexerLocalService>| {
            native_local_manager_registry::add_typed_manager(
                "com.android.server.appsearch.contactsindexer.ContactsIndexerManagerService$LocalService",
                manager).map_err(|error| native_framework::native_throwable_sdk::illegal_state_message(
                    Some(&error.to_string().to_utf16_vec())))
        });
        let mut appsearch_owner =
            native_appsearch_manager_service::AppSearchModuleLifecycle::new(
                system_activity_thread.application_context(), system_device_config.clone(),
                storage_stats, contacts_register);
        if core_diagnostic {
            appsearch_owner.defer_contacts_indexer_for_core_diagnostic();
        }
        let appsearch = AppSearchLifecycleSystemService { owner: appsearch_owner };
        if let Err(error) = system_service_manager.start_service(Arc::new(appsearch)) {
            pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
            return;
        }
        native_framework::native_trace_client::trace_end(1 << 19);
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemServer",
            "CORE DIAGNOSTIC: actual device-specific service array empty; phase520 and AppSearch startup returned; Contacts background work explicitly deferred, other post-520 services and AMS readiness unfinished; NOT completed Android boot");
        let diagnostic_telecom = rustutils::system_properties::read_bool(
            "ro.boot.native_core_diagnostic_telecom", false,
        ).unwrap_or_else(|error| fatal(format_args!(
            "diagnostic Telecom property read failed: {error}"
        ))) || diagnostic_ams_ready_requested;
        if diagnostic_telecom {
            let diagnostic_ams_ready = diagnostic_ams_ready_requested;
            if diagnostic_ams_ready {
                // Original final ConnectivityManager is selected before AMS.systemReady,
                // outside the later per-service Throwable catch; the same nullable cached
                // manager is then used by the goingCallback after phase550.
                let connectivity_manager = match
                    native_framework::native_context_sdk::Context::from_borrowed(
                        &system_context_sdk).connectivity_manager() {
                    Ok(manager) => manager,
                    Err(error) => {
                        pend_start_services_callback_failure(error.into_callback_failure());
                        return;
                    }
                };
                // Original synchronous goingCallback, invoked by AMS after UGM and the
                // PowerManagerInternal background check. No host-side readiness substitution.
                let diagnostic_ready = activity_manager_components
                    .system_ready_core_recovery_diagnostic(&mut system_service_manager, user_boot_integration,
                        &mut |manager, timing| {
                            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "SystemServer",
                                "Making services ready");
                            manager.start_boot_phase(timing, PHASE_ACTIVITY_MANAGER_READY)
                                .map_err(native_system_service::SystemServiceManagerError::into_init_task_error)?;
                            if let Err(error) = activity_manager_components
                                .start_observing_native_crashes() {
                                ready_tail_integration::report_caught_failure(
                                    "observing native crashes", Box::new(error))?;
                            }
                            // Java evaluates new AppOpsPolicy(mSystemContext) before invoking
                            // AMS.setAppOpsPolicy. Each original callback has its own catch;
                            // missing non-core Location in this diagnostic must report WTF,
                            // never install a substitute delegate or block the other callback.
                            let policy_result = (|| -> Result<(), String> {
                                native_appops_service::NativeAppOpsPolicyAttachment::initialize_class()
                                    .map_err(|error| error.to_string())?;
                                let dependencies = app_ops_policy_integration::context_dependencies(
                                    Arc::clone(&system_activity_thread), None, None)?;
                                let prepared = appops.check_ops_policy.prepare_dependencies(
                                    dependencies).map_err(|error| error.to_string())?;
                                activity_manager_components.set_app_ops_policy(&prepared)
                            })();
                            if let Err(error) = policy_result {
                                report_boot_wtf("registering app ops policy", &error);
                            }
                            // Original goingCallback order: NMS, NPMS initialization signal,
                            // CS, then NPMS waiting on that SAME signal. Independent diagnostic
                            // deferrals do not defer these required owners or synthesize readiness.
                            if let Some(owner) = &network_management {
                                if let Err(error) = owner.system_ready() {
                                    ready_tail_integration::report_caught_failure(
                                        "making Network Managment Service ready", error)?;
                                }
                            }
                            // Unlike the surrounding systemReady calls, AOSP does not catch
                            // failure from networkScoreAndNetworkManagementServiceReady.
                            let network_policy_ready_signal = match &network_policy {
                                Some(owner) => Some(owner
                                    .network_score_and_network_management_service_ready()
                                    .map_err(|error| native_system_service::SystemServerInitTaskError::
                                        from_callback_failure(error.to_string(), error))?),
                                None => None,
                            };
                            if let Some(manager) = &connectivity_manager {
                                if let Err(error) = manager.system_ready() {
                                    ready_tail_integration::report_caught_failure(
                                        "making Connectivity Service ready", Box::new(error.into_callback_failure()))?;
                                }
                            }
                            if let (Some(owner), Some(signal)) =
                                (&network_policy, &network_policy_ready_signal) {
                                if let Err(error) = owner.system_ready(signal) {
                                    ready_tail_integration::report_caught_failure(
                                        "making Network Policy Service ready", Box::new(error))?;
                                }
                            }
                            // Core recovery defers non-core WebView/VPN/VCN. Retain PMS's
                            // actual init-pool future and wait outside its owner locks.
                            package_owner.wait_for_app_data_prepared()?;
                            // Original post-Package/WebView wait slot. WebView is explicitly
                            // deferred only in this core diagnostic; every registered service
                            // receives its real callback in SystemServiceManager order.
                            manager.start_boot_phase(timing,
                                native_system_service::PHASE_THIRD_PARTY_APPS_CAN_START)
                                .map_err(native_system_service::SystemServiceManagerError::into_init_task_error)?;
                            ready_tail_integration::core_recovery_tail(&system_activity_thread,
                                &input_manager, &system_device_config,
                                &telephony_registry, &incremental_service)
                        }, &mut startup_trace.timing);
                match diagnostic_ready {
                    Err(native_activity_manager_service::boot_finalization::
                        ActivityManagerBootLifecycleError::StartHome(error))
                    | Err(native_activity_manager_service::boot_finalization::
                        ActivityManagerBootLifecycleError::ShowSystemReadyDialogs(error))
                    | Err(native_activity_manager_service::boot_finalization::
                        ActivityManagerBootLifecycleError::PostBootFailed(error))
                    | Err(native_activity_manager_service::boot_finalization::
                        ActivityManagerBootLifecycleError::PersistentStartupFailed(error))
                    | Err(native_activity_manager_service::boot_finalization::
                        ActivityManagerBootLifecycleError::SystemReadyTailFailed(error)) => {
                            pend_start_services_callback_failure(error);
                            return;
                        }
                    Err(native_activity_manager_service::boot_finalization::
                        ActivityManagerBootLifecycleError::GoingCallback(error))
                    | Err(native_activity_manager_service::boot_finalization::
                        ActivityManagerBootLifecycleError::UserStarting(error))
                        if !error.exception().is_normal() => {
                            // The launcher completes the original Thread uncaught/exit path
                            // after this entry returns. Retain the producer's actual Throwable.
                            pend_start_services_failure(error.exception().clone_failure());
                            return;
                        }
                    Err(error) => fatal(format_args!(
                        "diagnostic AMS systemReady failed: {error}"
                    )),
                    // The original synchronous AMS tail has returned; queued Home and
                    // lifecycle work is still driven by this same process main Looper.
                    Ok(()) => {}
                }
            } else {
                // Retained user-authorized standalone Telecom diagnostic, not AMS readiness.
                if let Err(error) = system_service_manager.start_boot_phase(&mut startup_trace.timing, PHASE_ACTIVITY_MANAGER_READY) {
                    pend_start_services_failure(error.into_init_task_error().exception().clone_failure());
                    return;
                }
            }
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "SystemServer",
                "CORE DIAGNOSTIC: selected synchronous service startup returned; subsequent lifecycle work uses the main Looper; NOT normal boot, Sync account refresh or readiness");
        }
        // All synchronous service registrations and original system-user starting callbacks
        // above have used this very manager. Retain it for later Handler/FgThread lifecycle
        // calls without cloning its service/TargetUser state or locking across callbacks.
        let system_service_manager = Arc::new(system_service_manager);
        let user_unlock_bridge = Arc::new(ActivityManagerUserUnlockBridge {
                // SystemServer's own mSystemServiceManager and this outgoing bridge
                // retain the same original manager through the subsequent main loop.
                services: Arc::clone(&system_service_manager),
                users: native_user.authority(),
                activity_tasks: Arc::clone(&activity_task_manager),
                packages: package_owner.snapshot_authority(),
                activity_thread: Arc::clone(&system_activity_thread),
                query_restart_receivers: Mutex::new(Vec::new()),
            });
        activity_manager_components.users().attach_unlock_effects(user_unlock_bridge.clone())
            .unwrap_or_else(|error| fatal(format_args!(
                "UserController shared lifecycle attachment failed: {error}")));
        let query_restart = Arc::new(
            native_activity_manager_service::query_package_restart::ActivityManagerQueryPackageRestart::new(
                activity_manager_processes.processes(),
                activity_manager_components.services(),
                activity_manager_components.broadcasts(),
                activity_manager_components.content_providers(),
                activity_manager_components.pending_intents(),
                ams_activity_task_internal,
                ams_uri_grants_internal));
        activity_manager_boot_lifecycle.attach_finalization(
            native_activity_manager_service::boot_finalization::ActivityManagerBootFinalizationDependencies {
                checkpoint: user_unlock_bridge.clone(),
                power: user_unlock_bridge.clone(),
                boot_phase: user_unlock_bridge.clone(),
                query_restart_registration: user_unlock_bridge,
                query_restart_check: query_restart,
            }).unwrap_or_else(|error| fatal(format_args!(
                "AMS boot finalization attachment failed: {error}")));
        if system_ui_validation {
            // The original AMS systemReady/goingCallback and system-user
            // startup have returned. LSS and WMS remain the same owners.
            native_framework::native_trace_client::trace_begin(1 << 19, Some("ThirdPartyAppsStartLockSettings"));
            let ready = lock_settings.on_third_party_apps_started();
            native_framework::native_trace_client::trace_end(1 << 19);
            if let Err(original) = ready {
                pend_start_services_callback_failure(original);
                return;
            }
            let context = native_framework::native_context_sdk::Context::from_borrowed(&system_context_sdk);
            if let Err(original) = start_system_ui(&context, window_manager.as_ref()) {
                pend_start_services_callback_failure(original);
                return;
            }
        }
        // Original updateWatchdogTimeout follows selected synchronous services and keeps
        // the default timeout throughout their startup. This remains inside StartServices.
        native_framework::native_trace_client::trace_begin(1 << 19, Some("UpdateWatchdogTimeout"));
        let _watchdog_settings_observer = match watchdog_integration::register_settings_observer(
            Arc::clone(watchdog.as_ref().expect("Watchdog started before services")),
            native_framework::native_context_sdk::Context::from_borrowed(&system_context_sdk)) {
            Ok(observer) => observer,
            Err(original) => {
                pend_start_services_callback_failure(original);
                return;
            }
        };
        native_framework::native_trace_client::trace_end(1 << 19);
        // These are outside the original StartServices catch, before Looper.loop.
        if let Err(failure) = startup_trace.finish() {
            pend_run_tail_callback_failure(failure);
            return;
        }
        if let Err(failure) = install_system_server_vm_defaults().and_then(|()|
            report_system_server_ready_elapsed(
                &system_service_manager, &package_owner.snapshot_authority())) {
            pend_run_tail_callback_failure(failure);
            return;
        }
        let result = runtime.run();
        receiver_graph_owner.retire();
        match result {
            Err(native_framework::native_handler_runtime::LooperError::CallbackFailed(failure)) => {
                pend_run_tail_callback_failure(failure);
                return;
            }
            Err(error) => fatal(format_args!("diagnostic main Looper failed: {error}")),
            Ok(()) => {
                // Original SystemServer.run971 throws only after Looper.loop returns.
                let message: Vec<u16> = "Main thread loop unexpectedly exited".to_utf16_vec();
                pend_run_tail_callback_failure(
                    native_framework::native_throwable_sdk::runtime_exception_message(Some(&message)));
                return;
            }
        }
    }

    // SafetyCenter is the next unconditional original service after phase 520.
    if !core_diagnostic {
        fatal("SystemServer post-520 service ordering is unfinished at SafetyCenterService");
    }

    // Remaining owner construction/publication is added only when each D01-D03 authority has its
    // real dependencies. Until that graph is complete this process publishes no boot readiness
    // and the stage image remains gated. Keep both PlatformCompat Binder implementations alive
    // for the lifetime of the process main loop.
    let _platform_compat_composition = platform_compat_composition;
    let _system_service_manager = system_service_manager;
    let _system_server_init_pool = system_server_init_pool;
    let _activity_manager_runtime = activity_manager_runtime;
    let _display_thread = display_thread;
    let _activity_task_manager = activity_task_manager;
    let _android_background_thread = android_background_thread;
    let _watchdog_reboot_receiver = watchdog_reboot_receiver;
    let _installer = installer;
    let _data_loader_manager = data_loader_manager;
    let _data_loader_manager_binder = data_loader_manager_binder;
    let _data_loader_manager_client = data_loader_manager_client;
    let _incremental_service = incremental_service;
    let _incremental_service_handle = incremental_service_handle;
    let _incremental_stage_cleanup = incremental_stage_cleanup;
    let _incremental_package_native_library_effects = incremental_package_native_library_effects;
    let _android_io_thread = android_io_thread;
    let _activity_manager_processes = activity_manager_processes;
    let _activity_manager_components = activity_manager_components;
    let _activity_manager_binders = activity_manager_binders;
    let _domain_verification = domain_verification;
    let _domain_activity_manager_effects = domain_activity_manager_effects;
    let _package_manager_threads = package_manager_threads;
    let _package_system_ready_settings = package_system_ready_settings;
    let _package_binder = package_binder;
    let _package_native_binder = package_native_binder;
    let _package_owner = package_owner;
    let _package_install_seinfo_source = package_install_seinfo_source;
    let _package_install_post_commit_facts = package_install_post_commit_facts;
    let _system_device_config_client = system_device_config_client;
    let _backup_install_restore_authority = backup_install_restore_authority;
    let _package_post_restore_gate = package_post_restore_gate;
    let _package_backup_restore = package_backup_restore;
    let _backup_transport_trust_facts = backup_transport_trust_facts;
    let _native_user = native_user;
    let _user_activity_manager = user_activity_manager;
    let _user_restriction_effects = user_restriction_effects;
    let _user_voice_interaction = user_voice_interaction;
    let _system_activity_thread = system_activity_thread;
    let _system_application_join_key = system_application_join_key;
    let _foreground_thread = foreground_thread;
    let _permission_controller_route = permission_controller_route;
    let _one_time_permission_controller_manager = one_time_permission_controller_manager;
    let _permission_timeout_sink = permission_timeout_sink;
    let _permission = permission;
    let _legacy_permission = legacy_permission;
    let _permission_private_binders = permission_private_binders;
    let _permission_controller_process_binders = permission_controller_process_binders;
    let _permission_public_binders = permission_public_binders;
    let _appops_permission_source = appops_permission_source;
    let _appops = appops;
    let _settings_consumers = settings_consumers;
    let _package_installer_install_volume_storage = package_installer_install_volume_storage;
    let _package_installer_stage_authority = package_installer_stage_authority;
    let _package_installer = package_installer;
    let _package_installer_package_attachment = package_installer_package_attachment;
    let _staging_manager = staging_manager;
    let _staging_package_installer = staging_package_installer;
    let _permission_policy_receiver: NativeRegisteredReceiver = permission_policy_receiver;
    let _permission_policy_telephony = permission_policy_telephony;
    let _role_controller_route = role_controller_route;
    let _role_local_manager = role_local_manager;
    let _role_user_receiver: NativeRegisteredReceiver = role_user_receiver;
    let _role_package_receiver: NativeRegisteredReceiver = role_package_receiver;
    let _role = role;
    let _role_binder = role_binder;
    let _account = account;
    let _account_local_service = account_local_service;
    let _account_package_removed_receiver: NativeRegisteredReceiver =
        account_package_removed_receiver;
    let _account_user_removed_receiver: NativeRegisteredReceiver = account_user_removed_receiver;
    let _account_package_monitor_receiver: NativeRegisteredReceiver =
        account_package_monitor_receiver;
    let _account_authenticator_package_receiver: NativeRegisteredReceiver =
        account_authenticator_package_receiver;
    let _account_authenticator_external_receiver: NativeRegisteredReceiver =
        account_authenticator_external_receiver;
    let _account_authenticator_user_removed_receiver: NativeRegisteredReceiver =
        account_authenticator_user_removed_receiver;
    let _package_permission_controller_binder = package_permission_controller_binder;
    let _role_permission_controller_binder = role_permission_controller_binder;
    let _storage_manager = storage_manager;
    let _storage_session_controller = storage_session_controller;
    let _external_storage_reset_failure_killer = external_storage_reset_failure_killer;
    let result = runtime.run();
    receiver_graph_owner.retire();
    result.unwrap_or_else(|error| fatal(format_args!("main Looper failed: {error}")));
    fatal("main Looper returned")
}
/// AMS.noteUidProcessState first calls its original BatteryStatsService instance while holding
/// AMS's process transition lock. This adapter owns no UID state and adds no callback queue.
struct ActivityManagerBatteryUidProcessEffects(Arc<NativeBatteryStatsDeviceIdleOwner>);

#[derive(Debug)]
struct BatteryUidProcessStateFailure(String);

impl std::fmt::Display for BatteryUidProcessStateFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for BatteryUidProcessStateFailure {}

impl native_activity_manager_runtime::process::ProcessUidBatteryEffects
    for ActivityManagerBatteryUidProcessEffects
{
    fn note_uid_process_state(&self, uid: i32, state: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.0.note_uid_process_state(uid, state).map_err(|message|
            native_framework::native_handler_runtime::CallbackFailure::new(
                BatteryUidProcessStateFailure(message)))
    }
    fn note_foreground_event(&self, code: i32, package: &str, uid: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.0.note_event(code, Some(package), uid)
            .map_err(native_battery_stats_device_idle::alarm_failure_into_callback)
    }
}
