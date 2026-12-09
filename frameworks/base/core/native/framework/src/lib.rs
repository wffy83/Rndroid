// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Link root for the selected Native implementation of the original framework.jar artifact.
//!
//! Original owners retain their states, locks and lifecycles. Platform artifacts built
//! together with Framework can call the public Rust interfaces. Application images
//! use SDK C operations and owner-specific Binder wire.

// Keep the original C SDK version contract among this artifact's compiler inputs.
#![doc = include_str!("../framework_binder_dispatch.version.map")]
#![recursion_limit = "256"]

#[cfg(native_framework_libcore)]
#[path = "../../country_detector/src/abi.rs"]
mod native_country_detector_abi;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/thread_pool_executor/src/abi.rs"]
mod native_thread_pool_executor_abi;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/regex/src/pattern_abi.rs"]
mod native_regex_abi;

#[cfg(target_os = "android")]
#[path = "../../../../../../libcore/ojluni/native/abstract_queued_synchronizer/src/lib.rs"]
mod native_aqs_exclusive;
#[path = "../../../../../../libcore/ojluni/native/array_list/src/lib.rs"]
pub mod native_array_list;
#[path = "../../../../../../libcore/ojluni/native/arrays/src/lib.rs"]
pub mod native_arrays;
#[path = "../../../../../../libcore/ojluni/native/arrays_support/src/lib.rs"]
mod native_arrays_support;
#[path = "../../../../../../libcore/ojluni/native/buffered_input_stream/src/abi.rs"]
mod native_buffered_input_stream_abi;
#[path = "../../../../../../libcore/ojluni/native/buffered_writer/src/owner.rs"]
mod native_buffered_writer;
#[path = "../../../../../../libcore/ojluni/native/arrays/src/byte_array_storage.rs"]
pub mod native_byte_array_storage;
#[cfg(not(native_framework_libcore))]
#[path = "../../../../../../libcore/ojluni/native/byte/src/sdk.rs"]
mod native_byte_parse_client;
#[cfg(not(native_framework_libcore))]
#[path = "../../../../../../libcore/libart/native/case_mapper/src/abi.rs"]
mod native_case_mapper_abi;
#[path = "../../../../../../libcore/ojluni/native/arrays/src/char_array_storage.rs"]
mod native_char_array_storage;
#[path = "../../../../../../libcore/ojluni/native/character/src/lib.rs"]
pub mod native_character_client;
#[path = "../../../../../../libcore/ojluni/native/charset_decoder/src/lib.rs"]
pub mod native_charset_decoder;
#[path = "../../../../../../libcore/ojluni/native/charset_encoder/src/lib.rs"]
pub mod native_charset_encoder;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../external/icu/android_icu4j/libcore_bridge/src/rust/charset_encoder/src/owner.rs"]
mod native_icu_charset_encoder_owner;
#[path = "../../../../../../libcore/dalvik/native/close_guard/src/abi.rs"]
mod native_close_guard_abi;
#[path = "../../../../../../libcore/luni/native/decimal_format_data/src/abi.rs"]
mod native_decimal_format_data_abi;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/executors/src/owner.rs"]
mod native_default_thread_factory;
#[cfg(not(native_framework_libcore))]
extern crate native_default_thread_factory;
#[path = "../../../../../../libcore/ojluni/native/byte_buffer/src/owner.rs"]
pub mod native_direct_buffer_owner;
#[path = "../../activity_task_manager/src/display_area_organizer_sdk.rs"]
mod native_display_area_organizer_sdk;
#[path = "../../display_change/src/sdk_client.rs"]
mod native_display_change_sdk;
#[path = "../../display_window_insets/src/sdk.rs"]
mod native_display_window_insets_sdk;
#[path = "../../display_window_listener/src/sdk.rs"]
mod native_display_window_listener_sdk;
#[path = "../../../../../../libcore/ojluni/native/file_channel/src/abi.rs"]
mod native_file_channel_abi;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/file_descriptor/src/abi.rs"]
mod native_file_descriptor_abi;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/file_output_stream/src/abi.rs"]
mod native_file_output_stream_abi;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/luni/native/io_utils/src/input_abi.rs"]
mod native_io_utils_input_abi;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/unix_file_system/src/abi.rs"]
mod native_unix_file_system_abi;
#[path = "../../../../../../libcore/ojluni/native/file_channel/src/native_thread_set.rs"]
mod native_file_channel_threads;
#[path = "../../../../../../libcore/ojluni/native/file_descriptor/src/owner.rs"]
pub mod native_file_descriptor;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/luni/native/block_guard_os/src/socket_client.rs"]
pub mod native_socket;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/network_interface/src/owner.rs"]
pub mod native_network_interface;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/locale/src/lib.rs"]
mod native_locale_value;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/locale/src/runtime.rs"]
mod native_core_locale;

/// Constructs the original Locale from UTF-16 components on the platform owner.
pub fn locale_value_from_parts(language: &[u16], country: &[u16], variant: &[u16])
    -> native_locale_client::LocaleValue {
    #[cfg(native_framework_libcore)]
    {
        let value = native_core_locale::locale_from_parts(language, country, variant);
        // This handle transfers one owned reference from the original Locale owner.
        unsafe { native_locale_client::LocaleValue::from_owned(
            native_locale_value::Locale::into_owned_handle(value)) }
    }
    #[cfg(not(native_framework_libcore))]
    {
        native_locale_client::LocaleValue::from_parts(language, country, variant)
    }
}
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/system/src/property_init.rs"]
mod native_system_property_init;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/system/src/property_init_abi.rs"]
mod native_system_property_init_abi;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/libart/native/system_properties/src/lib.rs"]
mod native_android_hardcoded_system_properties;
#[path = "../../../../../../libcore/ojluni/native/file/src/client.rs"]
mod native_file_system_client;
#[path = "../../file_utils/src/modes.rs"]
mod native_file_utils_modes;
#[path = "../../../../../../libcore/ojluni/native/file_writer/src/owner.rs"]
mod native_file_writer_owner;
#[path = "../../../../../../libcore/ojluni/native/file_writer/src/stream.rs"]
pub mod native_file_writer;
#[cfg(not(native_framework_libcore))]
#[path = "../../../../../../libcore/ojluni/native/floating_decimal/src/typed_client.rs"]
mod native_float_parse_client;
#[path = "../../../../../../libcore/ojluni/native/floating_decimal/src/lib.rs"]
pub mod native_floating_decimal;
#[path = "../../resources/src/font_scale_converter.rs"]
mod native_font_scale_converter;
#[path = "../../../../../../libcore/ojluni/native/formatter/src/lib.rs"]
mod native_formatter_strings;
#[path = "../../../../../../libcore/ojluni/native/future_task/src/owner.rs"]
pub mod native_future_task;
#[path = "../../../../graphics/native/drawable/src/resource_ids.rs"]
mod native_graphics_drawable_r;
#[path = "../../../../graphics/native/pixel_format/src/lib.rs"]
mod native_graphics_pixel_format;
#[path = "../../graphics_point/src/sdk.rs"]
mod native_graphics_point_sdk;
#[path = "../../../../../../libcore/ojluni/native/gregorian_calendar/src/client.rs"]
mod native_gregorian_calendar_client;
#[path = "../../../../graphics/native/icon/src/sdk.rs"]
mod native_icon_sdk;
#[path = "../../../../../../libcore/ojluni/native/inflater/src/abi.rs"]
mod native_inflater_abi;
#[path = "../../input_event_receiver/src/sdk.rs"]
mod native_input_event_receiver_sdk;
#[path = "../../inputmethodservice/src/service_client.rs"]
mod native_input_method_service_client;
#[path = "../../inputmethodservice/src/insets_client.rs"]
pub mod native_input_method_service_insets_client;
#[path = "../../input_monitor/src/sdk.rs"]
mod native_input_monitor_sdk;
#[path = "../../insets_source_control/src/sdk_client.rs"]
mod native_insets_source_control_sdk;
#[path = "../../../../../../libcore/ojluni/native/hash_map/src/lib.rs"]
pub mod native_integer_hash_map;
#[path = "../../../../../../libcore/ojluni/native/integer/src/sdk_owner.rs"]
pub mod native_integer_sdk_owner;
#[path = "../../../../../../libcore/ojluni/native/jar_file/src/abi.rs"]
mod native_jar_file_abi;
#[path = "../../../../../../libcore/ojluni/native/object/src/lib.rs"]
pub mod native_java_lang_object;
#[path = "../../../../../../libcore/ojluni/native/math/src/lib.rs"]
pub mod native_java_math;
#[path = "../../../../../../libcore/ojluni/native/math/src/sdk.rs"]
mod native_java_math_sdk;
#[path = "../../../../../../libcore/ojluni/native/random/src/abi.rs"]
mod native_java_random_abi;
#[path = "../../../../../../libcore/ojluni/native/random/src/client.rs"]
mod native_java_random_client;
#[path = "../../../../../../libcore/ojluni/native/java_time/src/lib.rs"]
pub mod native_java_time;
#[path = "../../../../../../libcore/json/native/src/sdk.rs"]
mod native_json_sdk;
#[path = "../../../../../../libcore/json/native/src/sdk_abi.rs"]
mod native_json_sdk_abi;
#[path = "../../key_event/src/client.rs"]
mod native_key_event_client;
#[path = "../../../../../../libcore/ojluni/native/linked_blocking_queue/src/owner.rs"]
mod native_linked_blocking_queue;
/// Original ReentrantLock owner shared by Framework and platform Rust consumers.
#[path = "../../../../../../libcore/ojluni/native/reentrant_lock/src/owner.rs"]
pub mod native_reentrant_lock;
#[path = "../../../../../../libcore/luni/native/locale_data/src/client.rs"]
mod native_locale_data_client;
#[path = "../../../../../../libcore/ojluni/native/long/src/sdk_owner.rs"]
pub mod native_long_sdk_owner;
/// Original Long primitive conversions shared by both platform products.
#[path = "../../../../../../libcore/ojluni/native/long/src/lib.rs"]
pub mod native_long;
#[path = "../../../../../../libcore/ojluni/native/data_input_stream/src/modified_utf8.rs"]
mod native_modified_utf8;
#[path = "../../motion_event/src/client.rs"]
mod native_motion_event_client;
#[path = "../../parcel/src/value_io.rs"]
mod native_parcel_value_io;
#[path = "../../pinned_task_listener/src/sdk.rs"]
mod native_pinned_task_listener_sdk;
#[path = "../../process/src/priority_error.rs"]
mod native_process_priority_error;
#[path = "../../../../../../libcore/ojluni/native/properties/src/abi.rs"]
mod native_properties_abi;
#[path = "../../protolog/src/base_sdk.rs"]
mod native_protolog_base_sdk;
#[path = "../../remote_action/src/sdk.rs"]
mod native_remote_action_sdk;
#[path = "../../../../../../libcore/dalvik/native/runtime_hooks/src/abi.rs"]
mod native_runtime_hooks_abi;
#[cfg(not(native_framework_libcore))]
#[path = "../../../../../../libcore/ojluni/native/short/src/sdk.rs"]
mod native_short_parse_client;
#[path = "../../size/src/sdk.rs"]
mod native_size_sdk;
#[path = "../../slice/src/abi.rs"]
mod native_slice_abi;
#[path = "../../state_set/src/sdk.rs"]
mod native_state_set_sdk;
#[path = "../../../../../../libcore/ojluni/native/static_property/src/abi.rs"]
mod native_static_property_abi;
#[path = "../../../../../../libcore/ojluni/native/string_builder/src/lib.rs"]
pub mod native_string_builder;
#[path = "../../../../../../libcore/ojluni/native/string_writer/src/owner.rs"]
pub mod native_string_writer;
#[path = "../../../../../../libcore/ojluni/native/cleaner/src/lib.rs"]
pub mod native_sun_misc_cleaner;
#[path = "../../surface_control/src/reparent_state.rs"]
mod native_surface_control_reparent_state;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/synchronous_queue/src/owner.rs"]
mod native_synchronous_queue;
#[cfg(not(native_framework_libcore))]
#[path = "../../../../../../libcore/ojluni/native/synchronous_queue/src/client.rs"]
mod native_synchronous_queue_client;
#[path = "../../../../../../libcore/ojluni/native/system/src/environment.rs"]
mod native_system_environment;
#[path = "../../system_gesture_exclusion_listener/src/abi.rs"]
mod native_system_gesture_exclusion_listener_abi;
#[path = "../../../../../../libcore/ojluni/native/system/src/output.rs"]
mod native_system_output;
#[path = "../../system_properties/src/read_sdk.rs"]
mod native_system_properties_read_sdk;
#[path = "../../../../../../libcore/ojluni/native/system/src/properties.rs"]
mod native_system_property_object;
pub use native_system_property_object::set_property as set_system_property;
#[path = "../../../../../../libcore/ojluni/native/system/src/properties_abi.rs"]
mod native_system_property_object_abi;
#[path = "../../activity_task_manager/src/task_organizer_sdk.rs"]
mod native_task_organizer_sdk;
#[path = "../../activity_task_manager/src/task_snapshot_sdk.rs"]
mod native_task_snapshot_sdk;
#[path = "../../activity_task_manager/src/task_stack_listener_sdk.rs"]
mod native_task_stack_listener_sdk;
#[path = "../../../../../../libcore/ojluni/native/thread/src/owner.rs"]
pub mod native_thread;
#[path = "../../../../../../libcore/ojluni/native/thread_pool_executor/src/owner.rs"]
pub mod native_thread_pool_executor;
#[path = "../../../../../../libcore/ojluni/native/throwable/src/sdk_owner.rs"]
pub mod native_throwable_sdk_owner;
#[path = "../../../../../../libcore/ojluni/native/throwable/src/text.rs"]
pub mod native_throwable_text;
#[path = "../../activity_task_manager/src/transition_player_sdk.rs"]
mod native_transition_player_sdk;
/// Original VMRuntime compatibility fields observed by the platform.
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/libart/native/vm_runtime/src/owner.rs"]
pub mod native_vm_runtime;
/// Compatibility fields from the reference device provider.
#[cfg(not(native_framework_libcore))]
#[path = "../../../../../../libcore/libart/native/vm_runtime/src/client.rs"]
pub mod native_vm_runtime;
#[path = "../../window_manager/src/service_sdk.rs"]
mod native_window_manager_service_sdk;
#[path = "../../window_session/src/sdk.rs"]
mod native_window_session_sdk;
#[path = "../../../../../../libcore/ojluni/native/zip_coder/src/abi.rs"]
mod native_zip_coder_abi;
#[path = "../../../../../../libcore/ojluni/native/zip_file/src/abi.rs"]
mod native_zip_file_abi;
#[path = "../../../../../../libcore/dalvik/native/zip_path_validator/src/abi.rs"]
mod native_zip_path_validator_abi;

#[path = "../../../../../../libcore/native/artifact/core_oj/src/lib.rs"]
pub mod native_core_oj;

#[cfg(native_framework_libcore)]
pub use native_core_oj::native_core_libart::native_errno_exception_message::ErrnoException;
#[cfg(not(native_framework_libcore))]
pub use native_errno_exception_message::ErrnoException;

mod binder_wire {
    include!(concat!(env!("OUT_DIR"), "/framework_binder_wire.rs"));
}

#[cfg(native_core_print_stream)]
#[path = "../../application_error_report/src/crash_info.rs"]
mod native_application_error_report_crash_info;
#[path = "../../../../graphics/native/font_list_parser/src/lib.rs"]
mod native_font_list_parser;
#[path = "../../../../graphics/native/font/src/lib.rs"]
mod native_graphics_font;
#[path = "../../../../graphics/native/font_family/src/lib.rs"]
mod native_graphics_font_family;
#[path = "../../handler/src/thread_internal.rs"]
mod native_handler_thread_internal;
#[path = "../../log/src/lines.rs"]
mod native_log_lines;
#[path = "../../../../../libs/net/common/native/permission_utils/src/lib.rs"]
mod native_network_permission_utils;
#[path = "../../result_receiver/src/lib.rs"]
mod native_result_receiver;
#[path = "../../../../../../packages/modules/Permission/service/native/role/src/client.rs"]
pub mod native_role_client;
#[path = "../../../../../../packages/modules/Permission/service/native/role/src/controller.rs"]
pub mod native_role_controller_manager;

#[path = "../../slice_manager/src/parcel.rs"]
mod native_slice_manager_parcel;

#[path = "../../../../../../libcore/dalvik/native/app_specialization_hooks/src/lib.rs"]
mod native_app_specialization_hooks;
#[path = "../../../../../../packages/modules/RuntimeI18n/apex/native/app_specialization/src/owner.rs"]
mod native_i18n_app_specialization;

#[path = "../../activity_info/src/package_query.rs"]
mod native_activity_info_query_owner;
#[path = "../../base_surface_holder/src/lib.rs"]
mod native_base_surface_holder;
#[path = "../../compatibility_info/src/translator.rs"]
mod native_compatibility_info_translator;
#[path = "../../dynamic_animation/src/lib.rs"]
mod native_dynamic_animation;
#[path = "../../handler_caller/src/lib.rs"]
mod native_handler_caller;
#[path = "../../activitythread/src/loaded_package_resource_assets.rs"]
mod native_loaded_apk_resource_assets;
#[path = "../../util_primitives/src/rotation_utils.rs"]
mod native_rotation_utils;
#[path = "../../../../telephony/native/manager/src/notify_user_activity.rs"]
mod native_telephony_manager_notify;
#[path = "../../window/src/content_insets.rs"]
mod native_window_content_insets;
#[path = "../../window_insets_animation/src/lib.rs"]
mod native_window_insets_animation;

#[path = "../../sync_rt_surface_transaction_applier/src/lib.rs"]
mod native_sync_rt_surface_transaction_applier;

#[path = "../../toolbar/src/lib.rs"]
mod native_toolbar;

#[path = "../../window_context/src/lib.rs"]
mod native_window_context;

#[path = "../../screen_decorations_utils/src/lib.rs"]
mod native_screen_decorations_utils;
#[path = "../../package_manager/src/signature_bytes.rs"]
mod native_signature_bytes;

#[path = "../../../../../../libcore/ojluni/native/system/src/output_init.rs"]
mod native_system_output_init;

