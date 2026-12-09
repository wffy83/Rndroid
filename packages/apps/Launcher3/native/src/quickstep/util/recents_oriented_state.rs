// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecentsOrientedState constructor, flags and attach/detach listeners.
//! It is not RotationHelper and never replaces that Activity owner.
use crate::{
    launcher_prefs::{LauncherPrefs, PreferenceListener, ALLOW_ROTATION},
    util::{
        looper_executor::Runnable,
        settings_cache::{OnChangeListener, SettingsCache},
    },
};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_orientation_event_listener_client::OrientationEventListener;
use native_shared_preferences_client::{NativeSharedPreferences, OnSharedPreferenceChange, PreferenceChangeListener};
use native_view_client::{ConstructorContext, ViewWeak};
use std::{
    sync::{Arc, Mutex, MutexGuard, Weak},
};
const ACTIVITY: i32 = 1;
const DENSITY: i32 = 2;
const HOME_PREF: i32 = 4;
const SYSTEM: i32 = 8;
const MULTIWINDOW: i32 = 16;
const SUPPORTED: i32 = 32;
const WATCHER: i32 = 64;
const FORCE: i32 = 128;
const SWIPE_NOT_RUNNING: i32 = 256;
const IGNORE_PREF: i32 = 512;
const WATCHER_VALUE: i32 = ACTIVITY | DENSITY | SYSTEM | SUPPORTED | WATCHER | SWIPE_NOT_RUNNING;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Handler {
    Portrait,
    Landscape,
    Seascape,
}
struct State {
    flags: i32,
    previous: i32,
    listeners_initialized: bool,
    touch: i32,
    display: i32,
    activity_rotation: i32,
    recents: i32,
    state_id: i32,
    handler: Handler,
}
struct Fields {
    state: Mutex<State>,
    parent: ViewWeak,
    application: InwardApplicationContext,
}
pub struct RecentsOrientedState {
    fields: Arc<Fields>,
    self_weak: Weak<Self>,
    orientation: once_cell::sync::OnceCell<OrientationEventListener>,
    settings: once_cell::sync::OnceCell<Arc<SettingsCache>>,
    settings_listener: Arc<RotationSettingListener>,
    preferences: once_cell::sync::OnceCell<Arc<PreferenceListener>>,
    tmp_matrix: Mutex<Option<native_graphics_matrix_sdk::Matrix>>,
    rotation_changed: Arc<dyn Fn(i32) -> Result<(), CallbackFailure> + Send + Sync>,
}
struct RotationSettingListener {
    state: Weak<RecentsOrientedState>,
    parent: ViewWeak,
}
impl OnChangeListener for RotationSettingListener {
    fn on_settings_changed(&self, _value: bool) -> Result<(), CallbackFailure> {
        let state = self
            .state
            .upgrade()
            .ok_or_else(|| crate::boundary("Recents rotation setting lost its original source"))?;
        let _root = state.fields.parent.rooted()?;
        state
            .update_auto_rotate()
    }
}
impl RecentsOrientedState {
    pub fn new(
        context: &ConstructorContext,
        parent: ViewWeak,
        application: InwardApplicationContext,
        rotation_changed: Arc<dyn Fn(i32) -> Result<(), CallbackFailure> + Send + Sync>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let this = Arc::new_cyclic(|same| Self {
            fields: Arc::new(Fields {
                state: Mutex::new(State {
                    flags: 0,
                    previous: 0,
                    listeners_initialized: false,
                    touch: 0,
                    display: 0,
                    activity_rotation: 0,
                    recents: -1,
                    state_id: 0,
                    handler: Handler::Portrait,
                }),
                parent: parent.clone(),
                application,
            }),
            self_weak: same.clone(),
            orientation: once_cell::sync::OnceCell::new(),
            settings: once_cell::sync::OnceCell::new(),
            settings_listener: Arc::new(RotationSettingListener {
                state: same.clone(),
                parent,
            }),
            preferences: once_cell::sync::OnceCell::new(),
            tmp_matrix: Mutex::new(None),
            rotation_changed,
        });
        *lock(&this.tmp_matrix) = Some(native_graphics_matrix_sdk::Matrix::new()?);
        // The original inner class captures only this inward enclosing object.
        let orientation = OrientationEventListener::new(
            context,
            Some(&this.fields.parent),
            this.self_weak.clone(),
            this.fields.application.source_binding(),
            on_orientation_changed,
        )?;
        this.orientation
            .set(orientation)
            .unwrap_or_else(|_| unreachable!("original final orientation listener"));
        lock(&this.fields.state).flags = ACTIVITY | SWIPE_NOT_RUNNING; // LauncherActivityInterface(true,...)
        let settings = SettingsCache::get(&this.fields.application)?;
        this.settings
            .set(settings)
            .unwrap_or_else(|_| unreachable!("original final SettingsCache"));
        this.init_flags()?;
        Ok(this)
    }
    fn prefs(&self) -> Result<Arc<LauncherPrefs>, CallbackFailure> {
        crate::image::class_fields()?.launcher_prefs(&self.fields.application)
    }
    fn settings(&self) -> Result<Arc<SettingsCache>, CallbackFailure> {
        self.settings
            .get()
            .cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn orientation(&self) -> Result<OrientationEventListener, CallbackFailure> {
        self.orientation
            .get()
            .cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn rotation_allowed(state: &State) -> bool {
        (state.flags & (ACTIVITY | DENSITY)) != (ACTIVITY | DENSITY)
            || state.flags & (IGNORE_PREF | HOME_PREF | MULTIWINDOW | FORCE) != 0
    }
    fn watcher_enabled(state: &State, disabled: bool) -> bool {
        !disabled && state.flags & WATCHER_VALUE == WATCHER_VALUE && !Self::rotation_allowed(state)
    }
    fn update_handler(&self) -> bool {
        let mut state = lock(&self.fields.state);
        state.activity_rotation = if Self::rotation_allowed(&state) {
            if state.recents < 0 {
                state.display
            } else {
                state.recents
            }
        } else {
            0
        };
        state.handler = if state.activity_rotation == state.touch || Self::rotation_allowed(&state)
        {
            Handler::Portrait
        } else if state.touch == 1 {
            Handler::Landscape
        } else if state.touch == 3 {
            Handler::Seascape
        } else {
            Handler::Portrait
        };
        let old = state.state_id;
        state.state_id = (((state.flags.wrapping_shl(2) | state.display).wrapping_shl(2)
            | state.touch)
            .wrapping_shl(3))
            | if state.recents < 0 { 7 } else { state.recents };
        old != state.state_id
    }
    fn set_flag(&self, mask: i32, enabled: bool) -> Result<bool, CallbackFailure> {
        let disabled = crate::image::class_fields()?
            .test_protocol_fields
            .disable_sensor_rotation();
        let change = {
            let mut state = lock(&self.fields.state);
            let before = Self::watcher_enabled(&state, disabled);
            if enabled {
                state.flags |= mask;
            } else {
                state.flags &= !mask;
            }
            let after = Self::watcher_enabled(&state, disabled);
            if before != after {
                Some(after)
            } else {
                None
            }
        };
        if let Some(enabled) = change {
            let executors = crate::image::class_fields()?.executors(&self.fields.application)?;
            let orientation = self.orientation()?;
            let root = self.fields.parent.rooted()?;
            let source = root.shared_callback_source();
            let runnable = Runnable::new(move || {
                if enabled {
                    orientation.enable()
                } else {
                    orientation.disable()
                }
            });
            executors.ui_helper.execute(runnable, &source)?;
        }
        Ok(self.update_handler())
    }
    fn update_auto_rotate(&self) -> Result<(), CallbackFailure> {
        let enabled = self
            .settings()?
            .value(&SettingsCache::rotation_setting_uri()?, 1)?;
        self.set_flag(SYSTEM, enabled).map(|_| ())
    }
    fn update_home_rotation(&self) -> Result<(), CallbackFailure> {
        let enabled = self.prefs()?.get(&ALLOW_ROTATION)?;
        self.set_flag(HOME_PREF, enabled)?;
        crate::image::class_fields()?
            .system_ui_proxy(&self.fields.application)?
            .set_home_rotation_enabled(enabled)
    }
    fn init_flags(&self) -> Result<(), CallbackFailure> {
        self.set_flag(SUPPORTED, self.orientation()?.can_detect_orientation()?)?;
        self.update_auto_rotate()?;
        self.update_home_rotation()
    }
    fn preference_listener(&self) -> &Arc<PreferenceListener> {
        self.preferences.get_or_init(|| {
            PreferenceListener::new(PreferenceChangeListener::new(
                self.self_weak.clone(), self.fields.parent.listener_capture(), self.fields.clone(),
            ))
        })
    }
    pub fn set_recents_rotation(&self, rotation: i32) -> bool {
        lock(&self.fields.state).recents = rotation;
        self.update_handler()
    }
    pub fn set_gesture_active(&self, active: bool) -> Result<bool, CallbackFailure> {
        self.set_flag(SWIPE_NOT_RUNNING, !active)
    }

    pub fn set_rotation_watcher_enabled(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.set_flag(WATCHER, enabled).map(|_| ())
    }
    pub fn set_device_profile(&self, is_tablet: bool) -> Result<(), CallbackFailure> {
        let before = self.multiple_supported();
        self.set_flag(DENSITY, !is_tablet)?;
        let initialized = lock(&self.fields.state).listeners_initialized;
        if initialized {
            let after = self.multiple_supported();
            if before != after {
                if after {
                    self.init_multiple()?;
                } else {
                    self.destroy_multiple()?;
                }
            }
        }
        Ok(())
    }
    fn multiple_supported(&self) -> bool {
        lock(&self.fields.state).flags & (ACTIVITY | DENSITY) == (ACTIVITY | DENSITY)
    }
    fn init_multiple(&self) -> Result<(), CallbackFailure> {
        self.prefs()?
            .add_listener(self.preference_listener(), &[&ALLOW_ROTATION])?;
        self.settings()?.register(
            &SettingsCache::rotation_setting_uri()?,
            self.settings_listener.clone(),
        )?;
        self.update_auto_rotate()
    }
    fn destroy_multiple(&self) -> Result<(), CallbackFailure> {
        self.prefs()?
            .remove_listener(self.preference_listener(), &[&ALLOW_ROTATION])?;
        let listener = self.settings_listener.clone() as Arc<dyn OnChangeListener>;
        self.settings()?
            .unregister(&SettingsCache::rotation_setting_uri()?, &listener)
    }
    pub fn init_listeners(&self) -> Result<(), CallbackFailure> {
        lock(&self.fields.state).listeners_initialized = true;
        if self.multiple_supported() {
            self.init_multiple()?;
        }
        self.init_flags()
    }
    pub fn destroy_listeners(&self) -> Result<(), CallbackFailure> {
        lock(&self.fields.state).listeners_initialized = false;
        if self.multiple_supported() {
            self.destroy_multiple()?;
        }
        self.set_rotation_watcher_enabled(false)
    }
    pub fn set_multi_window_mode(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.set_flag(MULTIWINDOW, enabled).map(|_| ())
    }
    pub fn orientation_handler(&self) -> Handler {
        lock(&self.fields.state).handler
    }
    pub fn recents_activity_rotation_allowed(&self) -> bool {
        Self::rotation_allowed(&lock(&self.fields.state))
    }
    pub fn touch_rotation(&self) -> i32 {
        lock(&self.fields.state).touch
    }
    pub fn recents_activity_rotation(&self) -> i32 {
        lock(&self.fields.state).activity_rotation
    }
    pub fn update(&self, touch: i32, display: i32) -> bool {
        {
            let mut state = lock(&self.fields.state);
            state.display = display;
            state.touch = touch;
            state.previous = touch;
        }
        self.update_handler()
    }
    pub fn display_rotation(&self) -> Result<i32, CallbackFailure> {
        let shell = crate::image::class_fields()?
            .task_animation_manager_fields
            .shell_transitions_rotation()?;
        let state = lock(&self.fields.state);
        Ok(if shell {
            state.activity_rotation
        } else {
            state.display
        })
    }
    fn orientation_changed(&self, degrees: i32) -> Result<(), CallbackFailure> {
        let previous = lock(&self.fields.state).previous;
        let rotation = rotation_for_degrees(degrees as f32, previous);
        if rotation != previous {
            lock(&self.fields.state).previous = rotation;
            (self.rotation_changed)(rotation)?;
        }
        Ok(())
    }
}
pub fn rotation_for_degrees(degrees: f32, current: i32) -> i32 {
    if degrees == -1.0 {
        return current;
    }
    match current {
        0 => {
            if degrees > 180.0 && degrees < 290.0 {
                return 1;
            }
            if degrees < 180.0 && degrees > 70.0 {
                return 3;
            }
        }
        3 => {
            if degrees < 20.0 || (degrees > 340.0 && degrees < 360.0) {
                return 0;
            }
            if degrees > 160.0 && degrees < 180.0 {
                return 2;
            }
            if degrees > 250.0 && degrees < 360.0 {
                return 1;
            }
        }
        2 => {
            if degrees < 110.0 {
                return 3;
            }
            if degrees > 250.0 {
                return 1;
            }
        }
        1 => {
            if degrees < 200.0 && degrees > 90.0 {
                return 2;
            }
            if degrees > 340.0 && degrees < 360.0 || (0.0..70.0).contains(&degrees) {
                return 0;
            }
            if degrees > 70.0 && degrees < 180.0 {
                return 3;
            }
        }
        _ => {}
    }
    current
}
fn on_orientation_changed(owner: &Weak<RecentsOrientedState>, degrees: i32) -> Result<(), CallbackFailure> {
    owner.upgrade().ok_or_else(|| crate::boundary("original orientation callback lost its source"))?
        .orientation_changed(degrees)
}
impl OnSharedPreferenceChange for RecentsOrientedState {
    fn on_shared_preference_changed(
        self: &Arc<Self>, _preferences: &NativeSharedPreferences, key: Option<&str>,
    ) -> Result<(), CallbackFailure> {
        if key != Some(crate::launcher_prefs::PreferenceKey::key(&ALLOW_ROTATION)) {
            return Ok(());
        }
        let _root = self.fields.parent.rooted()?;
        self.update_home_rotation()
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
