// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/statusbar/phone/LightBarController.java
// Copyright (C) 2016 The Android Open Source Project

//! LightBarController's per-window status area appearance and shared dark receivers.
use crate::{
    battery_controller::{BatteryController, BatteryStateChangeCallback},
    command_queue::CommandQueue,
    dark_icon_dispatcher::DarkIconDispatcher,
    dump_manager::{DumpManager, Dumpable},
    light_bar_transitions::{DarkIntensityApplier, LightBarTransitionsController, TransitionState},
    phone_status_bar_transitions::Mode,
    status_bar_content_insets_provider::ids,
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, MessageQueue};
use native_rect_client::Rect;
use native_status_bar_icon_sdk::arrays::{AppearanceRegion, AppearanceRegions};
use native_system_resources_client::ResourceReadError;
use native_throwable_sdk::null_pointer_failure;
use std::sync::{Arc, Mutex, PoisonError, Weak};

const APPEARANCE_LIGHT_STATUS_BARS: i32 = 1 << 3;
const DEFAULT_TINT_ANIMATION_DURATION: i64 = 120;
const NAME: &str = "LightBarController";

struct StatusDarkApplier {
    dispatcher: Arc<DarkIconDispatcher>,
    light: u32,
    dark: u32,
}

impl DarkIntensityApplier for StatusDarkApplier {
    fn apply_dark_intensity(&self, intensity: f32) -> Result<(), CallbackFailure> {
        // CommandQueue, the MAIN Frame animator and the original state listeners
        // call this on the display's serialized SystemUI UI owner.
        self.dispatcher.apply_dark_intensity(intensity, self.light, self.dark)
    }

    fn tint_animation_duration(&self) -> i64 { DEFAULT_TINT_ANIMATION_DURATION }
}

struct Fields {
    regions: Option<AppearanceRegions>,
    mode: Mode,
    customizing_for_back: bool,
    nav_bar_color_managed_by_ime: bool,
}

/// The original per-display LightBarController keeps the same AppearanceRegion array and Rects.
pub(crate) struct LightBarController {
    fields: Mutex<Fields>,
    display_state: Arc<dyn TransitionState>,
    dispatcher: Arc<DarkIconDispatcher>,
    transitions: Arc<LightBarTransitionsController>,
    icon_colors: Arc<StatusDarkApplier>,
    battery: Weak<BatteryController>,
    battery_callback: Arc<dyn BatteryStateChangeCallback>,
    default_display_dump: Option<Weak<DumpManager>>,
}

struct PowerSaveCallback(Weak<LightBarController>);

impl LightBarController {
    /// Icon color for light appearance, followed by the icon color for dark appearance.
    pub(crate) fn appearance_icon_colors(&self) -> (i32, i32) {
        (self.icon_colors.dark as i32, self.icon_colors.light as i32)
    }