// Original libcore object, process and TLS owners in this device artifact.
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/system/src/input.rs"]
mod native_system_input;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/luni/native/icu/src/time_zone.rs"]
mod native_libcore_icu;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/properties/src/owner.rs"]
mod native_properties;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/java_time/src/sdk_owner.rs"]
mod native_java_time_sdk_owner;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/boolean/src/lib.rs"]
mod native_boolean;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/file/src/owner.rs"]
mod native_file_system;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/array_blocking_queue/src/owner.rs"]
mod native_array_blocking_queue_owner;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/static_property/src/lib.rs"]
mod native_static_property;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/identity_hash_map/src/lib.rs"]
mod native_identity_hash_map;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/count_down_latch/src/owner.rs"]
pub mod native_count_down_latch;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/dalvik/native/runtime_hooks/src/owner.rs"]
mod native_runtime_hooks;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/dalvik/native/block_guard/src/lib.rs"]
mod native_block_guard;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/luni/native/network_security_policy/src/lib.rs"]
mod native_network_security_policy;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/dalvik/native/zip_path_validator/src/owner.rs"]
mod native_zip_path_validator;
#[cfg(native_framework_libcore)]
/// Original System clocks shared by the Framework and Services product.
#[path = "../../../../../../libcore/ojluni/native/system/src/time.rs"]
pub mod native_system_time;
/// Original System logging and captured line-separator field.
#[path = "../../../../../../libcore/ojluni/native/system/src/sdk.rs"]
pub mod native_system;
#[cfg(native_framework_libcore)]
pub use native_system_time::current_time_millis;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/random/src/owner.rs"]
mod native_java_random;
#[cfg(native_framework_libcore)]
pub use native_java_random::JavaRandom;

#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/completable_future/src/lib.rs"]
mod native_completable_future;
#[cfg(native_framework_libcore)]
pub use native_completable_future::{CompletableFuture, FailedFuture, GetError, failed_future};
#[cfg(native_framework_libcore)]
pub use native_completable_future::stage::{AsyncSupply, Exceptional, Outcome, Stage};

#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/reentrant_read_write_lock/src/lib.rs"]
mod native_reentrant_read_write_lock;

#[cfg(target_os = "android")]
#[path = "../../../../../../libcore/ojluni/native/float/src/lib.rs"]
pub mod native_java_float;
#[cfg(target_os = "android")]
#[path = "../../../../../../libcore/ojluni/native/linked_hash_map/src/lib.rs"]
mod native_linked_hash_map;
#[cfg(native_framework_libcore)]
pub use native_reentrant_read_write_lock::{Guard as ReadWriteLockGuard, ReentrantReadWriteLock};

#[cfg(target_os = "android")]
#[path = "../../../../../../libcore/xml/native/expat/src/lib.rs"]
mod native_expat;
/// Original android.util.Xml SAX entry points and the same resident Expat values.
#[cfg(target_os = "android")]
#[path = "../../xml/src/sax.rs"]
mod native_xml_sax;

#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/clock/src/owner.rs"]
mod native_clock_owner;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/data_output_stream/src/owner.rs"]
mod native_data_output_stream;
#[cfg(native_framework_libcore)]
pub use native_data_output_stream::{Output as DataOutputStream, WriteFailure as DataOutputFailure};
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/data_input_stream/src/owner.rs"]
mod native_data_input_stream;
#[cfg(native_framework_libcore)]
pub use native_data_input_stream::{Input as DataInputStream, ReadFailure as DataInputFailure};
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/message_digest/src/lib.rs"]
mod native_message_digest_owner;
#[cfg(native_framework_libcore)]
#[path = "../../system_properties/src/digest.rs"]
mod system_properties_digest;
#[cfg(native_framework_libcore)]
pub use system_properties_digest::digest_of as system_properties_digest;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/byte/src/sdk_owner.rs"]
mod native_byte_parse_owner;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/short/src/sdk_owner.rs"]
mod native_short_parse_owner;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/collator/src/lib.rs"]
mod native_java_collator;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/concurrent_hash_map/src/lib.rs"]
mod native_concurrent_hash_map;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/inflater/src/owner.rs"]
mod native_inflater;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/deflater/src/lib.rs"]
mod native_deflater;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/gzip/src/lib.rs"]
mod native_gzip;
#[cfg(native_framework_libcore)]
pub use native_gzip::StreamingGZIPOutputStream;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/nio_file/src/lib.rs"]
mod native_nio_file_owner;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/linked_list/src/lib.rs"]
mod native_linked_list;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/json/native/src/lib.rs"]
mod native_json;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/zip_coder/src/owner.rs"]
mod native_zip_coder;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/zip_file/src/owner.rs"]
mod native_zip_file;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/jar_file/src/owner.rs"]
mod native_jar_file;

/// The original UUID parser, shared with Services.
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/uuid/src/from_string.rs"]
pub mod native_uuid_client;

/// Original UUID generation over the process-shared Conscrypt provider.
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/uuid/src/owner.rs"]
pub mod native_uuid_random;

#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/collections/src/lib.rs"]
mod native_collections;
#[cfg(native_framework_libcore)]
pub use native_collections::pure_sort::{
    apply_destination_permutation, stable_destination_permutation,
};

#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/inet_address/src/lib.rs"]
mod native_inet_address;
#[cfg(native_framework_libcore)]
pub use native_inet_address::{AddressFailure, InetAddress};
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/hashtable/src/lib.rs"]
mod native_hashtable;
#[cfg(native_framework_libcore)]
pub use native_hashtable::StringObjectTable;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../libcore/ojluni/native/string_joiner/src/lib.rs"]
mod native_string_joiner;
#[cfg(native_framework_libcore)]
pub use native_string_joiner::{JoinText, StringJoiner};

/// The original CoreOj Integer SDK owner, without a Framework parser copy.
#[cfg(target_os = "android")]
pub use native_core_oj::native_integer_sdk_owner as native_integer;

/// Original process-shared Typeface map/defaults and public Typeface methods.
#[path = "../../../../graphics/native/typeface/src/lib.rs"]
pub mod native_graphics_typeface;
#[path = "../../../../graphics/native/system_fonts/src/lib.rs"]
pub mod native_system_fonts;
#[path = "../../font_config/src/lib.rs"]
mod native_font_config;
pub use native_font_config::FontConfig;
/// Stateless public Typeface API client to the same immutable owner objects.
extern crate native_typeface_client;

// Original SurfaceControl global Transaction state is resident once in Framework.
#[cfg(native_surface_control_root_owner)]
#[path = "../../surface_control/src/global_transaction.rs"]
pub mod native_surface_control_globals;

#[path = "../../../../services/core/native/account/src/client.rs"]
pub mod native_account_client;
#[path = "../../accounts/src/values.rs"]
pub mod native_account_framework_values;
#[path = "../../accounts/src/wire_types.rs"]
pub mod native_account_wire_types;
#[path = "../../../../services/core/native/account/src/parcel_access.rs"]
mod native_account_parcel_state;
/// Original Parcel exception stack policy, shared by platform consumers of this Framework.
#[path = "../../parcel/src/exception.rs"]
pub mod native_parcel_owner;
/// Original ParcelableException cause and wire owner in this Framework product.
#[path = "../../parcelable_exception/src/owner.rs"]
pub mod native_parcelable_exception;
/// Original IWindowSession proxy/Stub, with the sole Session authority retained by WMS.
#[path = "../../window_session/src/client.rs"]
pub mod native_window_session_client;
/// Original AccountSyncSettingsBackupHelper in framework.jar; no new shared owner.
#[path = "../../account_sync_settings_backup/src/lib.rs"]
pub mod native_account_sync_settings_backup;
#[path = "../../../../services/core/native/packageinstaller/src/client.rs"]
pub mod native_package_installer_client;
/// Original Framework proxy and Stub dispatch for ILockSettings.
#[path = "../../../../services/core/native/locksettings/src/binder_client.rs"]
pub mod native_locksettings_client;
#[path = "../../../../services/core/native/permission/src/framework_client.rs"]
pub mod native_permission_framework_client;
/// Canonical Framework PermissionChecker Binder interface and attribution parcelables.
pub mod framework_permission_aidl {
    pub use ::framework_permission_aidl::aidl;
}
/// Canonical generated PermissionManager Binder interface shared by platform consumers.
pub mod native_permission_controller_backend_aidl {
    pub use ::native_permission_controller_backend_aidl::aidl;
}
/// Canonical generated ActivityManager component Binder interface shared by platform consumers.
pub mod native_activity_manager_component_aidl {
    pub use ::native_activity_manager_component_aidl::aidl;
}
#[path = "../../../../services/core/native/permission/src/framework_cache.rs"]
mod native_permission_framework_cache;

/// Original Framework PackageManager.NameNotFoundException constructor producer.
#[path = "../../package_manager/src/name_not_found_exception_sdk_owner.rs"]
pub mod native_package_manager_name_not_found_exception_sdk_owner;
/// Original Framework RemoteException constructor producer.
#[path = "../../binder_process/src/remote_exception_sdk_owner.rs"]
mod native_remote_exception_sdk_owner;

/// Original Framework AudioAttributes' opaque Android API projection.
extern crate native_audio_attributes_sdk;
/// Original Framework Channel Parcelable and four actual getter projections.
extern crate native_notification_channel_sdk;
/// Public API projection of the original Framework NotificationAssistantService owner.
#[path = "../../notification_listener/src/assistant_sdk_client.rs"]
mod native_notification_assistant_sdk;

#[path = "../../abx/src/lib.rs"]
pub mod android_binary_xml;
#[path = "../../accessibility_interaction_client/src/lib.rs"]
mod native_accessibility_interaction_client;
#[path = "../../accessibility/src/owner.rs"]
pub mod native_accessibility_manager;
/// Original Framework crate supplied by `libnative_accessibility_manager_client`.
extern crate native_accessibility_manager_client;
pub use native_accessibility_manager_client::AccessibilityManager;
#[path = "../../accessibility_shortcut_controller/src/lib.rs"]
pub mod native_accessibility_shortcut_controller;
/// Original ActivityInfo values and configuration conversion.
#[cfg(native_framework_libcore)]
#[path = "../../activity_info/src/lib.rs"]
pub mod native_activity_info_config;
#[cfg(not(native_framework_libcore))]
pub mod native_activity_info_config {
    pub use ::native_activity_info_config::{
        ActivityInfo, from_native, is_resizeable_mode, resize_mode_to_string,
        screen_orientation_to_string, size_changes_support_mode_to_string,
    };
}
/// Original Framework activity crate; no separate runtime artifact.
#[path = "../../activity/src/lib.rs"]
pub mod native_activity;
/// Original Framework window crate; no separate runtime artifact.
#[path = "../../window/src/lib.rs"]
pub mod native_window;
/// Original shared LayoutParams class, not an APP-side owner or another Framework artifact.
#[path = "../../window_manager_layout_params/src/lib.rs"]
pub mod native_window_manager_layout_params;

/// Original android.window.ClientWindowFrames; one class inside this Framework artifact.
#[path = "../../client_window_frames/src/lib.rs"]
pub mod native_client_window_frames;
#[path = "../../insets_source_control/src/lib.rs"]
pub mod native_insets_source_control;
#[path = "../../appearance_region/src/lib.rs"]
pub mod native_appearance_region;
#[path = "../../letterbox_details/src/lib.rs"]
pub mod native_letterbox_details;

/// Original android.view.WindowLayout used by the same Root and server consumers.
#[path = "../../window_layout/src/lib.rs"]
pub mod native_window_layout;
/// Original Framework phone_window crate; no separate runtime artifact.
#[path = "../../phone_window/src/lib.rs"]
mod native_phone_window;
/// Original Framework layout_inflater crate; no separate runtime artifact.
#[path = "../../layout_inflater/src/lib.rs"]
mod native_layout_inflater;
/// Original Framework linear_layout crate; no separate runtime artifact.
#[path = "../../linear_layout/src/lib.rs"]
mod native_linear_layout;
/// Original Framework view_stub crate; no separate runtime artifact.
#[path = "../../view_stub/src/lib.rs"]
mod native_view_stub;
/// Original final android.widget.Space, folded into this same Framework artifact.
#[path = "../../space/src/lib.rs"]
mod native_space;
/// Original Framework fragment crate; no separate runtime artifact.
#[path = "../../fragment/src/lib.rs"]
mod native_fragment;
/// Original android.util.IndentingPrintWriter, folded in this Framework product.
#[path = "../../indenting_print_writer/src/lib.rs"]
pub mod native_indenting_print_writer;
/// Original Framework activity_transition_state crate; no separate runtime artifact.
#[path = "../../activity_transition_state/src/lib.rs"]
mod native_activity_transition_state;
/// Original Framework transition crate; no separate runtime artifact.
#[path = "../../transition/src/lib.rs"]
mod native_transition;
/// Original Framework window_manager_impl crate; no separate runtime artifact.
#[path = "../../window_manager/src/impl.rs"]
pub mod native_window_manager_impl;
/// Original Framework virtual_device_manager_client crate; no separate runtime artifact.
#[path = "../../virtual_device_manager/src/client.rs"]
mod native_virtual_device_manager_client;
/// Original Framework text_view crate; no separate runtime artifact.
#[path = "../../text_view/src/lib.rs"]
mod native_text_view;
/// Original Framework progress_bar crate; no separate runtime artifact.
#[path = "../../progress_bar/src/lib.rs"]
mod native_progress_bar;
/// Original android.util.Pools primitive used by ProgressBar.RefreshData.
#[path = "../../pools/src/lib.rs"]
mod native_pools;
/// Original com.android.internal.util primitive file implementations.
#[path = "../../internal_util/primitives/src/lib.rs"]
pub mod native_internal_util_primitives;
/// Original android.util foundational file implementations in Framework.
#[path = "../../util_primitives/src/lib.rs"]
pub mod native_util_primitives;
pub use native_rotation_utils::{
    delta_rotation, reverse_rotation_direction_around_z_axis, rotate_bounds, rotate_bounds_from_to,
    rotate_bounds_in_parent, rotate_insets, rotate_point, rotate_point_f, rotate_surface,
    transform_physical_to_logical_coordinates,
};
/// Original Framework exception classes; shared CoreOj owns superclass fields.
#[path = "../../os_exceptions/src/lib.rs"]
pub mod native_os_exceptions;
/// Original android.os callback-interface source units.
#[path = "../../os_primitives/src/lib.rs"]
mod native_os_primitives;
/// Original Framework package android.view.animation, folded once in this artifact.
#[path = "../../animation/src/lib.rs"]
pub mod native_view_animation;
/// Original Framework text_paint crate; no separate runtime artifact.
#[path = "../../text_paint/src/lib.rs"]
pub mod native_text_paint;
/// Original Framework activity_client crate; no separate runtime artifact.
#[path = "../../activity/src/client.rs"]
mod native_activity_client;
/// Original Framework window_client crate; no separate runtime artifact.
#[path = "../../window/src/client.rs"]
mod native_window_client;
/// Original Framework layout_inflater_client crate; no separate runtime artifact.
extern crate native_layout_inflater_client;
#[path = "../../activity_manager/src/service.rs"]
pub mod native_activity_manager_framework;
#[path = "../../activity_manager/src/client.rs"]
pub mod native_activity_manager_framework_client;
/// Original hidden platform calls through the same ActivityManager Singleton/IPC.
#[path = "../../activity_manager/src/platform_client.rs"]
mod native_activity_manager_platform_client;
#[path = "../../activity_manager_internal/src/lib.rs"]
pub mod native_activity_manager_internal_client;
#[path = "../../activity_manager/src/task_values.rs"]
pub mod native_activity_manager_task_values;
#[path = "../../activity_options/src/owner.rs"]
pub mod native_activity_options;
#[path = "../../activity_task_manager/src/lib.rs"]
pub mod native_activity_task_manager_framework;
#[path = "../../activity_task_manager/src/recents_limits_owner.rs"]
mod native_activity_task_manager_recents_limits;
pub use native_activity_task_manager_recents_limits::{get_default_app_recents_limit_static, get_max_app_recents_limit_static};
#[path = "../../activitythread/src/broadcast_context_owner.rs"]
mod native_activity_thread_broadcast_context;
#[path = "../../activitythread/src/broadcast_context_client.rs"]
mod native_activity_thread_broadcast_context_client;
#[path = "../../activitythread/src/current_abi.rs"]
mod native_activity_thread_current_abi;
#[path = "../../activitythread/src/package_manager.rs"]
pub mod native_activity_thread_package_manager;
#[path = "../../activitythread/src/lib.rs"]
pub mod native_activity_thread_runtime;
#[path = "../../adb_manager_internal/src/lib.rs"]
pub mod native_adb_manager_internal;
#[path = "../../display/src/ambient_display_configuration.rs"]
pub mod native_ambient_display_configuration;
/// Original owner in the Framework product.
#[path = "../../android_future/src/main_handler.rs"]
pub mod native_android_future;
#[path = "../../service_connector/src/lib.rs"]
pub mod native_service_connector;
#[path = "../../../../keystore/native/src/owner.rs"]
mod native_android_keystore;
pub use native_android_keystore::KeyStore;
/// Original Framework crate supplied by `libnative_android_keystore_client`.
pub mod native_android_keystore_client {
    pub use ::native_android_keystore_client::{
        AndroidKeyStore, DecryptError,
    };
}
/// Original owner in the Framework product.
#[path = "../../android_print_stream/src/owner.rs"]
mod native_android_print_stream;
#[path = "../../animation_handler/src/lib.rs"]
pub mod native_animation_handler;
#[path = "../../animation_utils/src/lib.rs"]
mod native_animation_utils;
#[path = "../../animation_utils/src/interpolator_loader.rs"]
mod native_animation_utils_interpolator_client;
/// Original GraphicsEnvironment gate supplied by its stateless Framework owner.
#[path = "../../graphics_environment/src/lib.rs"]
mod native_graphics_environment;
/// Original owner in the Framework product.
#[path = "../../apex_environment/src/lib.rs"]
mod native_apex_environment;
#[path = "../../app_cloning/src/owner.rs"]
pub mod app_cloning;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/ConfigInfrastructure/framework/native/src/device_config.rs"]
pub mod native_device_config;

