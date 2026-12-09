// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/DisplayLayout.java
// Copyright (C) 2019 The Android Open Source Project

//! Original Shell DisplayLayout initialization and reached insets recalculation.
use native_context_sdk::{Context, Error};
use native_display_client::Display;
use native_display_info_sdk::{DisplayInfo, CutoutReference};
use native_handler_runtime::CallbackFailure;
use native_insets_state_sdk::InsetsState;
use native_system_resources_client::Resources;
use std::sync::{Mutex, MutexGuard};

// One generated framework-res catalog within the Shell image, shared by its
// actual DisplayLayout and RecentTasks callers instead of including it twice.
pub(crate) mod resources {
    include!(concat!(env!("OUT_DIR"), "/display_layout_resource_ids.rs"));
}

/// Shell-owned layout fields, not a second Display/Resources/InsetsState authority.
pub struct DisplayLayout { fields: Mutex<Fields> }
struct Fields {
    ui_mode: i32,
    width: i32,
    height: i32,
    cutout: Option<CutoutReference>,
    rotation: i32,
    density_dpi: i32,
    non_decor: [i32; 4],
    stable: [i32; 4],
    has_navigation: bool,
    has_status: bool,
    nav_frame_height: i32,
    allow_seamless: bool,
    navigation_can_move: bool,
    reverse_default: bool,
    insets: Option<InsetsState>,
}
impl DisplayLayout {
    /// Original empty constructor: only field initializers, including a real InsetsState.
    pub fn new_empty() -> Result<Self, CallbackFailure> {
        Ok(Self { fields: Mutex::new(Fields { ui_mode: 0, width: 0, height: 0, cutout: None,
            rotation: 0, density_dpi: 0, non_decor: [0; 4], stable: [0; 4],
            has_navigation: false, has_status: false, nav_frame_height: 0,
            allow_seamless: false, navigation_can_move: false, reverse_default: false,
            insets: Some(InsetsState::new()?) }) })
    }
    /// Original set copies scalar/rect fields first, then deep-copies into the SAME InsetsState.
    pub fn set_from(&self, other: &Self) -> Result<(), CallbackFailure> {
        let values = {
            let fields = lock(&other.fields);
            (fields.ui_mode, fields.width, fields.height, fields.cutout.clone(),
                fields.rotation, fields.density_dpi, fields.has_navigation, fields.has_status,
                fields.allow_seamless, fields.navigation_can_move, fields.reverse_default,
                fields.nav_frame_height, fields.non_decor, fields.stable, fields.insets.clone())
        };
        let (old_cutout, state) = {
            let mut fields = lock(&self.fields);
            fields.ui_mode = values.0; fields.width = values.1; fields.height = values.2;
            let old_cutout = std::mem::replace(&mut fields.cutout, values.3);
            fields.rotation = values.4; fields.density_dpi = values.5;
            fields.has_navigation = values.6; fields.has_status = values.7;
            fields.allow_seamless = values.8; fields.navigation_can_move = values.9;
            fields.reverse_default = values.10; fields.nav_frame_height = values.11;
            fields.non_decor = values.12; fields.stable = values.13;
            (old_cutout, fields.insets.clone())
        };
        drop(old_cutout);
        state.ok_or_else(native_throwable_sdk::null_pointer_failure)?.set(values.14.as_ref(), true)
    }
    /// Original copy constructor first initializes its own InsetsState, then calls set.
    pub fn copy_of(other: &Self) -> Result<Self, CallbackFailure> {
        let copy = Self::new_empty()?; copy.set_from(other)?; Ok(copy)
    }
    /// Original field initializers precede rawDisplay.getDisplayId/newDisplayInfo.
    pub fn new(context: &Context, display: &Display) -> Result<Self, CallbackFailure> {
        let insets = Some(InsetsState::new()?);
        let id = display.id();
        let info = DisplayInfo::new()?;
        // Java intentionally ignores the returned validity Boolean.
        display.get_display_info(Some(&info))?;
        // Argument evaluation: getResources BEFORE hasNavigationBar's property/settings.
        let resources = context_resources(context)?;
        let has_navigation = has_navigation_bar(&info, context, id)?;
        let has_status = id == 0;
        let mut result = Fields { ui_mode: 0, width: 0, height: 0, cutout: None,
            rotation: 0, density_dpi: 0, non_decor: [0; 4], stable: [0; 4],
            has_navigation: false, has_status: false, nav_frame_height: 0,
            allow_seamless: false, navigation_can_move: false, reverse_default: false, insets };
        result.ui_mode = resources.configuration()?.ui_mode();
        result.width = info.logical_width();
        result.height = info.logical_height();
        result.rotation = info.rotation();
        result.cutout = info.cutout();
        result.density_dpi = info.logical_density_dpi();
        result.has_navigation = has_navigation;
        result.has_status = has_status;
        result.allow_seamless = boolean(&resources, resources::CONFIG_ALLOWSEAMLESSROTATIONDESPITENAVBARMOVING)?;
        result.navigation_can_move = boolean(&resources, resources::CONFIG_NAVBARCANMOVE)?;
        result.reverse_default = boolean(&resources, resources::CONFIG_REVERSEDEFAULTROTATION)?;
        let result = Self { fields: Mutex::new(result) };
        result.recalculate(&resources)?;
        Ok(result)
    }
    /// Original setInsets commits the same mutable state before any resource read failure.
    pub fn set_insets(&self, resources: &Resources, state: Option<InsetsState>) -> Result<(), CallbackFailure> {
        let retired = std::mem::replace(&mut lock(&self.fields).insets, state);
        drop(retired);
        self.recalculate(resources)
    }
    /// Applies the requested rotation before recalculating the same record's insets.
    pub(crate) fn rotate_to(&self, resources: &Resources, target: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = lock(&self.fields);
            let delta = target.wrapping_sub(fields.rotation).wrapping_add(4) % 4;
            fields.rotation = target;
            if delta % 2 != 0 {
                (fields.width, fields.height) = (fields.height, fields.width);
            }
            if fields.cutout.as_ref().is_some_and(|cutout| (0..4).any(|side| cutout.safe_inset(side) != 0)) {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "DisplayLayout requires the original nonempty DisplayCutout rotation")));
            }
        }
        self.recalculate(resources)
    }
    fn recalculate(&self, resources: &Resources) -> Result<(), CallbackFailure> {
        lock(&self.fields).non_decor = [0; 4];
        let (has_navigation, insets, width, height, rotation, ui_mode) = {
            let fields = lock(&self.fields);
            (fields.has_navigation, fields.insets.clone(), fields.width, fields.height,
                fields.rotation, fields.ui_mode)
        };
        if has_navigation {
            let insets = insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let frame = insets.display_frame()?;
            let values = insets.calculate_insets(Some(&frame), 2, false)?;
            let position = navigation_bar_position(resources, width, height, rotation)?;
            let size = navigation_bar_size(resources, position, width > height, ui_mode)?;
            let side = match position { NAV_BOTTOM => 3, NAV_RIGHT => 2, NAV_LEFT => 0,
                _ => unreachable!("original navigationBarPosition selects one side") };
            lock(&self.fields).non_decor[side] = values[side].max(size);
        }
        let cutout = lock(&self.fields).cutout.clone();
        if let Some(cutout) = &cutout {
            for side in 0..4 {
                let inset = cutout.safe_inset(side);
                let mut fields = lock(&self.fields);
                fields.non_decor[side] = fields.non_decor[side].wrapping_add(inset);
            }
        }
        {
            let mut fields = lock(&self.fields);
            fields.stable = fields.non_decor;
        }
        let has_status = lock(&self.fields).has_status;
        if has_status {
            let height = native_system_bar_utils_sdk::status_bar_height(resources, cutout.as_ref())?;
            let mut fields = lock(&self.fields);
            fields.stable[1] = fields.stable[1].max(height);
        }
        let height = dimension(resources, if width > height {
            resources::NAVIGATION_BAR_FRAME_HEIGHT_LANDSCAPE
        } else { resources::NAVIGATION_BAR_FRAME_HEIGHT })?;
        lock(&self.fields).nav_frame_height = height;
        Ok(())
    }
    /// Original logical width.
    pub fn width(&self) -> i32 { lock(&self.fields).width }
    /// Original logical height.
    pub fn height(&self) -> i32 { lock(&self.fields).height }
    /// Original current rotation.
    pub fn rotation(&self) -> i32 { lock(&self.fields).rotation }
    /// Original logical density DPI.
    pub fn density_dpi(&self) -> i32 { lock(&self.fields).density_dpi }
    /// Original density conversion uses DisplayMetrics.DENSITY_DEFAULT_SCALE.
    pub fn density(&self) -> f32 { lock(&self.fields).density_dpi as f32 * (1.0 / 160.0) }
    /// Current non-decor fields from the same Shell layout.
    pub fn non_decor_insets(&self) -> [i32; 4] { lock(&self.fields).non_decor }
    /// Current stable-inset fields from the same Shell layout.
    pub fn stable_insets(&self) -> [i32; 4] { lock(&self.fields).stable }
    /// Original navbar frame height.
    pub fn nav_bar_frame_height(&self) -> i32 { lock(&self.fields).nav_frame_height }
    /// Original seamless-rotation resource flag.
    pub fn allow_seamless_rotation_despite_nav_bar_moving(&self) -> bool { lock(&self.fields).allow_seamless }
    /// Original non-square restriction.
    pub fn navigation_bar_can_move(&self) -> bool {
        let fields = lock(&self.fields);
        fields.navigation_can_move && fields.width != fields.height
    }
    /// Original upside-down rotation depends on physical rather than current orientation.
    pub fn upside_down_rotation(&self) -> i32 {
        let fields = lock(&self.fields);
        let mut landscape = fields.width > fields.height;
        if fields.rotation % 2 != 0 { landscape = !landscape; }
        if landscape { if fields.reverse_default { 3 } else { 1 } } else { 2 }
    }
}
const NAV_LEFT: i32 = 1;
const NAV_RIGHT: i32 = 2;
const NAV_BOTTOM: i32 = 4;
fn has_navigation_bar(info: &DisplayInfo, context: &Context, id: i32) -> Result<bool, CallbackFailure> {
    if id == 0 {
        let override_value = native_system_properties_read_sdk::get("qemu.hw.mainkeys")?;
        if override_value == "1" { return Ok(false); }
        if override_value == "0" { return Ok(true); }
        return boolean(&context_resources(context)?, resources::CONFIG_SHOWNAVIGATIONBAR);
    }
    let untrusted_virtual = info.kind() == 5 && info.owner_uid() != 1000;
    let resolver = context.content_resolver().map_err(Error::into_callback_failure)?;
    let desktop = native_settings_app_sdk::global_int(&resolver.resolver_client(),
        "force_desktop_mode_on_external_displays", 0)? != 0;
    Ok(info.flags() & 0x40 != 0 || (desktop && !untrusted_virtual))
}
fn navigation_bar_position(resources: &Resources, width: i32, height: i32, rotation: i32)
    -> Result<i32, CallbackFailure> {
    let can_move = width != height && boolean(resources, resources::CONFIG_NAVBARCANMOVE)?;
    Ok(if can_move && width > height { if rotation == 1 { NAV_RIGHT } else { NAV_LEFT } } else { NAV_BOTTOM })
}
fn navigation_bar_size(resources: &Resources, side: i32, landscape: bool, ui_mode: i32)
    -> Result<i32, CallbackFailure> {
    let car = ui_mode & 0xf == 3;
    let id = if car {
        if side == NAV_BOTTOM {
            if landscape { resources::NAVIGATION_BAR_HEIGHT_LANDSCAPE_CAR_MODE }
            else { resources::NAVIGATION_BAR_HEIGHT_CAR_MODE }
        } else { resources::NAVIGATION_BAR_WIDTH_CAR_MODE }
    } else if side == NAV_BOTTOM {
        if landscape { resources::NAVIGATION_BAR_HEIGHT_LANDSCAPE }
        else { resources::NAVIGATION_BAR_HEIGHT }
    } else { resources::NAVIGATION_BAR_WIDTH };
    dimension(resources, id)
}
pub(crate) fn context_resources(context: &Context) -> Result<Resources, CallbackFailure> {
    context.context_resources()
        .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn boolean(resources: &Resources, id: u32) -> Result<bool, CallbackFailure> {
    resources.boolean(id).map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)
}
fn dimension(resources: &Resources, id: u32) -> Result<i32, CallbackFailure> {
    resources.dimension(id).map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)
}

fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> {
    fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