    /// Original colors, transition applier and power-save listener for this display.
    pub(crate) fn new(context: InwardApplicationContext, display: i32, default_display: i32,
        dispatcher: Arc<DarkIconDispatcher>, battery: &Arc<BatteryController>, dump: &Arc<DumpManager>,
        state: Arc<dyn TransitionState>, command_queue: &Arc<CommandQueue>, queue: &MessageQueue)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = context.rooted()?;
        let app_context = Context::from_borrowed(source.as_abi());
        let resources = app_context.context_resources().map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        let theme = app_context.theme()?;
        let color = |id| resources.color_with_theme(id, Some(&theme))
            .map_err(ResourceReadError::into_callback_failure);
        let applier = Arc::new(StatusDarkApplier {
            dispatcher: dispatcher.clone(),
            light: color(ids::LIGHT_MODE_ICON_COLOR)?,
            dark: color(ids::DARK_MODE_ICON_COLOR)?,
        });
        let transitions = LightBarTransitionsController::new(display, applier.clone(), state.clone(),
            command_queue, queue, context.source_binding().clone())?;
        let owner = Arc::new_cyclic(|same| Self {
            fields: Mutex::new(Fields {
                regions: None, mode: Mode::Transparent, customizing_for_back: false,
                nav_bar_color_managed_by_ime: false,
            }),
            display_state: state,
            dispatcher, transitions, icon_colors: applier,
            battery: Arc::downgrade(battery),
            battery_callback: Arc::new(PowerSaveCallback(same.clone())),
            default_display_dump: (display == default_display).then(|| Arc::downgrade(dump)),
        });
        let registered = (|| {
            battery.add_callback(owner.battery_callback.clone())?;
            if display == default_display { dump.register_dumpable(NAME, owner.clone())?; }
            Ok::<(), CallbackFailure>(())
        })();
        if let Err(failure) = registered {
            battery.remove_callback(&owner.battery_callback);
            owner.transitions.destroy()?;
            return Err(failure);
        }
        Ok(owner)
    }

    pub(crate) fn appearance_changed(&self, regions: &AppearanceRegions, changed_mode: bool,
        mode: Mode, nav_bar_color_managed_by_ime: bool) -> Result<(), CallbackFailure> {
        let (previous, customized) = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            (fields.regions.clone(), fields.customizing_for_back)
        };
        if !regions_equal(previous.as_ref(), regions)? || changed_mode || customized {
            {
                let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
                fields.regions = Some(regions.clone());
                fields.mode = mode;
            }
            self.update_status(mode, region_entries(regions)?)?;
            self.fields.lock().unwrap_or_else(PoisonError::into_inner).customizing_for_back = false;
        }
        self.fields.lock().unwrap_or_else(PoisonError::into_inner).nav_bar_color_managed_by_ime =
            nav_bar_color_managed_by_ime;
        Ok(())
    }

    pub(crate) fn status_bar_mode_changed(&self, mode: Mode) -> Result<(), CallbackFailure> {
        let regions = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.mode = mode;
            fields.regions.clone()
        };
        self.update_status(mode, regions.as_ref().map(region_entries).transpose()?.unwrap_or_default())
    }

    pub(crate) fn customize_status_bar_appearance(&self, appearance: Option<&AppearanceRegion>)
        -> Result<(), CallbackFailure> {
        let (regions, mode) = {
            let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            (fields.regions.clone(), fields.mode)
        };
        let mut appearances = regions.as_ref().map(region_entries).transpose()?.unwrap_or_default();
        if let Some(appearance) = appearance {
            let custom = appearance.fields()?;
            let [left, top, right, bottom] = custom.1.values()?;
            let mut remaining = Vec::with_capacity(appearances.len() + 1);
            remaining.push(custom);
            for region in appearances {
                let [l, t, r, b] = region.1.values()?;
                if !(left < right && top < bottom && left <= l && top <= t && right >= r && bottom >= b) {
                    remaining.push(region);
                }
            }
            self.update_status(mode, remaining)?;
        } else {
            self.fields.lock().unwrap_or_else(PoisonError::into_inner).customizing_for_back = false;
            return self.update_status(mode, std::mem::take(&mut appearances));
        }
        self.fields.lock().unwrap_or_else(PoisonError::into_inner).customizing_for_back = true;
        Ok(())
    }

    fn update_status(&self, mode: Mode, appearances: Vec<(i32, Rect)>) -> Result<(), CallbackFailure> {
        let count = appearances.len();
        let dark_areas = appearances.into_iter().filter_map(|(appearance, rect)| {
            (mode.transparent() && appearance & APPEARANCE_LIGHT_STATUS_BARS != 0).then_some(rect)
        }).collect::<Vec<_>>();
        if dark_areas.is_empty() {
            return self.transitions.set_icons_dark(false, self.display_state.animate_tint_change());
        }
        let areas = (dark_areas.len() != count).then_some(dark_areas.as_slice());
        { self.dispatcher.set_icons_dark_area(areas)?; }
        self.transitions.set_icons_dark(true, self.display_state.animate_tint_change())
    }

    pub(crate) fn on_doze_amount_changed(&self, amount: f32) -> Result<(), CallbackFailure> {
        self.transitions.on_doze_amount_changed(amount)
    }

    pub(crate) fn destroy(&self) -> Result<(), CallbackFailure> {
        if let Some(battery) = self.battery.upgrade() { battery.remove_callback(&self.battery_callback); }
        if let Some(dump) = self.default_display_dump.as_ref().and_then(Weak::upgrade) {
            dump.unregister_dumpable(NAME);
        }
        self.transitions.destroy()
    }
}

impl BatteryStateChangeCallback for PowerSaveCallback {
    fn power_save_changed(&self, _enabled: bool) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() {
            let mode = owner.fields.lock().unwrap_or_else(PoisonError::into_inner).mode;
            owner.status_bar_mode_changed(mode)?;
        }
        Ok(())
    }
    fn level_changed(&self, _level: i32, _plugged: bool, _charging: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn unknown_state_changed(&self, _unknown: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn defender_changed(&self, _defender: bool) -> Result<(), CallbackFailure> { Ok(()) }
}

impl Dumpable for LightBarController {}

fn region_entries(regions: &AppearanceRegions) -> Result<Vec<(i32, Rect)>, CallbackFailure> {
    let count = regions.len()?;
    (0..count).map(|index| {
        regions.get(index as i32)?.ok_or_else(null_pointer_failure)?.fields()
    }).collect()
}

fn regions_equal(previous: Option<&AppearanceRegions>, current: &AppearanceRegions)
    -> Result<bool, CallbackFailure> {
    let count = current.len()?;
    let Some(previous) = previous else { return Ok(count == 0); };
    if count != previous.len()? { return Ok(false); }
    for index in 0..count {
        let (old, old_bounds) = previous.get(index as i32)?.ok_or_else(null_pointer_failure)?.fields()?;
        let (new, new_bounds) = current.get(index as i32)?.ok_or_else(null_pointer_failure)?.fields()?;
        if old != new || old_bounds.values()? != new_bounds.values()? { return Ok(false); }
    }
    Ok(true)
}