/// Original AppCloningDeviceConfigHelper public API, sharing the same Framework owner.
#[path = "../../app_cloning/src/sdk_owner.rs"]
mod native_app_cloning_sdk_owner;
#[path = "../../app_compat_callbacks/src/owner.rs"]
pub mod native_app_compat_callbacks;
#[path = "../../../../../../libcore/luni/native/compatibility/src/owner.rs"]
mod native_compatibility;
#[path = "../../application/src/owner.rs"]
pub mod native_application;
/// Original Application's same-object projection, without ContextWrapper implementation edges.
#[path = "../../application/src/activity_facet.rs"]
pub mod native_application_activity_facet;
/// Original per-package AutofillOptions value, retained by ContextImpl.
#[path = "../../autofill_options/src/lib.rs"]
mod native_autofill_options;
/// Original per-package ContentCaptureOptions value, retained by ContextImpl.
#[path = "../../content_capture_options/src/lib.rs"]
pub mod native_content_capture_options;
/// Original Framework crate supplied by `libnative_application_abi`.
pub mod native_application_abi {
    pub use ::native_application_abi::{
        ActivityEvent, Context, LocalFieldValue,
        DeclaredReferenceClass, NotificationBuilderContext, Reference, ReferenceClass,
        SharedReference, SourceLease,
        fields,
    };
}
/// Original Framework crate supplied by `libnative_application_client`.
pub mod native_application_client {
    pub use ::native_application_client::{ActivityLifecycleCallbacks, Application, MemoryCallbacks};
}
/// Original Application/context lease transported through its existing Android APIs.
extern crate native_application_context_sdk;
#[path = "../../application_error_report/src/lib.rs"]
pub mod native_application_error_report;
/// Original Framework crate supplied by `libnative_application_info_client`.
pub mod native_application_info_client {
    pub use ::native_application_info_client::{
        ApplicationInfo, ApplicationInfoReference, ApplicationLabelFields,
        GeneratedApplicationFields,
    };
}
#[path = "../../application_info/src/parcel.rs"]
pub mod native_application_info_parcel;
#[path = "../../activitythread/src/client.rs"]
pub mod native_application_thread_client;
#[path = "../../appops/src/lib.rs"]
mod native_appops_framework;
#[path = "../../../../../../packages/modules/HealthFitness/framework/native/src/lib.rs"]
mod native_health_connect;
#[path = "../../../../../../packages/modules/Wifi/framework/native/manager/src/owner.rs"]
mod native_wifi_manager;
/// Original Framework crate supplied by `libnative_appops_framework_client`.
pub mod native_appops_framework_client {
    pub use super::native_appops_framework::{
        PackageCheckError, check_package, permission_to_op_code, permission_to_op_entry,
    };
    pub use ::native_appops_framework_client::{
        AppStandbyModeCallback, AppStandbyModeRegistration, HistoricalExecutor, HistoricalRequest,
        ModeChangeListener, OP_SYSTEM_ALERT_WINDOW, OP_TOAST_WINDOW, OperationEvent,
        OperationListener, QueryError, receiver_id_for_object, register_system_exemption_mode_watcher,
    };
}
#[path = "../../appops/src/permission_metadata.rs"]
pub mod native_appops_framework_metadata;
/// Typed AppOps permission metadata used by Services.
pub mod native_appops_framework_metadata_client {
    pub use super::native_appops_framework_metadata::{
        op_name, permission_for_code, permission_op_code, permission_to_op,
    };
}
/// Original AppOpsManager noted state, shared once by Manager and Binder/Parcel.
#[path = "../../appops/src/noted_collection.rs"]
pub mod native_appops_framework_noted;
/// Original VerityUtils, shared once in the Framework product.
#[cfg(target_os = "android")]
#[path = "../../verity_utils/src/lib.rs"]
pub mod native_verity_utils;
#[path = "../../appops_manager_internal/src/lib.rs"]
pub mod native_appops_manager_internal_client;
/// Original Framework crate supplied by `libnative_appops_raw_abi`.
pub mod native_appops_raw_abi {
    pub use ::native_appops_raw_abi::{
        HistoricalListener, LEGACY_MODE_DESCRIPTOR, MODE_DESCRIPTOR, ModeCallbackTable,
        ModeWatchEvent, NOTED_DESCRIPTOR, NullablePackage, PUBLIC_DESCRIPTOR, RawAppOpsTable,
        ResultCallback, STARTED_DESCRIPTOR, StatusRef, WatchCallbackTable, WatchEvent,
        copy_packages,
    };
}
/// Original Framework AppWidgetBackupBridge, holding its one registered WidgetBackupProvider.
#[path = "../../appwidget_backup_bridge/src/lib.rs"]
pub mod native_appwidget_backup_bridge;
#[path = "../../appwidget_manager/src/lib.rs"]
pub mod native_appwidget_manager_client;
/// Original Framework AsyncTask and Executor operations used by platform consumers.
pub mod native_async_task_executor {
    #[cfg(native_framework_libcore)]
    pub use crate::native_async_task_executor_owner::{
        AsyncTaskExecutor, BackgroundCompletion, BackgroundException, BackgroundFailure, BackgroundValue,
        BackgroundWork, ExceptionFormatCode, ExceptionPrintResult, ExceptionPrintTarget, prepare_runnable,
    };
    #[cfg(not(native_framework_libcore))]
    pub use ::native_async_task_executor::{
        AsyncTaskExecutor, BackgroundCompletion, BackgroundException, BackgroundFailure, BackgroundValue,
        BackgroundWork, ExceptionFormatCode, ExceptionPrintResult, ExceptionPrintTarget, task_for_executor,
    };
    pub use native_handler_runtime::{Executor, ExecutorError, ExecutorTask};
}
#[path = "../../executor/src/pool.rs"]
mod native_async_task_executor_owner;
#[path = "../../atomic_file/src/lib.rs"]
pub mod native_atomic_file;
#[path = "../../attribute_cache/src/lib.rs"]
pub mod native_attribute_cache;
#[path = "../../attribution_source/src/owner.rs"]
mod native_attribution_source;
#[path = "../../attribution_source/src/lib.rs"]
pub mod native_attribution_source_client;
/// Original stateless BluetoothServiceManager Framework owner.
#[path = "../../bluetooth_service_manager/src/lib.rs"]
mod native_bluetooth_service_manager;
#[path = "../../../../../../packages/modules/Bluetooth/framework/native/src/lib.rs"]
mod native_framework_bluetooth;
pub use native_framework_bluetooth::native_bluetooth_adapter::bluetooth_has_default_adapter;
#[path = "../../../../media/native/audio_attributes/src/lib.rs"]
pub mod native_audio_attributes;
#[path = "../../audio_device_attributes/src/lib.rs"]
mod native_audio_device_attributes_client;
/// Original Framework crate supplied by `libnative_audio_device_info_client`.
extern crate native_audio_device_info_client;
#[path = "../../audio_manager/src/client.rs"]
mod native_audio_manager_client;
#[path = "../../audio_manager/src/owner.rs"]
mod native_audio_manager_owner;
/// Original owner in the Framework product.
#[path = "../../../../media/native/audio_system/src/lib.rs"]
mod native_audio_system;
#[path = "../../../../media/native/audio_system/src/client.rs"]
pub mod native_audio_system_client;
/// The one original BackgroundThread and its Handler in this process.
#[path = "../../background_thread/src/lib.rs"]
pub mod native_background_thread;
#[path = "../../backup_agent/src/lib.rs"]
pub mod native_backup_agent_framework;
/// Original AlarmManager class state belongs to this Framework artifact.
#[path = "../../../../apex/jobscheduler/service/native/alarm/src/listener_wrapper_owner.rs"]
mod native_alarm_manager;
/// Original AlarmManager implementation; external modules consume its SDK projection.
#[path = "../../../../apex/jobscheduler/service/native/alarm/src/manager_client.rs"]
pub mod native_alarm_manager_client;
/// Original owner in the Framework product.
#[path = "../../backup_manager/src/owner.rs"]
pub mod native_backup_manager;
#[path = "../../battery_manager/src/lib.rs"]
pub mod native_battery_manager_client;
/// BatteryManager broadcast extras shared with the original BatteryService producer.
#[path = "../../battery_manager/src/broadcast_payload.rs"]
pub mod native_battery_broadcast_payload;
#[path = "../../battery_stats_history/src/lib.rs"]
pub mod native_battery_stats_history;
#[path = "../../battery_stats_level_step/src/lib.rs"]
pub mod native_battery_stats_level_step;
#[path = "../../binder_calls_stats/src/lib.rs"]
pub mod native_binder_calls_stats;
/// Original Framework crate supplied by `libnative_binder_death`.
pub mod native_binder_death {
    pub use ::native_binder_death::{
        BinderDeathRecipient, BinderFailure, DeathCallbackResult, DeathLinkError,
        binder_proxy_object_to_string_utf16, failure, is_dead_object_callback_failure,
        is_remote_aidl_exception_status, is_remote_callback_failure,
        local_binder_default_object_to_string_utf16, object_identity,
        object_identity_hash_code, plain_binder_object_to_string_utf16, remote_exception,
    };
    #[cfg(not(native_framework_libcore))]
    pub use ::native_binder_death::proxy;

    /// Selected BinderProxy and Parcel operations through the resident Framework owner.
    #[cfg(native_framework_libcore)]
    pub mod proxy {
        pub use ::native_binder_death::proxy::{
            Reply, bad_parcelable_message, bad_parcelable_message_cause, bad_type_parcelable_message,
            builtin_service_specific_code, compare_data, create_byte_array, create_int_array,
            create_int_array_classified, create_string16_array_classified, has_file_descriptors,
            has_file_descriptors_in_range, into_uncaught_exception, parcel_write_failure,
            project_native_aidl_status, push_allow_fds, read_float, read_int, read_long,
            read_string8_original, read_string8_utf16, read_string16, read_string16_original,
            read_strong_binder, restore_allow_fds, transaction_failure, uncaught_exception,
            write_byte_array, write_float, write_int, write_int_array, write_long,
            write_raw_file_descriptor, write_string8_utf16, write_string16, write_string16_array,
            write_strong_binder,
        };
        pub use crate::native_binder_proxy_owner::{
            read_exception_status as read_exception,
            read_exception_status as read_native_aidl_exception, transact_parcel as transact,
            transact_plain, transact_plain_typed, transact_with_descriptor,
            transact_with_descriptor_typed, write_no_exception,
        };
    }
}
/// Original BinderProxy/Parcel producer, sharing the single AppOps noted owner.
#[path = "../../binder_process/src/proxy_owner.rs"]
mod native_binder_proxy_owner;
/// Original OnBackInvokedCallbackInfo value, folded into this same Framework.
#[path = "../../on_back_invoked_callback_info/src/lib.rs"]
pub mod native_on_back_invoked_callback_info;
#[path = "../../binder_death_dispatcher/src/lib.rs"]
pub mod native_binder_death_dispatcher;
/// Original Binder and Parcel operations for same-build platform Rust callers.
pub mod native_binder_failure_sdk {
    pub use ::native_binder_failure_sdk::{
        BinderReply, callback_failure_local_exception, callback_failure_to_status,
        callback_failure_with_status, is_remote_callback_failure,
        recover_callback_failure, rethrow_callback_failure_from_system_server,
        status_to_callback_failure,
    };
    #[cfg(native_framework_libcore)]
    pub(crate) use ::native_binder_failure_sdk::BinderTransactionFailure;
    #[cfg(native_framework_libcore)]
    pub use crate::native_parcel_owner::enforce_no_data_avail;
    #[cfg(native_framework_libcore)]
    pub(crate) use crate::{
        native_binder_death::proxy::read_long, native_binder_proxy_owner::write_long,
    };
    #[cfg(native_framework_libcore)]
    pub use crate::native_binder_proxy_owner::{
        read_exception_classified as read_exception, read_exception_status, transact_status,
        transact_with_callback as transact_with_descriptor,
        write_int, write_no_exception as write_no_exception_status, write_string, write_strong_binder,
    };
    #[cfg(not(native_framework_libcore))]
    pub use ::native_binder_failure_sdk::{
        enforce_no_data_avail, read_exception, read_exception_status, transact_status,
        transact_with_descriptor, write_int, write_no_exception_status, write_string, write_strong_binder,
    };
}
#[path = "../../binder_process/src/lib.rs"]
mod native_binder_process_owner;
/// Original Binder process operations used by platform artifacts.
pub mod native_binder_process {
    pub use crate::native_binder_process_owner::{
        BinderCallingIdentity, BinderCallingWorkSource, BinderProcess,
        BinderTransactionCallbackRegistration, BinderTransactionContext,
        SYSTEM_SERVER_MAX_BINDER_THREADS, UNSET_WORK_SOURCE_UID, block_until_thread_available,
        calling_pid, calling_uid, calling_work_source_uid, clear_calling_identity,
        is_directly_handling_transaction, restore_calling_identity,
        restore_native_calling_work_source, set_thread_work_source_uid,
    };
}
/// Original BinderInternal state, resident once in this Framework product.
#[path = "../../binder_process/src/binder_internal.rs"]
pub mod native_binder_internal;
/// Original TimingsTraceLog instance owner, embedded in the Framework product.
#[path = "../../timings_trace_log/src/lib.rs"]
pub mod native_timings_trace_log;
#[path = "../../binder_process/src/work_source.rs"]
mod native_binder_work_source;
#[path = "../../biometric_manager/src/owner.rs"]
mod native_biometric_manager;
/// Original shared Framework biometric AIDL contracts and immutable sensor values.
#[path = "../../biometrics/src/lib.rs"]
pub mod native_biometric_interfaces;
/// Original framework.jar StatusBar/Session listener protocol, without service state.
#[path = "../../statusbar_interfaces/src/lib.rs"]
pub mod native_statusbar_interfaces;
/// Original immutable modules-utils InstanceId shared by these protocol consumers.
#[path = "../../instance_id/src/lib.rs"]
pub mod native_instance_id;
/// Original Context-cached FingerprintManager implementation in this same Framework.
#[path = "../../fingerprint_manager/src/lib.rs"]
mod native_fingerprint_manager;
#[path = "../../brightness_synchronizer/owner.rs"]
pub mod native_brightness_conversion;
#[path = "../../brightness_synchronizer/client.rs"]
pub mod native_brightness_conversion_client;
/// Original owner in the Framework product.
#[path = "../../broadcast_options/src/owner.rs"]
pub mod native_broadcast_options;
#[path = "../../runtime_abi/src/owner.rs"]
mod native_build_runtime_owner;
#[path = "../../build/src/owner.rs"]
pub mod native_build_time_owner;
pub use native_build_time_owner::platform as native_build_time;
/// Original Build.VERSION API and platform snapshot reads.
#[path = "../../build_version/src/owner.rs"]
pub mod native_build_version;
#[path = "../../bundle/src/lib.rs"]
pub mod native_bundle;
/// Original owner in the Framework product.
#[path = "../../bundle_merger/src/owner.rs"]
pub mod native_bundle_merger;
#[path = "../../bundle/src/object_owner.rs"]
pub mod native_bundle_object;
/// Original Framework crate supplied by `libnative_bundle_object_abi`.
extern crate native_bundle_object_abi;
/// Original Framework crate supplied by `libnative_bundle_object_client`.
pub mod native_bundle_object_client {
    pub use ::native_bundle_object_client::{
        Bundle, Parcelable, ProjectedMetadataIntError, ProjectedMetadataScalar, Text,
        projected_metadata_get_int,
    };
}
#[path = "../../cache_quota_hint/src/owner.rs"]
mod native_cache_quota_hint;
#[path = "../../cache_quota_hint/src/client.rs"]
mod native_cache_quota_hint_client;
pub use native_cache_quota_hint_client::CacheQuotaHint;
#[path = "../../cache_quota_service/src/lib.rs"]
pub mod native_cache_quota_service_client;
#[path = "../../cached_device_state/src/owner.rs"]
pub mod native_cached_device_state;
#[path = "../../../../telephony/native/carrier_app/src/lib.rs"]
pub mod native_carrier_app_utils;
/// Original owner in the Framework product.
#[path = "../../../../telephony/native/carrier_config/src/owner.rs"]
mod native_carrier_config_manager;
#[path = "../../change_reporter/src/owner.rs"]
mod native_change_reporter;
pub use native_change_reporter::ChangeReporter;
#[path = "../../choreographer/src/lib.rs"]
pub mod native_choreographer;
#[path = "../../choreographer/src/client.rs"]
pub mod native_choreographer_client;
#[path = "../../../../graphics/native/color_space/src/owner.rs"]
mod native_color_space;
/// Original Framework crate supplied by `libnative_color_space_client`.
pub mod native_color_space_client {
    pub use ::native_color_space_client::NamedColorSpace;
}
#[path = "../../resources/src/color_state_list.rs"]
mod native_color_state_list;
/// Original Framework crate supplied by `libnative_color_state_list_client`.
extern crate native_color_state_list_client;
#[path = "../../compat_changes/src/owner.rs"]
pub mod native_compat_changes;
#[path = "../../compat_changes/src/client.rs"]
pub mod native_compat_changes_client;
#[path = "../../compatibility_info/src/owner.rs"]
mod native_compatibility_info;
#[path = "../../component_callbacks/src/owner.rs"]
mod native_component_callbacks_controller;
/// Original owner in the Framework product.
#[path = "../../component_options/src/owner.rs"]
mod native_component_options;
/// Original named executor and Future wait operations.
#[path = "../../concurrent_utils/src/owner.rs"]
pub mod native_concurrent_utils;
#[path = "../../condition_provider/src/lib.rs"]
pub mod native_condition_provider_service;
/// Original owner in the Framework product.
#[path = "../../condition_variable/src/lib.rs"]
mod native_condition_variable;
#[path = "../../configuration/src/lib.rs"]
pub mod native_configuration;
/// Stateless SDK capability reads the same Configuration allocation.
extern crate native_configuration_client;
/// Original android.window.SizeConfigurationBuckets, shared by real client/server consumers.
#[path = "../../size_configuration_buckets/src/lib.rs"]
pub mod native_size_configuration_buckets;
#[path = "../../content/adapter/src/lib.rs"]
pub mod native_content_adapter;
/// Original Framework crate supplied by `native_content_aidl-rust`.
pub mod native_content_aidl {
    pub use ::native_content_aidl::aidl;
}
/// Original Framework crate supplied by `libnative_content_resolver_abi`.
extern crate native_content_resolver_abi;
/// Original owner in the Framework product.
#[path = "../../content/src/service.rs"]
mod native_content_resolver_service;
#[path = "../../content/src/lib.rs"]
pub mod native_content_runtime;
/// Pure original AbstractThreadedSyncAdapter API client; no adapter instance is copied.
#[path = "../../content/src/sync_sdk_client.rs"]
mod native_sync_adapter_sdk;
#[path = "../../content/settings_client/src/lib.rs"]
pub mod native_content_settings_client;
/// Original Framework crate supplied by `libnative_context_abi`.
pub mod native_context_abi {
    pub use ::native_context_abi::{
        ContextAttributionTrust, ContextPermissionInfo, ContextStrings, ContextUsers,
        PackageManagerRef, StatusRef, check_package_permission,
    };
}
#[path = "../../activitythread/src/context.rs"]
pub mod native_context_impl;
/// Original AppSearchManager client and its session and model owners.
#[path = "../../../../../../packages/modules/AppSearch/framework/native/app_search_manager/src/lib.rs"]
pub mod native_app_search_manager;
/// Original CountryDetector client owner, once in this Framework artifact.
#[path = "../../country_detector/src/lib.rs"]
mod native_country_detector;
/// Original Framework CellBroadcastUtils query helper, with no separate service authority.
#[path = "../../../../telephony/common/native/cell_broadcast_utils/src/lib.rs"]
pub mod native_cell_broadcast_utils;
#[path = "../../activitythread/shared_preferences_cache/src/class_monitor.rs"]
mod native_context_shared_preferences_class_monitor;
#[path = "../../context_theme_wrapper/src/owner.rs"]
mod native_context_theme_wrapper;
/// Stateless public capability of that same original ContextThemeWrapper owner.
#[path = "../../context_theme_wrapper/src/sdk.rs"]
mod native_context_theme_wrapper_sdk;
#[path = "../../context_theme_wrapper/src/client.rs"]
mod native_context_theme_wrapper_client;
/// Original ContextThemeWrapper Window facet within the same Framework owner.
#[path = "../../context_theme_wrapper/src/window_context.rs"]
mod native_context_theme_wrapper_window;
/// Original Dialog/SoftInputWindow superclass owner in framework.jar.
#[path = "../../dialog/src/lib.rs"]
pub mod native_dialog;
/// Original Framework AlertDialog owner.
#[path = "../../alert_dialog/src/lib.rs"]
pub mod native_alert_dialog;
/// Original Framework AlertController owner.
#[path = "../../alert_controller/src/lib.rs"]
mod native_alert_controller;
/// Original Framework AlertDialogLayout owner.
#[path = "../../alert_dialog_layout/src/lib.rs"]
mod native_alert_dialog_layout;
/// Original Framework DialogTitle owner.
#[path = "../../dialog_title/src/lib.rs"]
mod native_dialog_title;
/// Original Framework ButtonBarLayout owner.
#[path = "../../button_bar_layout/src/lib.rs"]
mod native_button_bar_layout;
/// Original android.window.SplashScreenView class owner.
#[path = "../../splash_screen_view/src/lib.rs"]
mod native_splash_screen_view;
/// Original SplashScreenView.Builder and @hide accessors.
#[path = "../../splash_screen_view/src/sdk.rs"]
mod native_splash_screen_view_sdk_owner;
/// Original Framework ScrollView owner.
#[path = "../../scroll_view/src/lib.rs"]
mod native_scroll_view;
/// Original owner in the Framework product.
#[path = "../../cross_window_blur_listeners/src/owner.rs"]
pub mod native_cross_window_blur_listeners;
#[path = "../../date_format/src/lib.rs"]
pub mod native_date_format;
#[path = "../../date_format/src/process_stats_bridge.rs"]
pub mod native_date_format_process_stats_bridge;
/// Original Debug caller formatting over the resident Thread Native stack capture.
#[path = "../../debug/src/callers.rs"]
pub mod native_debug_callers;
#[path = "../../debug/src/lib.rs"]
pub mod native_debug_memory_client;
#[path = "../../debug/src/pss.rs"]
pub mod native_debug_pss_client;
#[path = "../../compatibility_info/src/lib.rs"]
pub mod native_default_compatibility_info_client;
#[path = "../../../../telecomm/native/src/default_dialer_manager.rs"]
pub mod native_default_dialer_manager;
/// Original owner in the Framework product.
#[path = "../../../../apex/jobscheduler/framework/native/device_idle_manager/src/owner.rs"]
pub mod native_device_idle_manager;
#[path = "../../display_manager/src/device_product_info.rs"]
mod native_device_product_info;
pub use native_device_product_info::DeviceProductInfo;
#[path = "../../device_state/src/lib.rs"]
pub mod native_device_state_framework;
#[path = "../../display/src/display.rs"]
mod native_display;
/// Original Framework crate supplied by `libnative_display_client`.
pub mod native_display_client {
    pub use ::native_display_client::{
        AccessError, Display, QueryError, has_access, is_active_state, is_suspended_state,
        physical_address_to_string, state_to_string, type_to_string,
    };
}
/// Original internal DisplayAdjustments and Resources parent operations, not an APP SDK.
#[path = "../../display/src/adjustments.rs"]
mod native_display_adjustments;
#[path = "../../display_manager/src/curve.rs"]
pub mod native_display_curve;
#[path = "../../display_event_receiver/src/lib.rs"]
pub mod native_display_event_receiver;
#[path = "../../display_geometry/src/owner.rs"]
mod native_display_geometry;
/// Shared platform display geometry factories backed by the original Resources owner.
#[cfg(native_framework_libcore)]
pub mod display_geometry {
    pub use crate::native_display_geometry::{
        cutout, mask_cutout, resource, rounded_corners, shape, window_corner_radius,
    };
    pub use crate::native_display_geometry_value_client::{Cutout, Geometry};
}
#[path = "../../display_geometry/src/value_client.rs"]
pub mod native_display_geometry_value_client;
#[path = "../../display_info/src/lib.rs"]
pub mod native_display_info;
/// Original display-window listener object/transport in the shared Framework.
#[path = "../../display_window_listener/src/lib.rs"]
pub mod native_display_window_listener;
/// Original IPinnedTaskListener object/transport, in this same Frame artifact.
#[path = "../../pinned_task_listener/src/lib.rs"]
pub mod native_pinned_task_listener;
/// Original IDisplayWindowInsetsController class owner in this same Frame.
#[path = "../../display_window_insets/src/lib.rs"]
pub mod native_display_window_insets;
/// Original ArraySet object; selected Rect collections retain their member identities.
#[path = "../../array_set/src/lib.rs"]
pub mod native_array_set;

