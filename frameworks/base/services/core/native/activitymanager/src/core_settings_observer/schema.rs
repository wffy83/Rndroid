// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CoreSettingsObserver's class-owned immutable setting descriptors.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use native_framework::{native_context_impl::NativeApplicationContext,
    native_handler_runtime::CallbackFailure};
use native_core_oj::native_integer_hash_map::string_int::StringIntMap;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex};
mod r { include!(concat!(env!("OUT_DIR"), "/core_settings_resource_ids.rs")); }

#[derive(Clone, Copy)]
pub(super) enum SettingType { Integer, String }
#[derive(Clone, Copy)]
pub(super) enum DefaultValue { Boolean(bool), Integer(i32), Float(f32) }
#[derive(Clone, Copy)]
pub(super) struct Entry { pub namespace: &'static str, pub flag: &'static str,
    pub key: &'static str, pub default: DefaultValue }
pub(super) struct Schema { secure: StringIntMap, system: StringIntMap,
    global: StringIntMap, entries_monitor: parking_lot::ReentrantMutex<()>,
    entries: Mutex<(bool, Arc<Vec<Entry>>)> }
static CLASS: OnceCell<Result<Schema, CallbackFailure>> = OnceCell::new();
impl Schema {
    pub fn class_state() -> Result<&'static Self, CallbackFailure> {
        CLASS.get_or_init(|| {
            let map = |items: &[(&str, SettingType)]| -> Result<_, CallbackFailure> {
                let mut map = StringIntMap::new();
                for &(name, value) in items {
                    map.put(name, value as i32)?;
                }
                Ok(map)
            };
            use SettingType::{Integer as I, String as S};
            let secure = map(&[("long_press_timeout", I), ("multi_press_timeout", I)])?;
            let system = map(&[("time_12_24", S)])?;
            let global = map(&[
                ("debug_view_attributes", I), ("debug_view_attributes_application_package", S),
                ("angle_debug_package", S), ("angle_gl_driver_all_angle", I),
                ("angle_gl_driver_selection_pkgs", S), ("angle_gl_driver_selection_values", S),
                ("angle_egl_features", S), ("show_angle_in_use_dialog_box", S),
                ("enable_gpu_debug_layers", I), ("gpu_debug_app", S), ("gpu_debug_layers", S),
                ("gpu_debug_layers_gles", S), ("gpu_debug_layer_app", S),
                ("updatable_driver_all_apps", I), ("updatable_driver_production_opt_in_apps", S),
                ("updatable_driver_prerelease_opt_in_apps", S), ("updatable_driver_production_opt_out_apps", S),
                ("updatable_driver_production_denylist", S), ("updatable_driver_production_allowlist", S),
                ("updatable_driver_production_denylists", S), ("updatable_driver_sphal_libraries", S),
            ])?;
            use DefaultValue::{Boolean as B, Integer as N, Float as F};
            let widget = "widget";
            let entries = vec![
                Entry { namespace: widget, flag: "CursorControlFeature__enable_cursor_drag_from_anywhere", key: "widget__enable_cursor_drag_from_anywhere", default: B(true) },
                Entry { namespace: widget, flag: "CursorControlFeature__min_angle_from_vertical_to_start_cursor_drag", key: "widget__min_angle_from_vertical_to_start_cursor_drag", default: N(45) },
                Entry { namespace: widget, flag: "CursorControlFeature__finger_to_cursor_distance", key: "widget__finger_to_cursor_distance", default: N(-1) },
                Entry { namespace: widget, flag: "CursorControlFeature__enable_insertion_handle_gestures", key: "widget__enable_insertion_handle_gestures", default: B(false) },
                Entry { namespace: widget, flag: "CursorControlFeature__insertion_handle_delta_height", key: "widget__insertion_handle_delta_height", default: N(25) },
                Entry { namespace: widget, flag: "CursorControlFeature__insertion_handle_opacity", key: "widget__insertion_handle_opacity", default: N(50) },
                Entry { namespace: widget, flag: "CursorControlFeature__line_slop_ratio", key: "widget__line_slop_ratio", default: F(0.5) },
                Entry { namespace: widget, flag: "CursorControlFeature__enable_new_magnifier", key: "widget__enable_new_magnifier", default: B(false) },
                Entry { namespace: widget, flag: "CursorControlFeature__magnifier_zoom_factor", key: "widget__magnifier_zoom_factor", default: F(1.5) },
                Entry { namespace: widget, flag: "CursorControlFeature__magnifier_aspect_ratio", key: "widget__magnifier_aspect_ratio", default: F(5.5) },
                Entry { namespace: "text", flag: "TextEditing__enable_new_context_menu", key: "text__enable_new_context_menu", default: B(false) },
            ];
            Ok(Self { secure, system, global, entries_monitor: parking_lot::ReentrantMutex::new(()),
                entries: Mutex::new((false, Arc::new(entries))) })
        }).as_ref().map_err(Clone::clone)
    }
    pub fn tables(&self) -> [(u8, &StringIntMap); 3] {
        [(1, &self.secure), (0, &self.system), (2, &self.global)]
    }
    pub fn load_context_entries(&self, context: &NativeApplicationContext) -> Result<(), CallbackFailure> {
        // Same double-check under the original entries monitor. The resource
        // getter precedes add; only successful add publishes loaded=true.
        if self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0 { return Ok(()); }
        let _original_monitor = self.entries_monitor.lock();
        if !self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0 {
            let fps = context.context_integer_classified(r::CONFIG_DEFAULTANALOGCLOCKSECONDSHANDFPS)
                .map_err(|error| error.into_callback_failure())?;
            let mut entries = self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // No observer can obtain entries before this one-time context load
            // finishes. All subsequent constructors see loaded=true. The Arc is
            // only the immutable descriptor-array spelling, not a copied Bundle.
            let values = Arc::get_mut(&mut entries.1).expect("unpublished original entry schema");
            values.try_reserve(1).map_err(|_| native_framework::native_throwable_sdk::out_of_memory_failure())?;
            values.push(Entry { namespace: "widget", flag: "AnalogClockFeature__analog_clock_seconds_hand_fps",
                key: "widget__analog_clock_seconds_hand_fps", default: DefaultValue::Integer(fps) });
            entries.0 = true;
        }
        Ok(())
    }
    // Descriptors become immutable before any observer is registered. Retain
    // that same array rather than allocating a snapshot on every notification.
    pub fn entries(&self) -> Arc<Vec<Entry>> {
        self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1.clone()
    }
}