/// Original Framework ArrayMap owner; platform modules import this same artifact's metadata.
#[path = "../../array_map/src/lib.rs"]
pub mod native_array_map;
/// Original MapCollections helper, shared by this Framework artifact.
#[path = "../../map_collections/src/lib.rs"]
pub mod native_map_collections;
/// Original ArrayMap public constructor issuer in this same Frame image.
#[path = "../../array_map/src/typed_owner.rs"]
pub mod native_array_map_sdk_owner;
/// Original policy snap algorithm and its original target objects.
#[path = "../../divider_snap_algorithm/src/lib.rs"]
mod native_divider_snap_algorithm;
/// Original WindowlessWindowManager constructor and current configuration.
#[path = "../../windowless_window_manager/src/lib.rs"]
mod native_windowless_window_manager;
/// Original Toast/TN/ToastPresenter construction in Framework.
#[path = "../../toast/src/lib.rs"]
mod native_toast;
/// Original modules-utils logging class folded into framework.jar.
#[path = "../../../../../libs/modules-utils/native/logging/src/lib.rs"]
mod native_instance_id_sequence;
pub use native_instance_id_sequence::InstanceIdSequence;
/// Original shared SystemBarUtils calculations.
#[path = "../../policy/src/system_bar_utils.rs"]
mod native_system_bar_utils;
#[path = "../../display_manager/src/client.rs"]
pub mod native_display_manager_client;
#[path = "../../display_manager/src/global.rs"]
pub mod native_display_manager_global;
#[path = "../../display_manager/src/interface.rs"]
pub mod native_display_manager_interface;
#[path = "../../display_manager/src/internal.rs"]
pub mod native_display_manager_internal;
#[cfg(native_framework_libcore)]
#[path = "../../display_metrics/src/value.rs"]
mod native_display_metrics_value;
#[path = "../../display_metrics/src/owner.rs"]
pub mod native_display_metrics;
/// Original android.util.TypedValue scalar and value owner.
#[path = "../../resources/src/typed_value_owner.rs"]
pub mod native_typed_value_owner;
#[path = "../../display/src/mode.rs"]
pub mod native_display_mode;
#[path = "../../display_utils/src/owner.rs"]
pub mod native_display_utils;
#[path = "../../dropbox/src/broadcast.rs"]
pub mod native_dropbox_broadcast_payload;
#[path = "../../dropbox/src/client.rs"]
mod native_dropbox_manager_client;
#[path = "../../dynamic_system/src/abi.rs"]
pub mod native_dynamic_system_abi;
#[path = "../../dynamic_system/src/lib.rs"]
mod native_dynamic_system_client;
#[path = "../../energy_consumer_stats/src/lib.rs"]
pub mod native_energy_consumer_stats;
/// Original Environment root files and their process-owned state.
#[path = "../../environment/src/root_owner.rs"]
pub mod native_environment_root;
#[path = "../../environment/src/lib.rs"]
mod native_environment_user_storage;
pub use native_environment_user_storage::AndroidUserStorageEnvironment;
#[cfg(native_framework_libcore)]
#[path = "../../event_log/src/client.rs"]
pub mod native_event_log_client;
/// Original Framework crate supplied by `libnative_event_log_client`.
#[cfg(not(native_framework_libcore))]
pub mod native_event_log_client {
    pub use ::native_event_log_client::{
        EventItem, write_event_array, write_event_int32, write_event_int64,
    };
}
/// Original EventLog owner supplied by `libnative_event_log_owner`.
#[path = "../../event_log/src/lib.rs"]
mod native_event_log;
#[path = "../../explicit_health_check/src/client.rs"]
pub mod native_explicit_health_check_client;
#[path = "../../explicit_health_check/src/owner.rs"]
mod native_explicit_health_check_service;
#[path = "../../factory_test/src/lib.rs"]
pub mod native_factory_test;
#[path = "../../fast_print_writer/src/owner.rs"]
pub mod native_fast_print_writer;
#[path = "../../xml/src/fast_serializer.rs"]
pub mod native_fast_xml_serializer;
#[path = "../../feature_flags/src/owner.rs"]
mod native_feature_flag_utils;
/// Original pure text/span change policy, without a second A11y state owner.
#[path = "../../accessibility_utils/src/lib.rs"]
mod native_accessibility_utils;
#[path = "../../feature_flags/src/client.rs"]
mod native_feature_flag_utils_client;
/// Original owner in the Framework product.
#[path = "../../foreground_service_type_policy/src/owner.rs"]
mod native_fgs_type_policy;
#[path = "../../foreground_service_type_policy/src/abi.rs"]
mod native_fgs_type_policy_abi;
#[path = "../../foreground_service_type_policy/src/client.rs"]
pub mod native_fgs_type_policy_client;
#[path = "../../file_observer/src/lib.rs"]
pub mod native_file_observer_runtime;
#[path = "../../file_rotator/src/lib.rs"]
pub mod native_file_rotator;
/// Original android.util dump interfaces and explicit declaring names.
#[path = "../../dumpable/src/lib.rs"]
mod native_dumpable;
#[path = "../../file_utils/src/lib.rs"]
pub mod native_file_utils;
/// Original ImageDecoder shared by Framework resources and WallpaperManagerService.
#[path = "../../../../graphics/native/image_decoder/src/lib.rs"]
pub(crate) mod native_image_decoder;
/// The original ImageDecoder file-crop operation used by WallpaperManagerService.
pub use native_image_decoder::decode_file_crop;
/// Original Framework IncrementalManager, calling the existing shared incfs C owner.
#[path = "../../incremental_manager/src/lib.rs"]
pub mod native_incremental_manager;
#[path = "../../binder_process/src/local_interface_owner.rs"]
pub mod native_framework_binder;
/// Shared Binder operations used by same-build Rust consumers.
pub mod native_framework_binder_client {
    pub use crate::native_framework_binder::{disable_heavy_hitter_watcher, set_warn_on_blocking};
    #[cfg(native_framework_libcore)]
    pub use crate::native_framework_binder::{
        LocalInterface, allow_blocking, attach_interface, new_binder_token,
    };
    #[cfg(native_framework_libcore)]
    pub(crate) use crate::native_framework_binder::{binder_from_object_reference, object_reference};
    #[cfg(not(native_framework_libcore))]
    pub use ::native_framework_binder_client::{
        LocalInterface, allow_blocking, attach_interface, new_binder_token,
    };
}
#[cfg(native_framework_libcore)]
#[path = "../../framework_binder_dispatch/src/client.rs"]
mod binder_dispatch;

/// Selected platform Binder dispatch API through this Framework's original owner.
pub mod native_framework_binder_dispatch_client {
    #[cfg(native_framework_libcore)]
    pub use crate::binder_dispatch::{
        Endpoint, Transaction, install_header_hooks, install_header_hooks_with_class_context,
        preopen,
    };
    #[cfg(native_framework_libcore)]
    pub(crate) use crate::binder_dispatch::install_header_hooks_with_object_context;
    #[cfg(not(native_framework_libcore))]
    pub use ::native_framework_binder_dispatch_client::{
        Endpoint, Transaction, install_header_hooks, install_header_hooks_with_class_context,
        preopen,
    };
}
#[path = "../../framework_binder_dispatch/src/owner.rs"]
pub mod native_framework_binder_dispatch_owner;
/// Original android.widget.OverScroller, in this same Framework artifact.
#[path = "../../over_scroller/src/lib.rs"]
pub mod native_over_scroller;
#[path = "../../input_channel/src/lib.rs"]
pub mod native_framework_input_channel;
#[path = "../../input_device/src/lib.rs"]
pub mod native_framework_input_device;
pub use native_framework_pointer_icon_owner::{load_pointer_icon, set_use_large_pointer_icons, LoadedPointerIcon};
#[path = "../../pointer_icon/src/owner.rs"]
mod native_framework_pointer_icon_owner;
#[cfg(native_framework_libcore)]
#[path = "../../resources/src/lib.rs"]
pub mod native_framework_resources;
#[cfg(not(native_framework_libcore))]
/// Original Framework crate supplied by `libnative_framework_resources`.
pub mod native_framework_resources {
    pub use ::native_framework_resources::{
        CompiledXmlEventKind, FrameworkAssets, FrameworkConfigError, FrameworkResources,
        FrameworkRoleResources, PackageResourcesAssetFacts, PackageResourcesConfiguration,
        PackageResourcesError, ResourceAssets, ResourceLayoutDirection, SystemResourceAssets,
        typed_value,
    };
}
/// Original ApkAssets and per-object StringBlock caches, folded only here.
#[path = "../../apk_assets/src/lib.rs"]
mod native_apk_assets;
/// Original SparseArray cache primitive used by StringBlock in this Framework.
#[path = "../../sparse_array/src/lib.rs"]
pub mod native_sparse_array;
/// Original Context-cached SearchManager and its owner-specific Binder protocol.
#[path = "../../search_manager/src/lib.rs"]
pub mod native_search_manager;
/// Original SearchableInfo metadata objects, shared with SearchManagerService.
#[path = "../../searchable_info/src/lib.rs"]
pub mod native_searchable_info;
#[path = "../../util_config/src/lib.rs"]
pub mod native_util_config;
#[path = "../../service_manager/src/lib.rs"]
pub mod native_framework_service_manager;
/// The original StatsManager shares the Framework process and its Context instances.
#[path = "../../../../../../packages/modules/StatsD/framework/native/stats_manager/src/owner.rs"]
pub mod native_stats_manager;
/// Original StatsEvent types for platform Rust consumers of the shared encoder.
pub mod native_stats_event_types {
    pub use native_stats_event::{Builder, StatsEvent};
}
/// Original FrameworkStatsLog activity atoms through the shared StatsEvent encoder.
#[path = "../../framework_stats_log/src/activity.rs"]
pub mod native_framework_stats_log_activity;
#[path = "../../framework_stats_log/src/boot.rs"]
pub mod native_framework_stats_log_boot_client;
/// Original owner in the Framework product.
#[path = "../../framework_stats_log/src/configuration.rs"]
pub mod native_framework_stats_log_configuration_client;
#[path = "../../framework_stats_log/src/lib.rs"]
pub mod native_framework_stats_log_job_client;
/// Original owner in the Framework product.
#[path = "../../framework_stats_log/src/memory_factor.rs"]
pub mod native_framework_stats_log_memory_client;
#[path = "../../framework_stats_log/src/notification_channel.rs"]
pub mod native_framework_stats_log_notification_client;
#[path = "../../framework_stats_log/src/notification_reported.rs"]
pub mod native_framework_stats_log_notification_reported_client;
#[path = "../../../../graphics/native/color_filter/src/lib.rs"]
mod native_graphics_color_filter;
/// Original Canvas/DrawFilter fields around the same shared mature HWUI peer.
#[path = "../../../../graphics/native/canvas/src/lib.rs"]
pub mod native_canvas;
/// Original Surface/Canvas direct parameter owner, folded once into Framework.
#[path = "../../../../graphics/native/shader/src/lib.rs"]
mod native_graphics_shader;
/// Original Surface/Canvas direct parameter owner, folded once into Framework.
#[path = "../../../../graphics/native/bitmap/src/density.rs"]
mod native_bitmap_density;
/// Original Surface/Canvas direct parameter owner, folded once into Framework.
#[path = "../../surface/src/exception.rs"]
mod native_surface_exception;
/// Original Surface/Canvas direct parameter owner, folded once into Framework.
#[path = "../../../../graphics/native/picture/src/lib.rs"]
mod native_picture;
/// Original Surface/Canvas direct parameter owner, folded once into Framework.
#[path = "../../../../graphics/native/mesh/src/lib.rs"]
mod native_mesh;
/// Original Surface/Canvas direct parameter owner, folded once into Framework.
#[path = "../../../../graphics/native/nine_patch/src/lib.rs"]
mod native_nine_patch;
/// Original Surface/Canvas direct parameter owner, folded once into Framework.
#[path = "../../../../graphics/native/hardware_buffer/src/lib.rs"]
pub mod native_hardware_buffer;
/// Original Surface/Canvas direct parameter owner, folded once into Framework.
#[path = "../../../../graphics/native/surface_texture/src/lib.rs"]
mod native_surface_texture;
/// Original Surface/Canvas direct parameter owner, folded once into Framework.
#[path = "../../../../graphics/native/texture_layer/src/lib.rs"]
mod native_texture_layer;
/// Original Surface/Canvas direct parameter owner, folded once into Framework.
#[path = "../../../../graphics/native/canvas_property/src/lib.rs"]
pub mod native_canvas_property;
#[path = "../../../../graphics/native/compatibility/src/lib.rs"]
mod native_graphics_compatibility;
#[path = "../../../../graphics/native/drawable/src/lib.rs"]
pub mod native_graphics_drawable;
#[path = "../../../../graphics/native/matrix/src/lib.rs"]
pub mod native_graphics_matrix_client;
/// Original RenderNode value owner; native state remains in the original libhwui.
#[path = "../../../../graphics/native/render_node/src/lib.rs"]
pub mod native_render_node;
/// Original HardwareRenderer owner, sharing the existing HWUI RenderThread and Properties.
#[path = "../../../../graphics/native/hardware_renderer/src/lib.rs"]
mod native_hardware_renderer;
/// Original HardwareRendererObserver owner, sharing the existing HWUI observer/ring.
#[path = "../../../../graphics/native/hardware_renderer_observer/src/lib.rs"]
mod native_hardware_renderer_observer;
/// Original renderer FrameInfo value owner.
#[path = "../../../../graphics/native/frame_info/src/lib.rs"]
mod native_frame_info;
/// Original GraphicsStatsCallback Binder owner used by the renderer initializer.
#[path = "../../graphics_stats/src/callback.rs"]
mod native_graphics_stats_callback;
#[path = "../../../../graphics/native/paint/src/owner.rs"]
mod native_graphics_paint;
pub use native_graphics_paint::Paint;
/// Original shared android.graphics.TemporaryBuffer, distinct from TextUtils.sTemp.
#[path = "../../../../graphics/native/temporary_buffer/src/lib.rs"]
mod native_graphics_temporary_buffer;
#[path = "../../../../graphics/native/path/src/lib.rs"]
mod native_graphics_path;
/// Original Path Android API facade over this same shared HWUI geometry.
#[path = "../../../../graphics/native/path/src/sdk_owner.rs"]
mod native_graphics_path_sdk_owner;
#[path = "../../../../graphics/native/path_effect/src/lib.rs"]
mod native_graphics_path_effect;
#[path = "../../graphics_point/src/lib.rs"]
pub mod native_graphics_point_client;
/// Original android.util.Size parse/immutable implementation, carried only in framework.jar.
#[path = "../../size/src/owner.rs"]
pub mod native_size_owner;
/// Original resource Icon implementation, not a duplicated Drawable authority.
#[path = "../../../../graphics/native/icon/src/owner.rs"]
mod native_icon_owner;
/// Original StatusBarIcon descriptor; StatusBarManagerService and SystemUI
/// retain these same Framework objects through their declared API boundaries.
#[path = "../../status_bar_icon/src/lib.rs"]
pub mod native_status_bar_icon;
/// String construction shared with the native status bar service.
pub mod native_java_lang_string_sdk {
    pub use ::native_java_lang_string_sdk::from_chars;
}
/// Original RemoteAction API object owner.
#[path = "../../remote_action/src/owner.rs"]
mod native_remote_action_owner;
/// Original Context-cached MediaSessionManager constructor.
#[path = "../../../../media/native/media_session_manager/src/lib.rs"]
mod native_media_session_manager;
#[path = "../../graphics_region/src/lib.rs"]
pub mod native_graphics_region_client;
/// Original ViewDebug selected static diagnostic metadata, owned once by Frame.
#[path = "../../view_debug/src/lib.rs"]
pub mod native_view_debug;
/// Original Handler SDK types and same-product internal HandlerThread class.
#[path = "../../handler/src/platform.rs"]
pub mod native_handler_runtime;
#[path = "../../handler/src/lib.rs"]
pub mod native_handler_runtime_owner;
/// Original public Message post/send compilation fragment, folded only here.
#[path = "../../handler/src/runnable_sdk.rs"]
pub mod native_handler_post_sdk_owner;
#[path = "../../hex_dump/src/lib.rs"]
pub mod native_hex_dump;
#[path = "../../incident_manager/src/lib.rs"]
pub mod native_incident_manager_client;
#[path = "../../activitythread/src/initialize_sdk_client.rs"]
mod native_initialize_sdk_client;
#[path = "../../input_event_receiver/src/client.rs"]
mod native_input_event_receiver_client;
pub use native_input_event_receiver_client::MotionEventView;
/// Original Framework InputEventReceiver and InputEvent subclass owners.
#[path = "../../input_event_receiver/src/owner.rs"]
pub mod native_input_event_receiver;
/// Original InputMonitor value/host interface, shared by client and InputService.
#[path = "../../input_monitor/src/lib.rs"]
pub mod native_input_monitor;
#[path = "../../input_event/src/lib.rs"]
pub mod native_input_event;
#[path = "../../key_event/src/lib.rs"]
pub mod native_key_event;
#[path = "../../motion_event/src/lib.rs"]
pub mod native_motion_event;
#[path = "../../input_manager/src/global.rs"]
pub mod native_input_manager_global;
#[path = "../../input_manager/src/global_client.rs"]
pub mod native_input_manager_global_client;
#[path = "../../input_manager/src/interface.rs"]
pub mod native_input_manager_interface;
/// Original Framework InputMethodInfo and its same XML/resource constructor.
#[path = "../../input_method_info/src/lib.rs"]
pub mod native_input_method_info;
/// Voice interaction service metadata from PackageManager and application resources.
#[path = "../../voice_interaction_service_info/src/lib.rs"]
pub mod native_voice_interaction_service_info;
/// Original SpellCheckerInfo/subtype metadata shared with TextServices.
#[path = "../../spell_checker_info/src/lib.rs"]
pub mod native_spell_checker_info;
extern crate native_input_method_info_client;
#[path = "../../input_method_info/src/context_methods.rs"]
pub mod native_input_method_info_context;
/// Original Framework immutable InputMethodSubtype values and equality.
#[path = "../../input_method_subtype/src/lib.rs"]
pub mod native_input_method_subtype;
extern crate native_input_method_subtype_client;
/// Original InputMethodSubtype Context methods on the same value objects.
#[path = "../../input_method_subtype/src/context_methods.rs"]
pub mod native_input_method_subtype_context;
/// Original Framework client registration values and reached IInputMethodManager wire.
#[path = "../../input_binding/src/lib.rs"]
pub mod native_input_binding;
/// Original shared SomeArgs object, identity, pool and explicit recycling.
#[path = "../../some_args/src/lib.rs"]
pub mod native_some_args;
/// Original IInputMethod and privileged-operations protocols, with the remote IME owner.
#[path = "../../input_method_interface/src/lib.rs"]
pub mod native_input_method_interface;
#[path = "../../input_method_manager/src/interface.rs"]
pub mod native_input_method_manager_interface;
/// Original IInputMethodSession Binder protocol; its IME owner remains remote.
#[path = "../../input_method_session/src/lib.rs"]
pub mod native_input_method_session;
/// Original AbstractInputMethodService superclass, shared by constructor-issued APP references.
#[path = "../../inputmethodservice/src/abstract_service.rs"]
pub mod native_abstract_input_method_service;
/// Original WindowProviderService superclass, retained only in this Framework product.
#[path = "../../window_provider_service/src/lib.rs"]
mod native_window_provider_service;
/// Original IMM GlobalInvoker, including its single shared service field.
#[path = "../../input_method_manager/src/global_invoker.rs"]
mod native_input_method_manager_global_invoker;
#[path = "../../input_method_manager/src/client_interface.rs"]
pub mod native_input_method_client_interface;
/// Original ImeTracing shared client/system-process instance and enabled state.
#[path = "../../ime_tracing/src/lib.rs"]
pub mod native_ime_tracing;
#[path = "../../ime_on_back_invoked_dispatcher/src/lib.rs"]
mod native_ime_on_back_invoked_dispatcher;
pub use native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher;
/// The original cached IMM instance reference without View dependencies.
#[path = "../../input_method_manager/src/instance_reference.rs"]
mod native_input_method_manager_reference;
/// The original display-scoped InputMethodManager state owner.
#[path = "../../input_method_manager/src/lib.rs"]
pub mod native_input_method_manager;
extern crate native_input_method_manager_client;
#[path = "../../editor_info/src/lib.rs"]
pub mod native_editor_info;
/// Stateless public EditorInfo fields retain the same Framework object.
#[path = "../../editor_info/src/client.rs"]
mod native_editor_info_client;
/// Original Editable.Factory/Filters; Builder and Selection reexport same text entities.
#[path = "../../editable/src/lib.rs"]
mod native_editable;
/// Original shared android.text buffers/spans/Selection, folded once in Framework.
#[path = "../../spannable/src/lib.rs"]
pub mod native_spannable;
/// Original borrowed style class facets; no duplicate buffer/text or View authority.
#[path = "../../text_style/src/interfaces.rs"]
mod native_text_style_interfaces;
/// Original android.text.style leaf objects, not another text/Resources owner.
#[path = "../../text_style/src/lib.rs"]
mod native_text_style;
/// Same original TextAppearanceSpan Context constructors; no second span owner.
#[path = "../../text_style/src/context_constructor.rs"]
mod native_text_style_context;
/// Original TextUtils transformation owner, using same CoreIcu/Spannable.
#[path = "../../text_utils/src/transforms.rs"]
pub mod native_text_utils;
#[path = "../../dump_callback/src/lib.rs"]
mod native_dump_callback;
#[path = "../../remote_animation/src/lib.rs"]
mod native_remote_animation;
pub use native_remote_animation::{RemoteAnimationAdapter, RemoteAnimationDefinition};
#[path = "../../remote_transition/src/lib.rs"]
pub mod native_remote_transition;
#[path = "../../handler/src/executor_reference.rs"]
mod native_handler_executor_reference;
/// Original android.text.method objects and their shared live transformations.
#[path = "../../text_method/src/lib.rs"]
mod native_text_method;
/// Same original MetaKeyKeyListener markers, shared by Layout and key consumers.
#[path = "../../text_method/src/meta_key.rs"]
mod native_text_method_meta;
/// Original OffsetMapping/TextUpdate leaf, shared with DynamicLayout.
#[path = "../../text_method/src/offset_mapping.rs"]
mod native_text_method_offset;
#[path = "../../input_method_debug/src/lib.rs"]
mod native_input_method_debug;
/// Original ImeTracker shared class facts used by the IME surface consumer.
#[path = "../../ime_tracker/src/lib.rs"]
pub mod native_ime_tracker;
#[path = "../../ime_tracker/src/interface.rs"]
pub mod native_ime_tracker_interface;
#[path = "../../ime_tracker/src/token.rs"]
pub mod native_ime_tracker_token;
/// Monitor operations shared with platform owners.
pub mod native_monitor_client {
    pub use ::native_monitor_client::{
        Guard, Monitor, WaitError,
    };
}
#[path = "../../input_method_subtype_handle/src/lib.rs"]
pub mod native_input_method_subtype_handle;
#[path = "../../insets_source/src/owner.rs"]
pub mod native_insets_source;
#[path = "../../insets_source/src/client.rs"]
pub mod native_insets_source_client;
#[path = "../../insets_state/src/lib.rs"]
mod native_insets_state;
pub use native_insets_state::{InsetsState, InsetsStateObject};
#[path = "../../install_location_utils/src/lib.rs"]
pub mod native_install_location_utils;
#[path = "../../intent/src/lib.rs"]
pub mod native_intent;
/// Original Intent Android API fragment, extracted into this same Framework ELF.
#[path = "../../intent/src/sdk_owner.rs"]
pub mod native_intent_sdk_owner;
/// Original owner in the Framework product.
#[path = "../../intent/src/sdk_flags.rs"]
mod native_intent_sdk_flags;
/// Original owner in the Framework product.
#[path = "../../internal_util/local_log/src/lib.rs"]
pub mod native_internal_local_log;
#[path = "../../internal_notification/src/lib.rs"]
pub mod native_internal_notification;
/// Original Framework crate supplied by `libnative_interpolator_client`.
mod native_interpolator_client {
    pub use ::native_interpolator_client::Interpolator;
}
#[path = "../../interpolator/src/owner.rs"]
mod native_interpolator_owner;
#[path = "../../../../apex/jobscheduler/framework/native/job/src/callback.rs"]
pub mod native_job_callback_client;
#[path = "../../../../apex/jobscheduler/framework/native/job/src/owner.rs"]
pub mod native_job_info;
#[path = "../../../../apex/jobscheduler/framework/native/job/src/parameters.rs"]
pub mod native_job_parameters_client;
#[path = "../../../../apex/jobscheduler/framework/native/job/src/scheduler.rs"]
pub mod native_job_scheduler_client;
#[path = "../../../../apex/jobscheduler/framework/native/job/src/job_service.rs"]
pub mod native_job_service_client;
#[path = "../../key_value_list_parser/src/lib.rs"]
pub mod native_key_value_list_parser;
#[path = "../../keyboard_layout/src/lib.rs"]
pub mod native_keyboard_layout;
#[path = "../../keyguard_manager/src/owner.rs"]
mod native_keyguard_manager;
/// Original Framework crate supplied by `libnative_keyguard_manager_client`.
pub mod native_keyguard_manager_client {
    pub use ::native_keyguard_manager_client::Error;
}
/// Original Framework IKeyguardService and callback protocol; no APP business owner.
#[path = "../../keyguard/src/lib.rs"]
pub mod native_keyguard_client;
#[path = "../../latency_tracker/src/client.rs"]
pub mod native_latency_tracker_client;
#[path = "../../latency_tracker/src/owner.rs"]
mod native_latency_tracker_owner;
/// Original LatencyTracker holder facade and selected API issuer in this Framework artifact.
#[path = "../../latency_tracker/src/platform.rs"]
pub mod native_latency_tracker_platform;
#[path = "../../lights_manager/src/owner.rs"]
mod native_lights_manager;
#[path = "../../lights_manager/src/client.rs"]
pub mod native_lights_manager_client;
#[path = "../../line_break_buffered_writer/src/lib.rs"]
pub mod native_line_break_buffered_writer;
#[path = "../../local_services/src/owner.rs"]
pub mod native_local_services;
/// Original Framework DevicePolicyCache read contract, with state retained solely by DPMS.
#[path = "../../device_policy_cache/src/lib.rs"]
pub mod native_device_policy_cache;
#[path = "../../locale_list/src/lib.rs"]
pub mod native_locale_list;
/// Original Framework crate supplied by `libnative_locale_list_client`.
pub mod native_locale_list_client {
    pub use ::native_locale_list_client::LocaleList;
}
#[path = "../../../../location/native/location_request/src/lib.rs"]
pub mod native_location_request;
#[path = "../../lock_pattern_utils/src/owner.rs"]
pub mod native_lock_pattern_utils;
#[path = "../../lock_pattern_utils/src/constructor_client.rs"]
pub mod native_lock_pattern_utils_constructor;
#[path = "../../lock_pattern_utils/src/internal_client.rs"]
pub mod native_lock_settings_internal;
#[path = "../../policy/src/log_decelerate_interpolator.rs"]
pub mod native_log_decelerate_interpolator;
#[path = "../../log/src/output.rs"]
pub mod native_log_output;
#[path = "../../log/src/println.rs"]
mod log_println;

/// Shared original Log operations backed by liblog.
pub mod native_log_println {
    pub use crate::log_println::{
        is_loggable, logger_entry_max_payload, println, println_buffer, println_buffer_nullable,
    };
}
/// Pure Log.e API transport; record production remains in this Framework artifact.
extern crate native_log_sdk;
#[path = "../../log/src/stack_trace.rs"]
pub mod native_log_stack_trace;
#[path = "../../log/src/wtf.rs"]
pub mod native_log_wtf;
#[path = "../../mem_info_reader/src/lib.rs"]
pub mod native_mem_info_reader;
pub use native_mem_info_reader::MemInfoReader;
/// Original Framework crate supplied by `libnative_memory_int_array_client`.
extern crate native_memory_int_array_client;
#[path = "../../message/src/owner.rs"]
pub mod native_message;
/// Original Framework crate supplied by `libnative_message_abi`.
#[cfg(native_framework_libcore)]
#[path = "../../message/src/abi.rs"]
mod native_message_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_message_abi;
/// Original Framework crate supplied by `libnative_message_client`.
pub mod native_message_client {
    pub use ::native_message_client::Message;
}
/// Original owner in the Framework product.
#[path = "../../messenger/src/owner.rs"]
pub mod native_messenger;
#[path = "../../metrics_logger/src/owner.rs"]
pub mod native_metrics_logger;
#[path = "../../metrics_logger/src/client.rs"]
pub mod native_metrics_logger_client;
#[path = "../../network_management/src/lib.rs"]
pub mod native_network_management_client;
#[path = "../../network_policy_manager/src/owner.rs"]
pub mod native_network_policy_manager;
/// Original Framework crate supplied by `libnative_network_policy_manager_client`.
pub mod native_network_policy_manager_client {
    pub use ::native_network_policy_manager_client::{
        LISTENER_DESCRIPTOR, ManagerIntResult, ManagerResult, NetworkPolicyListener,
        NetworkPolicyListenerHandle, NetworkPolicyListenerLocal, NetworkPolicyServiceLocal,
        PolicyString16, SERVICE_DESCRIPTOR,
    };
}
#[path = "../../network_policy/src/owner.rs"]
mod native_network_policy_value;
pub use native_network_policy_value::{NetworkPolicy, RestoredFields};
#[path = "../../network_security_config/src/lib.rs"]
mod native_network_security_config;
#[path = "../../notification/src/lib.rs"]
pub mod native_notification;
/// Stateless C-layout Notification SDK over this artifact's original instances.
#[path = "../../notification/src/sdk.rs"]
mod native_notification_sdk;
#[path = "../../notification/src/builder_recovery.rs"]
pub mod native_notification_builder_recovery;
#[path = "../../notification_channel/src/lib.rs"]
pub mod native_notification_channel;
#[path = "../../condition/src/lib.rs"]
pub mod native_notification_condition;
#[path = "../../notification_history/src/lib.rs"]
pub mod native_notification_history;
#[path = "../../notification_listener/src/lib.rs"]
pub mod native_notification_listener_client;
/// Original owner in the Framework product.
#[path = "../../notification_manager/src/owner.rs"]
mod native_notification_manager;
#[path = "../../notification_manager/src/client.rs"]
pub mod native_notification_manager_client;
#[path = "../../internal_util/notification_messaging/src/lib.rs"]
pub mod native_notification_messaging_util;
#[path = "../../notification_manager/src/policy.rs"]
pub mod native_notification_policy;
#[path = "../../notification/src/process_state.rs"]
mod native_notification_process_state;
/// Original owner in the Framework product.
#[path = "../../ntp_trusted_time/src/owner.rs"]
pub mod native_ntp_trusted_time;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../system/apex/apexd/native_info/src/lib.rs"]
mod native_apex_info;
#[path = "../../overlay_config/src/lib.rs"]
pub mod native_overlay_config;
#[path = "../../overlay_properties/src/lib.rs"]
mod native_overlay_properties;
pub use native_overlay_properties::OverlayProperties;
/// Original owner in the Framework product.
#[path = "../../pac_proxy/src/owner.rs"]
mod native_pac_proxy_manager;
/// Original Framework crate supplied by `libnative_pac_proxy_manager_client`.
pub mod native_pac_proxy_manager_client {
    pub use ::native_pac_proxy_manager_client::{
        PacProxyManagerLocal, PacResult,
    };
}
#[path = "../../../../services/core/native/package/src/package_client.rs"]
pub mod native_package_client;
/// Original PackageUtils operations shared by platform package consumers.
#[path = "../../package_utils/src/lib.rs"]
pub mod native_package_utils;
/// Original modules-utils FastData operations consumed by Framework XML.
#[path = "../../../../../libs/modules-utils/native/fast_data/src/lib.rs"]
pub mod native_fast_data;
/// Original ART FastData specializations without VM array allocation.
#[path = "../../art_fast_data/src/lib.rs"]
mod native_art_fast_data;
/// Original modules-utils binary XML codec shared by Framework consumers.
#[path = "../../../../../libs/modules-utils/native/binary_xml/src/lib.rs"]
mod native_binary_xml;
/// Original Framework PictureInPictureParams default-Builder value owner.
#[path = "../../picture_in_picture_params/src/lib.rs"]
pub mod native_picture_in_picture_params;
#[path = "../../package_manager/src/lib.rs"]
pub mod native_package_framework_cache;
/// Same cached Context ApplicationPackageManager reference-only contract.
extern crate native_package_manager_reference;
pub use native_package_manager_reference::ApplicationPropertyQueryReference;
/// Original immutable PackageManager.Property value owner and Parcelable.
#[path = "../../package_manager/src/property.rs"]
pub mod native_package_manager_property;
extern crate native_package_manager_property_sdk;
#[path = "../../parceled_list_slice/src/lib.rs"]
mod native_parceled_list_slice;
#[path = "../../package_manager/src/context_package.rs"]
mod native_package_manager_context;
#[path = "../../package_manager/src/package_item_info.rs"]
pub mod native_package_item_info;
/// Original Frame PackageStats value; services local-manager state stays in services.jar.
#[path = "../../package_manager/src/package_stats.rs"]
pub mod native_package_stats;
#[path = "../../content/package_monitor/src/lib.rs"]
pub mod native_package_monitor;
#[path = "../../package_parsing/src/lib.rs"]
pub mod native_package_parsing;
#[path = "../../package_partitions/src/lib.rs"]
pub mod native_package_partitions;
/// Original Framework crate supplied by `libnative_package_uid_abi`.
pub mod native_package_uid_abi {
    pub use ::native_package_uid_abi::{
        Complete, DESCRIPTOR, GET_APPLICATION_PROPERTY, IS_PROTECTED_BROADCAST, LocalPackage,
        QUERY_APPLICATION_PROPERTY, StatusRef, from_original_binder, local_interface,
    };
}
#[path = "../../package_manager/src/uid_permission_client.rs"]
pub mod native_package_uid_permission_client;
#[path = "../../path_parser/src/lib.rs"]
mod native_path_parser;
#[path = "../../../../services/core/native/activitymanager/src/pending_intent_client.rs"]
pub mod native_pending_intent_client;
#[path = "../../bundle/src/persistable.rs"]
pub mod native_persistable_bundle;
/// Original Framework crate supplied by `libnative_persistable_bundle_abi`.
#[cfg(native_framework_libcore)]
#[path = "../../bundle/src/persistable_abi.rs"]
mod native_persistable_bundle_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_persistable_bundle_abi;
#[path = "../../../../apex/jobscheduler/framework/native/power_exemption_manager/src/owner.rs"]
pub mod native_power_exemption_manager;
#[path = "../../power_manager/src/client.rs"]
pub mod native_power_manager_client;
#[path = "../../power_manager/src/interface.rs"]
pub mod native_power_manager_interface;
#[path = "../../power_profile/src/lib.rs"]
pub mod native_power_profile;
#[path = "../../../../apex/jobscheduler/framework/native/power_whitelist_manager/src/owner.rs"]
mod native_power_whitelist_manager;
#[path = "../../privacy_indicator_bounds/src/lib.rs"]
pub mod native_privacy_indicator_bounds;
#[path = "../../process_cpu_tracker/src/owner.rs"]
pub mod native_process_cpu_tracker;
#[path = "../../process_cpu_tracker/src/client.rs"]
pub mod native_process_cpu_tracker_client;
#[path = "../../process/src/owner.rs"]
pub mod native_process_name;
#[path = "../../process/src/client.rs"]
mod native_process_name_client;
#[path = "../../process/src/priority_owner.rs"]
pub mod native_process_priority;
/// Original Process proc/task query and same StrictMode/Os consumer, inside Framework.
#[path = "../../process/src/thread_membership.rs"]
pub mod native_process_thread_membership;
#[path = "../../process/src/signal.rs"]
pub mod native_process_signal_client;
#[cfg(native_framework_libcore)]
#[path = "../../process/src/uid.rs"]
pub mod native_process_uid;
/// Original Framework crate supplied by `libnative_process_uid`.
#[cfg(not(native_framework_libcore))]
pub mod native_process_uid {
    pub use ::native_process_uid::{
        get_app_uid_for_sdk_sandbox_uid, is_isolated_uid, is_sdk_sandbox_uid, my_uid,
    };
}
#[path = "../../property_invalidated_cache/src/lib.rs"]
pub mod native_property_invalidated_cache;
/// Original Framework ProgressReporter required by the selected User0 entry.
#[path = "../../progress_reporter/src/lib.rs"]
pub mod native_progress_reporter;
/// Original ProtoInputStream owner and its retained stream failures.
#[path = "../../../../libs/protoutil/rust/input.rs"]
pub mod native_proto_input;
#[path = "../../../../libs/protoutil/rust/output.rs"]
pub mod native_proto_output;
/// Original ProtoOutputStream platform writes using the same ProtoOutputStream owner.
#[path = "../../../../libs/protoutil/rust/java_write.rs"]
pub mod native_proto_output_java;
#[path = "../../protolog/src/client.rs"]
pub mod native_protolog_client;
#[path = "../../protolog/src/owner.rs"]
pub mod native_protolog_owner;
#[path = "../../queued_work/src/owner.rs"]
mod native_queued_work;
#[path = "../../rect/src/lib.rs"]
pub mod native_rect;
#[path = "../../recurrence_rule/src/owner.rs"]
mod native_recurrence_rule;
pub use native_recurrence_rule::{CycleError, PolicyCycleFields, RecurrenceRule, RuleError};
#[path = "../../remote_callback/src/owner.rs"]
pub mod native_remote_callback;
#[path = "../../remote_callback/src/client.rs"]
mod native_remote_callback_client;
pub use native_remote_callback_client::OnResultListener;
#[path = "../../remote_callback_list/src/lib.rs"]
pub mod native_remote_callback_list;
#[path = "../../resources_manager/src/owner.rs"]
mod native_resources_manager;
/// Original Framework crate supplied by `libnative_resources_read_abi`.
pub mod native_resources_read_abi {
    pub use ::native_resources_read_abi::{
        ReadFailure, ResourceReadError,
    };
}
#[path = "../../../../telephony/native/ril_constants/src/lib.rs"]
mod native_ril_constants;
#[path = "../../../../telephony/native/ril_constants/src/client.rs"]
mod native_ril_constants_client;
#[path = "../../ro_system_properties/src/lib.rs"]
pub mod native_ro_system_properties;
/// Process-shared Build and VMRuntime facts.
pub mod native_runtime_abi {
    pub use crate::native_build_runtime_owner::{
        boot_runtime_abi_facts, is_64_bit_instruction_set, BootRuntimeAbiFacts, RuntimeAbiFactsError,
    };
}
/// Original Runtime processor query and process termination.
#[path = "../../../../../../libcore/ojluni/native/runtime/src/owner.rs"]
pub mod native_runtime_shutdown;
#[path = "../../runtimeinit/src/application_state.rs"]
pub mod native_runtimeinit_application_state;
/// Original owner in the Framework product.
#[path = "../../runtimeinit/src/crash_state.rs"]
mod native_runtimeinit_crash_state;
/// Original owner in the Framework product.
#[path = "../../runtimeinit/src/log_streams.rs"]
mod native_runtimeinit_log_streams;
#[path = "../../runtimeinit/src/lib.rs"]
mod native_runtimeinit_managed_crash;
/// Original owner in the Framework product.
#[path = "../../runtimeinit/src/uncaught.rs"]
mod native_runtimeinit_uncaught_handlers;
#[path = "../../runtimeinit/src/wtf.rs"]
mod native_runtimeinit_wtf;
#[path = "../../runtimeinit/src/wtf_client.rs"]
pub mod native_runtimeinit_wtf_client;
/// Original SafeZipPathValidatorCallback, sharing libcore's device publication point.
#[cfg(native_framework_libcore)]
#[path = "../../safe_zip_path_validator/src/lib.rs"]
mod native_safe_zip_path_validator;
#[cfg(not(native_framework_libcore))]
extern crate native_safe_zip_path_validator;
#[path = "../../schedule_calendar/src/lib.rs"]
pub mod native_schedule_calendar;
#[path = "../../screenshot_helper/src/lib.rs"]
pub mod native_screenshot_helper;
#[path = "../../sensor/src/reference.rs"]
pub mod native_sensor_manager_reference;
/// Original owner in the Framework product.
#[path = "../../sensor_privacy_manager/src/owner.rs"]
mod native_sensor_privacy_manager;
#[path = "../../sensor_privacy_manager/src/client.rs"]
mod native_sensor_privacy_manager_client;
pub use native_sensor_privacy_manager_client::SensorPrivacyManager;
/// Original Framework crate supplied by `libnative_service_context_client`.
pub mod native_service_context_client {
    pub use ::native_service_context_client::{
        BuilderContext, Configuration, PackageManager, ServiceClassIdentity, ServiceContext,
    };
}
/// Original internal Service/ActivityThread lifecycle contract, not an APP SDK implementation.
#[path = "../../service/src/lifecycle.rs"]
mod native_service_lifecycle;
pub use native_service_lifecycle::{ServiceLifecycle, ServiceStartArgs};
#[path = "../../content/settings_client/src/name_value_cache_owner.rs"]
mod native_settings_name_value_cache_owner;
#[path = "../../activitythread/shared_preferences_cache/src/owner.rs"]
mod native_shared_preferences_cache_owner;
/// Original Framework crate supplied by `libnative_shared_preferences_client`.
extern crate native_shared_preferences_client;
pub use native_shared_preferences_client::NativeSharedPreferences;
#[path = "../../shared_preferences/src/implementation.rs"]
mod native_shared_preferences_impl;
#[path = "../../shared_preferences/src/owner.rs"]
mod native_shared_preferences_owner;
/// Original Framework PreferenceManager default-preferences owner.
#[path = "../../preference_manager/src/lib.rs"]
mod native_preference_manager;
/// Original android.text.format.Time static operations in this same Framework product.
#[path = "../../text_format_time/src/lib.rs"]
mod native_text_format_time;
#[path = "../../shortcut_info/src/lib.rs"]
pub mod native_shortcut_info;
#[path = "../../shortcut_info/src/client.rs"]
mod native_shortcut_info_client;
#[path = "../../../../telephony/native/sms_application/src/lib.rs"]
mod native_sms_application;
#[path = "../../spline/owner.rs"]
mod native_spline;
pub use native_spline::{ControlPoints, NativeSpline};
/// Original Framework crate supplied by `libnative_sqlite_error_class`.
pub mod native_sqlite_error_class {
    pub use ::native_sqlite_error_class::{
        DatabaseExceptionClass, exception_fields,
    };
}
#[path = "../../sqlite/src/owner.rs"]
pub mod native_sqlite_runtime;
#[path = "../../sqlite/src/client.rs"]
pub mod native_sqlite_runtime_client;
#[path = "../../stat_logger/src/lib.rs"]
pub mod native_stat_logger;
/// Original android.util timed asynchronous result coordination.
#[path = "../../timed_remote_caller/src/lib.rs"]
mod native_timed_remote_caller;
/// Original Android patterns sharing the Core regex owner.
#[path = "../../patterns/src/lib.rs"]
pub mod native_patterns;
#[path = "../../state_set/src/lib.rs"]
mod native_state_set;
/// Original CancellationSignal and its owner-specific Binder transport.
#[path = "../../cancellation_signal/src/lib.rs"]
mod native_cancellation_signal;
/// Original Framework filesystem snapshot and BlockGuard calls.
#[cfg(native_framework_libcore)]
#[path = "../../statfs/src/lib.rs"]
pub mod native_statfs;
/// Filesystem snapshot provided by the reference SDK.
#[cfg(not(native_framework_libcore))]
pub mod native_statfs {
    pub use ::native_statfs::StatFs;
}
#[path = "../../status_bar_notification/src/lib.rs"]
pub mod native_status_bar_notification;
/// Stateless C-layout StatusBarNotification SDK over this artifact's original instances.
#[path = "../../status_bar_notification/src/sdk.rs"]
mod native_status_bar_notification_sdk;
#[path = "../../status_bar_notification/src/log_maker.rs"]
pub mod native_status_bar_notification_log_maker;
#[path = "../../storage/src/lib.rs"]
pub mod native_storage_listener_client;
#[path = "../../storage/src/manager.rs"]
pub mod native_storage_manager;
/// Original Framework crate supplied by `libnative_storage_manager_client`.
pub mod native_storage_manager_client {
    pub use ::native_storage_manager_client::{
        StorageCacheBytesSnapshot, compute_storage_cache_bytes, is_user_key_unlocked,
    };
}
#[path = "../../storage_stats/src/client.rs"]
mod native_storage_stats_client;
#[path = "../../strictmode/src/activitythread_adapter.rs"]
pub mod native_strictmode_activitythread_adapter;
#[path = "../../strictmode/src/lib.rs"]
pub mod native_strictmode_runtime;
/// Original owner in the Framework product.
#[path = "../../strictmode/src/span_owner.rs"]
mod native_strictmode_span_owner;
#[path = "../../strictmode/src/vm_abi.rs"]
mod native_strictmode_vm_abi;
#[path = "../../../../telephony/native/manager/src/subscription_cache.rs"]
mod native_subscription_manager_cache;
#[path = "../../../../telephony/native/manager/src/subscription.rs"]
pub mod native_subscription_manager_client;
/// Original android.view.Surface native-window owner, folded into this Framework.
#[path = "../../surface/src/lib.rs"]
pub mod native_surface;
/// Original BLASTBufferQueue wrapper over mature libgui, folded into this Framework.
#[path = "../../blast_buffer_queue/src/lib.rs"]
mod native_blast_buffer_queue;
#[path = "../../surface_control/src/lib.rs"]
pub mod native_surface_control_client;

/// Original Framework MagnificationSpec object used by window magnification.
#[path = "../../magnification_spec/src/lib.rs"]
pub mod native_magnification_spec;
/// Original Framework InputWindowHandle value owner for ActivityRecordInputSink.
#[path = "../../input_window_handle/src/lib.rs"]
pub mod native_input_window_handle;
#[path = "../../input_application_handle/src/lib.rs"]
pub mod native_input_application_handle;
/// Original android.os.UpdateLock constructor and same token-monitor state.
#[path = "../../update_lock/src/lib.rs"]
pub mod native_update_lock;
/// Original android.app.slice.Slice and SliceItem Parcelable owners.
#[path = "../../slice/src/lib.rs"]
pub mod native_slice;
/// Original android.app.slice.SliceSpec Parcelable owner.
#[path = "../../slice_spec/src/lib.rs"]
pub mod native_slice_spec;
/// Original android.app.slice.SliceManager constructor owner in this same Framework artifact.
#[path = "../../slice_manager/src/lib.rs"]
pub mod native_slice_manager;
/// Original immutable Framework key-interception snapshot.
#[path = "../../key_interception_info/src/lib.rs"]
pub mod native_key_interception_info;
#[path = "../../graphics_region_iterator/src/lib.rs"]
mod native_graphics_region_iterator;
pub use native_graphics_region_iterator::RegionIterator;
#[path = "../../surface_control/src/refresh_rate_range.rs"]
mod native_surface_control_range;
#[path = "../../surface_session/src/lib.rs"]
mod native_surface_session_client;
pub use native_surface_session_client::SurfaceSession;
#[path = "../../content/src/sync_adapters_cache.rs"]
pub mod native_sync_adapters_cache;
#[path = "../../content/src/status_observer_contract.rs"]
pub mod native_sync_status_observer_contract;
#[path = "../../resources/src/system_assets.rs"]
pub mod native_system_assets;
#[path = "../../resources/src/system_assets_client.rs"]
mod native_system_assets_client;
/// Original android.util JSON owner, within the shared Framework product.
#[path = "../../json/src/lib.rs"]
mod native_android_util_json;
/// Original android.util.Base64, distinct from Core java.util.Base64.
#[path = "../../base64/src/lib.rs"]
pub mod native_android_util_base64;
/// Original Framework modified-UTF8 specialization over the shared ART algorithms.
#[path = "../../charset_utils/src/lib.rs"]
pub mod native_android_util_charset_utils;

/// Original android.os.SystemService owner, inside this Framework product.
#[path = "../../system_service/src/lib.rs"]
pub mod native_os_system_service;

/// Original android.os power value types, owned by this Framework product.
#[path = "../../power_manager/src/values.rs"]
pub mod native_power_manager_values;

/// Original android.os.BatteryProperty parcelable owner.
#[path = "../../battery_property/src/lib.rs"]
mod native_battery_property;

/// Original SystemClock implementation retained once in Framework.
#[path = "../../system_clock/src/owner.rs"]
pub mod native_system_clock_client;
#[path = "../../system_config_file_commit_logger/src/lib.rs"]
mod native_system_config_file_commit_logger;
pub use native_system_config_file_commit_logger::SystemConfigFileCommitEventLogger;
/// Original SystemConfigManager and its local Binder contract.
#[path = "../../system_config_manager/src/lib.rs"]
pub mod native_system_config_manager;
#[path = "../../system_properties/src/lib.rs"]
pub mod native_system_properties;
#[path = "../../system_properties/src/callback_owner.rs"]
pub mod native_system_properties_callbacks;
/// Complete value/native members of the same original SystemProperties owner.
#[path = "../../system_properties/src/property_owner.rs"]
pub mod native_system_properties_values_owner;
#[cfg(native_framework_libcore)]
#[path = "../../system_properties/src/set_sdk.rs"]
mod native_system_properties_write;
#[cfg(not(native_framework_libcore))]
extern crate native_system_properties_write;
#[path = "../../resources/src/system_resources.rs"]
pub mod native_system_resources;
/// Original Framework crate supplied by `libnative_system_resources_client`.
pub mod native_system_resources_client {
    pub use crate::native_framework_resources::typed_value::complex_to_float;
    pub use ::native_system_resources_client::{
        AssetManager, PackageResources, ResourceReadError, Resources, Theme, TypedArray,
        XmlResourceAttribute, XmlResourceError, XmlResourceParser,
        storage_volume_strings, styleables, system_boolean_classified,
        system_named_identifier, system_string_classified,
    };
}
#[path = "../../sensor/src/lib.rs"]
pub mod native_system_sensor_manager;
/// Original owner in the Framework product.
#[path = "../../activitythread/src/system_service_registry_static_owner.rs"]
mod native_system_service_registry_static;
#[path = "../../activitythread/src/system_service_registry_static_client.rs"]
mod native_system_service_registry_static_client;
#[path = "../../systemui_system_properties_flags/src/owner.rs"]
mod systemui_system_properties_flags;
pub use systemui_system_properties_flags::{FlagError, FlagErrorKind, SystemUiFlagResolver};
#[path = "../../../../telecomm/native/src/manager_owner.rs"]
mod native_telecom_manager;
#[path = "../../../../telecomm/native/src/manager_client.rs"]
pub mod native_telecom_manager_client;
/// Original TelephonyCallback and PhoneStateListener.
#[path = "../../telephony_callback/src/owner.rs"]
pub mod native_telephony_callback;
#[path = "../../../../telephony/native/manager/src/lib.rs"]
pub mod native_telephony_manager_current_path;
#[path = "../../../../telephony/common/native/src/permissions.rs"]
pub mod native_telephony_permissions;
/// Original TelephonyRegistryManager.
#[path = "../../telephony_registry_manager/src/owner.rs"]
pub mod native_telephony_registry_manager;
pub use native_telephony_registry_manager::create_carrier_callback;
#[path = "../../../../telephony/native/rlog/src/lib.rs"]
mod native_telephony_rlog;
#[cfg(native_framework_libcore)]
#[path = "../../../../../../system/libsysprop/native/telephony/src/lib.rs"]
mod native_telephony_properties;
#[path = "../../../../telephony/native/manager/src/service_handles.rs"]
mod native_telephony_service_handles;
#[path = "../../test_utility_service/src/lib.rs"]
pub mod native_test_utility_service_client;
#[path = "../../text_utils/src/lib.rs"]
mod native_text_utils_layout_direction;
#[path = "../../text_utils/src/safe_label.rs"]
mod native_text_utils_safe_label;
#[path = "../../thermal_service/src/lib.rs"]
pub mod native_thermal_service_interface;
/// Stateless Throwable constructor/readout SDK into the original shared CoreOj owner.
pub mod native_throwable_sdk {
    pub use ::native_throwable_sdk::{
        CatchMembership, Throwable, add_suppressed, array_index_out_of_bounds,
        array_index_out_of_bounds_message, borrowed_readout, buffer_underflow_failure,
        callback_failure_from_print_completion, callback_failure_to_string, catch_membership,
        class_cast_message, concurrent_modification_failure, constructor_failure, eof_failure,
        exception_message, from_constructor, has_catch_membership, illegal_argument_message,
        illegal_state_message, illegal_state_message_cause, index_out_of_bounds_failure,
        index_out_of_bounds_message, invocation_target_exception_cause, io_message, is_exception,
        linkage_error_message, negative_array_size_message, null_pointer_failure,
        null_pointer_message, number_format_message, out_of_memory_failure, print_callback_failure,
        print_completion_from_callback_failure, retained_cause, runtime_exception_cause,
        runtime_exception_declared, runtime_exception_declared_cause,
        runtime_exception_declared_message, runtime_exception_message,
        runtime_exception_message_cause, security_message, string_index_out_of_bounds_message,
        suppress_close, throwable_message, unsupported_operation_message,
    };
}
#[path = "../../time_utils/src/owner.rs"]
pub mod native_time_utils;
/// Original com.android.internal.os.TimeoutRecord owner in this same Framework product.
#[path = "../../timeout_record/src/lib.rs"]
pub mod native_timeout_record;
#[path = "../../timedetector/src/lib.rs"]
pub mod native_timedetector_client;
#[path = "../../trace_buffer/src/client.rs"]
mod native_trace_buffer_client;
#[path = "../../trace_buffer/src/owner.rs"]
pub mod native_trace_buffer_owner;
/// Android util backup stream support in the original Framework artifact.
#[path = "../../util_persistence/src/lib.rs"]
mod native_util_persistence;
#[cfg(native_framework_libcore)]
#[path = "../../trace/src/lib.rs"]
pub mod native_trace_client;
/// Original Framework crate supplied by `libnative_trace_client`.
#[cfg(not(native_framework_libcore))]
pub mod native_trace_client {
    pub use ::native_trace_client::{
        TAG_ACTIVITY_MANAGER, TAG_NETWORK, TAG_VIBRATOR, TRACE_TAG_ACTIVITY_MANAGER,
        async_trace_begin, async_trace_begin_utf16, async_trace_end, async_trace_end_utf16,
        async_trace_for_track_begin, async_trace_for_track_end, instant, is_tag_enabled,
        trace_begin, trace_begin_utf16, trace_counter, trace_counter_utf16, trace_end,
    };
}
/// Complete android.os.Trace Java class and API owner in this Frame product.
#[path = "../../trace/src/owner.rs"]
mod native_trace_owner;
#[path = "../../policy/src/transition_animation.rs"]
pub mod native_transition_animation;
/// Original owner in the Framework product.
#[path = "../../trust/src/owner.rs"]
mod native_trust_manager;
#[path = "../../trust/src/client.rs"]
mod native_trust_manager_client;
#[path = "../../tunnel_mode_enabled_listener/src/lib.rs"]
pub mod native_tunnel_mode_enabled_listener_client;
/// Original owner in the Framework product.
#[path = "../../uevent/src/owner.rs"]
pub mod native_uevent_owner;
#[path = "../../ui_event_logger/src/lib.rs"]
pub mod native_ui_event_logger;
/// Original InteractionJankMonitor singleton and constructor's registered worker/listeners.
#[path = "../../interaction_jank_monitor/src/lib.rs"]
mod native_interaction_jank_monitor;
/// Stateless ComponentName API issuer, sharing the original Intent owner in this artifact.
#[path = "../../intent/src/component_sdk_owner.rs"]
mod native_component_name_sdk_owner;
#[path = "../../ui_mode/src/lib.rs"]
pub mod native_ui_mode_manager_interface;
#[path = "../../uri/src/lib.rs"]
pub mod native_uri;
/// Original Framework Uri capability leaf, not a second URI owner.
extern crate native_uri_abi;
pub use native_uri_abi::UriReference;
/// Stateless APP client for the original Framework Uri/Builder/Matcher owners.
pub mod native_uri_client {
    pub use ::native_uri_client::Uri;
}
#[path = "../../uri/src/encode.rs"]
pub mod native_uri_encode;
#[path = "../../uri_grants_manager/src/lib.rs"]
pub mod native_uri_grants_manager;
/// Original owner in the Framework product.
#[path = "../../usage_stats/src/owner.rs"]
pub mod native_usage_stats_value;
/// Original Framework crate supplied by `libnative_usage_stats_value_abi`.
#[cfg(native_framework_libcore)]
#[path = "../../usage_stats/src/abi.rs"]
mod native_usage_stats_value_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_usage_stats_value_abi;
/// Original Framework crate supplied by `libnative_usage_stats_value_client`.
extern crate native_usage_stats_value_client;
#[cfg(native_framework_libcore)]
#[path = "../../user_handle/src/lib.rs"]
pub mod native_user_handle;
/// Original Framework crate supplied by `libnative_user_handle`.
#[cfg(not(native_framework_libcore))]
pub mod native_user_handle {
    pub use ::native_user_handle::{
        MAX_EXTRA_USER_HANDLE_CACHE_SIZE, USER_ALL, USER_NULL, USER_SYSTEM, format_uid, get_app_id,
        get_cache_app_gid_for_user, get_shared_app_gid, get_shared_app_gid_for_user, get_uid,
        get_user_id, is_core,
    };
}
/// Original UserHandle object/cache state, shared only by the Framework artifact.
#[path = "../../user_handle/src/object.rs"]
mod native_user_handle_object;
#[path = "../../user_info/src/lib.rs"]
pub mod native_user_info;
#[path = "../../user_info/src/client.rs"]
mod native_user_info_client;
#[path = "../../user_manager/src/owner.rs"]
pub mod native_user_manager;
#[path = "../../user_manager/src/abi.rs"]
pub mod native_user_manager_mode_abi;
#[path = "../../user_package/src/lib.rs"]
pub mod native_user_package;
#[path = "../../util/local_log/src/lib.rs"]
pub mod native_util_local_log;
pub use native_util_local_log::LocalLog;
#[path = "../../value_animator/src/lib.rs"]
pub mod native_value_animator;
#[path = "../../value_animator/src/client.rs"]
pub mod native_value_animator_client;
#[path = "../../vibrator/src/attributes.rs"]
pub mod native_vibration_attributes;
#[path = "../../vibrator/src/config.rs"]
pub mod native_vibration_config;
#[path = "../../vibrator/src/effect.rs"]
pub mod native_vibration_effect;
#[path = "../../vibrator/src/lib.rs"]
pub mod native_vibrator_client;
/// Stateless SDK reference to the Context-cached Vibrator manager.
extern crate native_vibrator_reference;
#[path = "../../vibrator/src/info.rs"]
pub mod native_vibrator_info;
#[path = "../../vibrator/src/manager_abi.rs"]
pub mod native_vibrator_manager_abi;
#[path = "../../gravity/src/lib.rs"]
mod native_view_gravity;
/// Original Framework View/ViewGroup allocations; APPs use the separate stateless SDK.
#[path = "../../view/src/lib.rs"]
pub mod native_view;
/// Original AbsSavedState shared data owner, folded once in Framework.
#[path = "../../abs_saved_state/src/lib.rs"]
pub mod native_abs_saved_state;
/// Original ParcelableParcel shared data owner.
#[path = "../../parcelable_parcel/src/lib.rs"]
mod native_parcelable_parcel;
/// Original View.BaseSavedState entity, not another View allocation.
#[path = "../../view/src/base_saved_state.rs"]
mod native_view_base_saved_state;
/// Actual TextView.SavedState light field declarations, without a View edge.
#[path = "../../text_view/src/saved_state_fields.rs"]
mod native_text_view_saved_state_fields;
#[path = "../../animator/src/lib.rs"]
mod native_animator;
#[path = "../../autofill_id/src/lib.rs"]
mod native_autofill_id;
#[path = "../../gesture_detector/src/lib.rs"]
pub mod native_gesture_detector;
#[path = "../../handwriting_initiator/src/lib.rs"]
mod native_handwriting_initiator;
#[path = "../../ime_focus_controller/src/lib.rs"]
mod native_ime_focus_controller;
#[path = "../../ime_tracker/src/metrics.rs"]
mod native_ime_tracker_metrics;
#[path = "../../input_bind_result/src/lib.rs"]
pub mod native_input_bind_result;
#[path = "../../input_event_assigner/src/lib.rs"]
mod native_input_event_assigner;
#[path = "../../input_event_compat_processor/src/lib.rs"]
mod native_input_event_compat_processor;
#[path = "../../input_event_consistency_verifier/src/lib.rs"]
mod native_input_event_consistency_verifier;
#[path = "../../input_settings/src/lib.rs"]
mod native_input_settings;
#[path = "../../insets_animation_thread/src/lib.rs"]
mod native_insets_animation_thread;
#[path = "../../insets_controller/src/lib.rs"]
mod native_insets_controller;
#[path = "../../pending_insets_controller/src/reference.rs"]
mod native_pending_insets_controller_reference;
#[path = "../../pending_insets_controller/src/lib.rs"]
mod native_pending_insets_controller;
#[path = "../../phone_fallback_event_handler/src/lib.rs"]
mod native_phone_fallback_event_handler;
#[path = "../../surface_sync_group/src/lib.rs"]
mod native_surface_sync_group;
#[path = "../../text_layout/src/lib.rs"]
mod native_text_layout;
/// SAME original paragraph objects/pool shared by Layout and TextUtils.
#[path = "../../text_layout/src/measurement.rs"]
mod native_text_measured_paragraph;
/// Original TextUtils UTF-16 predicate without a Layout authority back-edge.
#[path = "../../text_utils/src/characters.rs"]
mod native_text_utils_characters;
/// Original android.graphics.text.MeasuredText within this same Framework artifact.
#[path = "../../../../graphics/native/measured_text/src/lib.rs"]
mod native_measured_text;
/// Original android.graphics.text.LineBreaker/Result within this same Framework artifact.
#[path = "../../../../graphics/native/line_breaker/src/lib.rs"]
mod native_line_breaker;
/// Same original immutable LineBreakConfig/Builder and class-static NONE.
#[path = "../../../../graphics/native/line_breaker/src/configuration.rs"]
mod native_line_break_config;
#[path = "../../threaded_renderer/src/reference.rs"]
mod native_threaded_renderer_reference;
#[path = "../../threaded_renderer/src/lib.rs"]
mod native_threaded_renderer;
#[path = "../../view_context/src/lib.rs"]
mod native_view_context;
#[path = "../../view_frame_info/src/lib.rs"]
mod native_view_frame_info;
#[path = "../../view_root_impl/src/instance.rs"]
mod native_view_root_impl_instance;
#[path = "../../view_tree_observer/src/lib.rs"]
mod native_view_tree_observer;
#[path = "../../window_manager/src/registry.rs"]
mod native_window_manager_global_registry;
/// Original StartingWindowRemovalInfo empty constructor, not another window owner.
#[path = "../../starting_window_removal_info/src/lib.rs"]
mod native_starting_window_removal_info;
#[path = "../../window_manager/src/views.rs"]
mod native_window_manager_global_views;
#[path = "../../window_on_back_invoked_dispatcher/src/lib.rs"]
mod native_window_on_back_invoked_dispatcher;
#[path = "../../../../graphics/native/outline/src/lib.rs"]
pub mod native_graphics_outline;
#[path = "../../../../../../libnativehelper/native/jni_help/src/lib.rs"]
mod native_jni_help;
/// Original process-shared ViewConfiguration values and cache.
#[path = "../../view_configuration/src/lib.rs"]
pub mod native_view_configuration;
/// Original immutable WindowInsets/Builder owner, folded into this same Framework.
#[path = "../../window_insets/src/lib.rs"]
pub mod native_window_insets;
/// Original immutable Insets and canonical NONE owner, not an APP-side copy.
#[path = "../../../../graphics/native/insets/src/lib.rs"]
mod native_graphics_insets;
/// Original FrameLayout allocation, preserving its same inherited ViewGroup.
#[path = "../../frame_layout/src/lib.rs"]
mod native_frame_layout;
#[path = "../../edge_effect/src/lib.rs"]
mod native_edge_effect;
#[path = "../../edge_effect/src/sdk.rs"]
mod native_edge_effect_sdk_owner;
#[path = "../../view_configuration/src/sdk.rs"]
mod native_view_configuration_sdk_owner;
#[path = "../../rect/src/sdk_owner.rs"]
mod native_rect_sdk_owner;
#[path = "../../view_root_impl/src/owner.rs"]
mod native_view_root_impl;
/// Original Framework crate supplied by `libnative_view_root_impl_client`.
pub mod native_view_root_impl_client {
    pub use ::native_view_root_impl_client::client_transient;
}
#[path = "../../wallpaper_manager/src/lib.rs"]
pub mod native_wallpaper_manager;
/// Original Framework crate supplied by `libnative_wallpaper_manager_client`.
extern crate native_wallpaper_manager_client;
#[path = "../../window_configuration/src/lib.rs"]
mod native_window_configuration;
pub use native_window_configuration::WindowConfiguration;
#[path = "../../window_container_token/src/lib.rs"]
pub mod native_window_container_token_client;
/// Original DisplayAreaInfo configuration/token/CREATOR owner.
#[path = "../../display_area_info/src/lib.rs"]
pub mod native_display_area_info;
/// Original mutable WindowContainerTransaction owner; no APP operation state copies.
#[path = "../../window_container_transaction/src/lib.rs"]
pub mod native_window_container_transaction;
/// Original display-change controller/callback object/proxy owners.
#[path = "../../display_change/src/lib.rs"]
pub mod native_display_change;
#[path = "../../window_infos_listener/src/lib.rs"]
pub mod native_window_infos_listener_client;
#[path = "../../window_manager/src/global.rs"]
mod native_window_manager_global;
/// The original WMG Session cache and complete getWindowSession path on its same class monitor.
#[path = "../../window_manager/src/session.rs"]
mod native_window_manager_global_session;
#[path = "../../window_manager/src/client.rs"]
pub mod native_window_manager_global_client;
#[path = "../../window_manager/src/pointer_event_listener.rs"]
pub mod native_window_manager_policy_constants;
/// Original owner in the Framework product.
#[path = "../../window_manager_policy_thread/src/owner.rs"]
pub mod native_window_manager_policy_thread;
#[path = "../../window_token/src/lib.rs"]
pub mod native_window_token_client;
#[path = "../../xml/src/lib.rs"]
pub mod native_xml;
/// Original AttributeSet interface shared by XML and resource parser owners.
#[path = "../../xml/src/attribute_set.rs"]
pub mod native_attribute_set;
#[path = "../../xml/src/resource_cursor.rs"]
pub mod native_xml_utils_resource_cursor;
#[path = "../../xml/src/value.rs"]
mod native_xml_utils_value;
#[path = "../../zen_mode_config/src/lib.rs"]
pub mod native_zen_mode_config;
#[path = "../../zen_mode_diff/src/lib.rs"]
pub mod native_zen_mode_diff;
#[path = "../../zen_policy/src/lib.rs"]
pub mod native_zen_policy;
/// Original ZygoteProcess checked start failure and RuntimeException wrapping.
#[path = "../../zygote_process/src/lib.rs"]
pub mod native_zygote_process;
#[path = "../../zygote/src/resource_preload.rs"]
mod native_zygote_resource_preload;
#[path = "../../zygote/src/runtime_init.rs"]
mod native_zygote_runtime_init;
pub use native_zygote_runtime_init::initialize_runtime_prefix;
/// Public Context SDK client projection of the original Framework API.
pub mod native_context_sdk {
    pub use ::native_context_sdk::{
        BroadcastDelivery, BroadcastPendingResult, ContentUri, Context, IntentFilter,
        NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeContentObserverTransport,
        ReceivedIntent, ReceiverCallbackError, ReceiverRegistrationSpec, SystemService, null_pointer_failure,
    };
}
/// Original Context content APIs and canonical owned errors, without unrelated managers.
pub mod native_context_content_sdk {
    pub use ::native_context_content_sdk::{
        ContentObserverChange, ContentResolver, ContentUri, NativeContentObserverTransport,
        content_resolver,
    };
}
/// C-only Context SDK data and completion contracts.
pub mod native_context_sdk_abi {
    pub use ::native_context_sdk_abi::SystemService;
}
/// Opaque SDK lifetime of the original ContentResolver.
pub mod native_content_resolver_sdk {
    pub use ::native_content_resolver_sdk::ContentResolverClient;
}
/// Original Content error carriers and failure leases.
extern crate native_content_error;
/// Pure APP Settings read projection over the original Framework provider holder.
pub mod native_settings_app_sdk {
    pub use ::native_settings_app_sdk::global_long;
}
/// Original Settings.Config SDK holder projection, without another provider/cache owner.
pub mod native_settings_config_sdk {
    pub use ::native_settings_config_sdk::Config;
}
/// Original Settings scalar SDK holder projection.
extern crate native_settings_int_sdk;
pub use native_settings_int_sdk::NativeSettingsIntClient;
/// Original PackageManagerInternal facade; its actual LocalService remains Package-owned.
#[path = "../../package_manager_internal/src/lib.rs"]
pub mod native_package_manager_internal_client;

// Original UserDictionary/ContentProvider path; state stays in its Framework owners.
/// Original Framework crate supplied by `libnative_content_provider_abi`.
extern crate native_content_provider_abi;
#[path = "../../content/src/provider.rs"]
mod native_content_provider;
/// Original android.app.slice.SliceProvider derived owner, in this shared Framework artifact.
#[path = "../../slice_provider/src/owner.rs"]
mod native_slice_provider;
/// Pure public SliceProvider SDK; no platform derived state is allocated in the APK.
#[path = "../../slice_provider/src/client.rs"]
mod native_slice_provider_client;
/// Original android.provider superclass; prefix state is shared only in Framework.
#[path = "../../search_indexables_provider/src/lib.rs"]
mod native_search_indexables_provider;
#[path = "../../content/src/provider_client.rs"]
mod native_content_provider_client;
/// Original Framework crate supplied by `libnative_content_values_abi`.
extern crate native_content_values_abi;
#[path = "../../content/src/values_owner.rs"]
mod native_content_values;
/// Original per-Provider statistics instance, not an APP-local mirror.
#[path = "../../provider_access_stats/src/lib.rs"]
mod native_provider_access_stats;
/// Original Framework crate supplied by `libnative_database_cursor_abi`.
extern crate native_database_cursor_abi;
#[path = "../../database_cursor/src/lib.rs"]
pub mod native_database_cursor;
/// Original Framework crate supplied by `libnative_database_cursor_client`.
extern crate native_database_cursor_client;
#[path = "../../sqlite/src/query_builder_abi.rs"]
mod native_sqlite_query_builder_abi;
/// Original Framework crate supplied by `libnative_content_provider_image_abi`.
pub mod native_content_provider_image_abi {
    pub use ::native_content_provider_image_abi::OperationsV3;
}
#[path = "../../text_services_manager/src/lib.rs"]
mod native_text_services_manager;
/// Original Bitmap peer/value owner over the existing shared HWUI codec and allocator.
#[path = "../../../../graphics/native/bitmap/src/lib.rs"]
pub mod native_bitmap;
/// Original WallpaperColors owner, using the same shared Bitmap/Palette components.
#[path = "../../wallpaper_colors/src/lib.rs"]
pub mod native_wallpaper_colors;
/// Original Wallpaper Binder package, shared by the real Service and Connection consumers.
#[path = "../../wallpaper_service/src/lib.rs"]
pub mod native_wallpaper_service;
/// Original ParcelFileDescriptor owner shared by WallpaperManager and services.
#[path = "../../parcel_file_descriptor/src/lib.rs"]
pub mod native_parcel_file_descriptor;
/// Original PFD fromData construction within this Framework artifact.
#[path = "../../parcel_file_descriptor/data/src/lib.rs"]
mod native_parcel_file_descriptor_data;
/// Original Framework JournaledFile owner, shared with the wallpaper authority.
#[path = "../../internal_util/journaled_file/src/lib.rs"]
pub mod native_journaled_file;
/// Original Framework SELinux owner over the mature shared libselinux.
#[path = "../../selinux/src/lib.rs"]
pub mod native_selinux;
/// Original internal graphics Palette and selected quantizers, not Wallpaper service state.
#[path = "../../internal_graphics/palette/src/lib.rs"]
mod native_internal_graphics_palette;
/// Original internal graphics CAM state/value owner.
#[path = "../../internal_graphics/cam/src/lib.rs"]
mod native_internal_graphics_cam;
/// Original internal graphics ColorUtils owner.
#[path = "../../internal_graphics/color_utils/src/lib.rs"]
mod native_internal_graphics_color_utils;
/// Original ContrastColorUtil calculations in this shared Framework artifact.
#[path = "../../internal_util/contrast_color_util/src/lib.rs"]
mod native_contrast_color_util;

// Same original shared artifact; package owners are not separate installed DSOs.
#[cfg(target_os = "android")]
#[path = "../../../../opengl/native/gl_utils/src/lib.rs"]
pub mod native_gl_utils;
#[cfg(target_os = "android")]
#[path = "../../layout_transition/src/lib.rs"]
mod native_layout_transition;
#[cfg(target_os = "android")]
#[path = "../../gesture_detector/src/sdk_owner.rs"]
mod native_gesture_detector_sdk_owner;
#[cfg(target_os = "android")]
#[path = "../../app_prediction/src/values.rs"]
mod native_app_prediction_values;
#[cfg(target_os = "android")]
#[path = "../../pooled_lambda/src/lib.rs"]
pub mod native_pooled_lambda;
#[cfg(target_os = "android")]
#[path = "../../appwidget_host/src/lib.rs"]
mod native_appwidget_host;
#[cfg(target_os = "android")]
#[path = "../../appwidget_host/src/sdk_owner.rs"]
mod native_appwidget_host_sdk_owner;

/// Original selected class/API facet, in the same Framework artifact.
#[path = "../../autofill_manager/src/reference.rs"]
mod native_autofill_manager_reference;

/// Original selected class/API facet, in the same Framework artifact.
#[path = "../../autofill_manager/src/lib.rs"]
mod native_autofill_manager;

/// Original selected class/API facet, in the same Framework artifact.
#[path = "../../cursor_anchor_info/src/lib.rs"]
mod native_cursor_anchor_info;

/// Original selected class/API facet, in the same Framework artifact.
#[path = "../../edit_text/src/lib.rs"]
mod native_edit_text;

/// Original selected class/API facet, in the same Framework artifact.
#[path = "../../editor/src/lib.rs"]
mod native_editor;

/// Original selected class/API facet, in the same Framework artifact.
#[path = "../../spell_check_span/src/lib.rs"]
mod native_spell_check_span;

/// Original selected class/API facet, in the same Framework artifact.
#[path = "../../text_classification_manager/src/constants.rs"]
mod native_text_classification_constants;

/// Original selected class/API facet, in the same Framework artifact.
#[path = "../../text_view_receive_content/src/lib.rs"]
mod native_text_view_receive_content;

/// Original selected class/API facet, in the same Framework artifact.
#[path = "../../undo_manager/src/lib.rs"]
mod native_undo_manager;

/// Original selected class/API facet, in the same Framework artifact.
#[path = "../../text_style/src/dynamic_drawable_abi.rs"]
mod native_dynamic_drawable_span_abi;

/// Original ImageView constructor/attach owner in this same Framework artifact.
#[path = "../../image_view/src/lib.rs"]
mod native_image_view;

// Selected original owner fragments; no separate shared artifact is created.
#[path = "../../container_helpers/src/lib.rs"]
pub mod native_container_helpers;
#[path = "../../growing_array_utils/src/lib.rs"]
pub mod native_growing_array_utils;
#[path = "../../sparse_int_array/src/lib.rs"]
mod native_sparse_int_array;
#[path = "../../sparse_array/src/object_sdk.rs"]
mod native_sparse_array_sdk_owner;
#[path = "../../observable/src/lib.rs"]
mod native_database_observable;
#[path = "../../adapter/src/lib.rs"]
mod native_adapter;
#[path = "../../popup_window/src/lib.rs"]
mod native_popup_window;
// Menu popup presenters and their public owners are added with the remaining menu chain.
#[allow(dead_code)]
#[path = "../../menu/src/lib.rs"]
mod native_menu;
#[path = "../../relative_layout/src/lib.rs"]
mod native_relative_layout;
#[path = "../../button/src/lib.rs"]
mod native_button;

// Original selected cold component owners in their existing product.
#[path = "../../screen_decorations_utils/src/sdk_owner.rs"]
mod native_screen_decorations_utils_sdk_owner;
#[path = "../../orientation_event_listener/src/lib.rs"]
mod native_orientation_event_listener;
#[path = "../../touch_delegate/src/lib.rs"]
mod native_touch_delegate;
#[path = "../../sparse_boolean_array/src/lib.rs"]
mod native_sparse_boolean_array;
#[path = "../../../../graphics/native/geometry/src/lib.rs"]
mod native_geometry;

// Original selected Framework owner fragments; no separate installed artifact.
#[path = "../../accessibility_node_info/src/lib.rs"]
mod native_accessibility_node_info;
#[path = "../../../../graphics/native/path_measure/src/owner.rs"]
mod native_graphics_path_measure_sdk_owner;

/// Original gesture-exclusion listener Stub/Proxy, resident only in Framework.
#[path = "../../system_gesture_exclusion_listener/src/lib.rs"]
pub mod native_system_gesture_exclusion_listener;

/// Original GraphicsStats request/renderer protocol.
#[path = "../../graphics_stats/src/lib.rs"]
mod native_graphics_stats;
/// Original GraphicsStatsService, resident once in this Framework.
#[path = "../../graphics_stats/src/service.rs"]
pub mod native_graphics_stats_service;
/// Original SharedMemory owner with the same Core FD and mapping.
#[path = "../../shared_memory/src/lib.rs"]
pub mod native_shared_memory;
#[path = "../../memory_file/src/lib.rs"]
mod native_memory_file;
#[path = "../../performance_hint_manager/src/lib.rs"]
mod native_performance_hint_manager;
/// Original reached DumpUtils permission checks.
#[path = "../../internal_util/dump_utils/src/lib.rs"]
mod native_dump_utils;

// Original Connectivity client owners, compiled with the platform Framework.
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/mac_address/src/lib.rs"]
pub mod native_mac_address;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/captive_portal_data/src/owner.rs"]
mod native_connectivity_captive_portal_data;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/connectivity_manager/src/owner.rs"]
pub mod native_connectivity_manager;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/dns_resolver_service_manager/src/lib.rs"]
pub mod native_dns_resolver_service_manager;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/ip_prefix/src/owner.rs"]
mod native_connectivity_ip_prefix;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/link_address/src/owner.rs"]
mod native_connectivity_link_address;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/network/src/owner.rs"]
mod native_network;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/network_request/src/owner.rs"]
pub mod native_network_request;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/network_utils/src/owner.rs"]
mod native_connectivity_network_utils;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/network_values/src/owner.rs"]
pub mod native_connectivity_network_values;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/proxy_info/src/owner.rs"]
mod native_connectivity_proxy_info;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework/native/route_info/src/owner.rs"]
mod native_connectivity_route_info;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework-t/native/network_stats/src/lib.rs"]
pub mod native_network_stats;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework-t/native/network_stats_collection/src/owner.rs"]
mod native_network_stats_collection;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework-t/native/network_stats_manager/src/owner.rs"]
mod native_network_stats_manager;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework-t/native/network_template/src/owner.rs"]
mod native_network_template;
#[cfg(target_os = "android")]
#[path = "../../../../../../packages/modules/Connectivity/framework-t/native/traffic_stats/src/owner.rs"]
mod native_traffic_stats;
#[cfg(target_os = "android")]
#[path = "../../../../../../frameworks/libs/net/common/native/mac_address_utils/src/lib.rs"]
mod native_mac_address_utils;
#[cfg(target_os = "android")]
#[path = "../../../../../../frameworks/libs/net/common/native/network_stack_constants/src/lib.rs"]
mod native_network_stack_constants;
#[cfg(target_os = "android")]
#[path = "../../../../../../frameworks/libs/net/common/native/net_utils/src/owner.rs"]
mod native_net_utils;
#[cfg(target_os = "android")]
pub use native_location_permission_checker::LocationPermissionChecker;
#[cfg(target_os = "android")]
pub use native_modules_utils_background_thread::BackgroundThread as ConnectivityBackgroundThread;

/// Original Framework connectivity metrics values and generated Binder declarations.
#[path = "../../net_metrics/src/lib.rs"]
pub mod native_net_metrics;
/// Original synchronous TokenBucket fields, with no timer or worker.
#[path = "../../token_bucket/src/lib.rs"]
pub mod native_token_bucket;
/// Original bounded RingBuffer utility.
#[path = "../../ring_buffer/src/lib.rs"]
pub mod native_ring_buffer;
/// Original mutable IntArray value used by connectivity metrics.
#[path = "../../int_array/src/lib.rs"]
mod native_int_array;
/// Original NetworkStack permission helper, using the same Context authority.
#[path = "../../network_stack/src/lib.rs"]
pub mod native_network_stack;
/// Original FrameworkStatsLog packet-wakeup static method fragment.
#[path = "../../framework_stats_log/src/packet_wakeup.rs"]
pub mod native_framework_stats_log_packet_client;

/// Original Android text BidiFormatter String path, compiled once in Framework.
#[path = "../../bidi_formatter/src/lib.rs"]
pub mod native_bidi_formatter;

/// Original shared VelocityTracker owner and stateless SDK client.
#[path = "../../velocity_tracker/src/lib.rs"]
mod native_velocity_tracker;
/// Stateless VelocityTracker SDK client; the pool and state remain in Frame.
#[path = "../../velocity_tracker/src/client.rs"]
mod native_velocity_tracker_client;

/// Original generated gesture atom writer in the shared Framework.
#[path = "../../framework_stats_log/src/gesture.rs"]
mod native_framework_stats_log_gesture_client;

/// Original com.android.internal.os primitive source units.
#[path = "../../internal_os/primitives/src/lib.rs"]
mod native_internal_os_primitives;
#[path = "../../kernel_cpu_readers/src/lib.rs"]
pub mod native_kernel_cpu_readers;
#[cfg(target_os = "android")]
#[path = "lazy_cpp.rs"]
mod native_lazy_cpp;
#[cfg(target_os = "android")]
#[path = "../../kernel_cpu_readers/src/bridge.rs"]
mod native_kernel_stats_bridge;
/// Public CloseGuard facade to the one Core owner.
#[path = "../../close_guard/src/lib.rs"]
mod native_android_util_close_guard;
/// Original libbattery array counter held once by Framework.
#[path = "../../long_array_multi_state_counter/src/lib.rs"]
pub mod native_long_array_multi_state_counter;
/// Original scalar multi-state counter, shared by its Framework consumers.
#[path = "../../long_multi_state_counter/src/lib.rs"]
pub mod native_long_multi_state_counter;

/// Original proc token and blocking-lock readers, resident in this Framework artifact.
#[path = "../../proc_file_reader/src/lib.rs"]
mod native_proc_file_reader;
#[path = "../../proc_locks_reader/src/lib.rs"]
pub mod native_proc_locks_reader;

/// Original ProcStatsUtil stateless operations.
#[path = "../../proc_stats_util/src/lib.rs"]
pub mod native_proc_stats_util;
/// Original first-file proc format and frequency cache.
#[path = "../../proc_time_in_state_reader/src/lib.rs"]
mod native_proc_time_in_state_reader;
/// Original per-instance memory bandwidth sysfs statistics.
#[path = "../../kernel_memory_bandwidth_stats/src/lib.rs"]
pub mod native_kernel_memory_bandwidth_stats;
mod metrics_logger_sdk;
