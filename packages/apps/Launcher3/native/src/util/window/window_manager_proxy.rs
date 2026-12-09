// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Quickstep's original SystemWindowManagerProxy selected by the APP resource.
//! All WindowMetrics/Insets/Display state remains in its Framework SDK owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::cached_display_info::CachedDisplayInfo;
use crate::util::{display_controller::NavigationMode, resource_utils::*, window_bounds::WindowBounds};
use native_context_sdk::{Context, Error, Insets, WindowInsets, WindowInsetsBuilder, WindowMetrics};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use std::sync::Arc;

#[path="display_bounds.rs"]
mod original_bounds;
pub use original_bounds::{DisplayBounds,WindowBoundsArray};

// Two existing SDK representations of actual Context objects. This local
// borrow stores no state or owner: all getters dispatch on that SAME receiver.
#[derive(Clone,Copy)]
enum InsetsContext<'a>{
    Native(&'a Context),
    View(&'a native_view_client::ConstructorContext),
}
impl InsetsContext<'_>{
    fn resources(self)->Result<Resources,CallbackFailure>{
        match self{
            Self::Native(context)=>resources(context),
            Self::View(context)=>context.resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure),
        }
    }
    fn display(self)->Result<Option<native_display_client::Display>,CallbackFailure>{
        match self{
            Self::Native(context)=>context.display(),
            Self::View(context)=>context.display(),
        }
    }
}

pub struct WindowManagerProxy { context: native_application_client::InwardApplicationContext }
impl WindowManagerProxy {
    pub fn new(context: native_application_client::InwardApplicationContext)
        -> Result<Arc<Self>, CallbackFailure> {
        let application = context.rooted()?;
        let native_context = Context::from(&application);
        let name = resources(&native_context)?.text(crate::r::WINDOW_MANAGER_PROXY_CLASS)
            .map_err(|error| error.into_callback_failure())?;
        if name == "com.android.quickstep.util.SystemWindowManagerProxy".to_utf16_vec() {
            Ok(Arc::new(Self { context }))
        } else {
            // Other resource-selected native classes have not been ported. Do
            // not pretend a failed Class.forName selected this Quickstep class.
            Err(CallbackFailure::new(UnpairedWindowManagerProxy))
        }
    }
    pub fn application_context(&self) -> &native_application_client::InwardApplicationContext { &self.context }

    pub fn rotation(&self, context: &Context) -> Result<i32, CallbackFailure> {
        resources(context)?.configuration()?.window_rotation()
    }
    pub fn rotation_from_resources(&self,
        get_resources: &dyn Fn() -> Result<Resources, CallbackFailure>) -> Result<i32, CallbackFailure> {
        get_resources()?.configuration()?.window_rotation()
    }

    pub fn display_info(&self, context: &Context) -> Result<CachedDisplayInfo, CallbackFailure> {
        let rotation = self.rotation(context)?;
        let metrics = context.maximum_window_metrics().map_err(Error::into_callback_failure)?;
        Self::display_info_for_metrics(&metrics, rotation)
    }

    fn display_info_for_metrics(metrics: &WindowMetrics, rotation: i32)
        -> Result<CachedDisplayInfo, CallbackFailure> {
        let bounds = metrics.bounds().map_err(Error::into_callback_failure)?.copy_coordinates();
        // Original uses Rect.right/bottom, not width/height or an inferred origin.
        let size = [bounds[2], bounds[3]];
        let insets = metrics.window_insets().map_err(Error::into_callback_failure)?;
        let cutout = match insets.display_cutout().map_err(Error::into_callback_failure)? {
            Some(cutout) => cutout.safe_insets().map_err(Error::into_callback_failure)?,
            None => [0; 4],
        };
        Ok(CachedDisplayInfo::new(size, rotation, cutout))
    }

    pub fn estimate_internal_display_bounds(&self, context: &Context)
        -> Result<DisplayBounds, CallbackFailure> {
        let mut result = DisplayBounds::default();
        let manager = context.window_manager().map_err(Error::into_callback_failure)?;
        let metrics = manager.possible_maximum_window_metrics(0).map_err(Error::into_callback_failure)?;
        crate::logging::file_log::possible_maximum_window_metrics(&self.context, &metrics)?;
        for metrics in metrics {
            let info = Self::display_info_for_metrics(&metrics, 0)?;
            let bounds = self.estimate_window_bounds(context, &info)?;
            result.put(info, bounds)?;
        }
        Ok(result)
    }

    pub fn real_bounds(&self, context: &Context, info: &CachedDisplayInfo)
        -> Result<WindowBounds, CallbackFailure> {
        let metrics = context.maximum_window_metrics().map_err(Error::into_callback_failure)?;
        let old_insets = metrics.window_insets().map_err(Error::into_callback_failure)?;
        let (_, insets) = self.normalize_window_insets(context, &old_insets)?;
        let bounds = metrics.bounds().map_err(Error::into_callback_failure)?.copy_coordinates();
        Ok(WindowBounds::new(bounds, insets, info.rotation))
    }

    pub fn normalize_window_insets(&self, context: &Context, old: &WindowInsets)
        -> Result<(WindowInsets, [i32; 4]), CallbackFailure> {
        self.normalize_insets(InsetsContext::Native(context),old)
    }

    /// Original normalization on View.getContext, including themed wrappers.
    pub fn normalize_view_window_insets(&self,
        context:&native_view_client::ConstructorContext,old:&WindowInsets)
        ->Result<(WindowInsets,[i32;4]),CallbackFailure>{
        self.normalize_insets(InsetsContext::View(context),old)
    }

    fn normalize_insets(&self,context:InsetsContext<'_>,old:&WindowInsets)
        ->Result<(WindowInsets,[i32;4]),CallbackFailure>{
        let builder = WindowInsetsBuilder::new(Some(old))?;
        let nav = old.get_insets(2).map_err(Error::into_callback_failure)?.values();
        let resources = context.resources()?;
        let configuration = resources.configuration()?;
        // Keep the original accesses, including the second resource/config
        // lookup made by isGestureNav at this exact point.
        let tablet = configuration.smallest_screen_width_dp()? > 600;
        let gesture = get_integer_by_name(NAV_BAR_INTERACTION_MODE_RES_NAME,
            &context.resources()?, -1)? == 2;
        let portrait = configuration.screen_height_dp()? > configuration.screen_width_dp()?;
        let bottom_nav = if tablet { 0 }
            else if portrait { get_dimen_by_name(NAVBAR_HEIGHT, &resources, 0)? }
            else if gesture { get_dimen_by_name(NAVBAR_HEIGHT_LANDSCAPE, &resources, 0)? }
            else { 0 };
        let new_nav = Insets::of(nav[0], nav[1], nav[2], bottom_nav);
        builder.set_insets(2, Some(&new_nav))?;
        builder.set_insets_ignoring_visibility(2, Some(&new_nav))?;

        let status = old.get_insets(1).map_err(Error::into_callback_failure)?.values();
        let height = self.status_bar_height(context)?;
        let new_status = Insets::of(status[0], height, status[2], status[3]);
        builder.set_insets(1, Some(&new_status))?;
        builder.set_insets_ignoring_visibility(1, Some(&new_status))?;
        if gesture {
            let tappable = old.get_insets(64).map_err(Error::into_callback_failure)?.values();
            let new_tappable = Insets::of(tappable[0], tappable[1], tappable[2], 0);
            builder.set_insets(64, Some(&new_tappable))?;
        }
        let result = builder.build();
        let insets = result.insets_ignoring_visibility(519 | 128)
            .map_err(Error::into_callback_failure)?.values();
        Ok((result, insets))
    }

    fn status_bar_height(&self, context: InsetsContext<'_>) -> Result<i32, CallbackFailure> {
        // Exact SystemBarUtils(Context) order: Resources, Display, cutout, then
        // its original shared Resources/cutout calculation. Never infer geometry.
        let resources = context.resources()?;
        let display = context.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let cutout = display.cutout()?;
        native_system_bar_utils_sdk::status_bar_height(&resources, cutout.as_ref())
    }

    pub fn navigation_mode(&self, context: &Context) -> Result<NavigationMode, CallbackFailure> {
        let mode = get_integer_by_name(NAV_BAR_INTERACTION_MODE_RES_NAME, &resources(context)?, -1)?;
        if mode == -1 {
            native_log_output::error_record(native_log_output::MAIN, "WindowManagerProxy",
                "Failed to get system resource ID. Incompatible framework version?");
        } else {
            match mode {
                0 => return Ok(NavigationMode::ThreeButtons),
                1 => return Ok(NavigationMode::TwoButtons),
                2 => return Ok(NavigationMode::NoButton),
                _ => {}
            }
        }
        Ok(NavigationMode::NoButton) // Original API-34 ATLEAST_S fallback.
    }

    fn is_gesture_nav(&self, context: &Context) -> Result<bool, CallbackFailure> {
        Ok(get_integer_by_name(NAV_BAR_INTERACTION_MODE_RES_NAME, &resources(context)?, -1)? == 2)
    }

    fn estimate_window_bounds(&self, context: &Context, info: &CachedDisplayInfo)
        -> Result<Arc<WindowBoundsArray>, CallbackFailure> {
        let density = resources(context)?.configuration()?.density_dpi()?;
        let minimum = info.size[0].min(info.size[1]);
        let smallest_width = (minimum as f32 / (density as f32 / 160.0)) as i32;
        let configuration = native_configuration_client::Configuration::new()?;
        configuration.set_smallest_screen_width_dp(smallest_width)?;
        let configuration_context = context.create_configuration_context(Some(&configuration))
            .map_err(Error::into_callback_failure)?;
        let system_resources = resources(&configuration_context)?;
        let tablet = smallest_width >= 600;
        let tablet_or_gesture = tablet || self.is_gesture_nav(context)?;
        let status_portrait = dimen_with_fallback(&system_resources,
            STATUS_BAR_HEIGHT_PORTRAIT, STATUS_BAR_HEIGHT)?;
        let status_landscape = dimen_with_fallback(&system_resources,
            STATUS_BAR_HEIGHT_LANDSCAPE, STATUS_BAR_HEIGHT)?;
        // This selected SystemWindowManagerProxy's super constructor sets
        // mTaskbarDrawnInProcess=true, so tablet nav-bar height is originally 0.
        let nav_portrait = if tablet { 0 }
            else { get_dimen_by_name(NAVBAR_HEIGHT, &system_resources, 0)? };
        let nav_landscape = if tablet { 0 } else if tablet_or_gesture {
            get_dimen_by_name(NAVBAR_HEIGHT_LANDSCAPE, &system_resources, 0)?
        } else { 0 };
        let nav_width_landscape = if tablet_or_gesture { 0 }
            else { get_dimen_by_name(NAVBAR_LANDSCAPE_LEFT_RIGHT_SIZE, &system_resources, 0)? };
        let result = WindowBoundsArray::new()?;
        for rotation in 0..4 {
            let delta = rotation_delta(info.rotation, rotation);
            let mut size = info.size;
            let mut insets = rotate_rect(info.cutout, delta)?;
            match delta {
                0 | 2 => {}
                1 | 3 => size.swap(0, 1),
                _ => return Err(unknown_rotation(delta)),
            }
            let (nav_height, nav_width, status_height) = if size[1] > size[0] {
                (nav_portrait, 0, status_portrait)
            } else { (nav_landscape, nav_width_landscape, status_landscape) };
            insets[1] = insets[1].max(status_height);
            insets[3] = insets[3].max(nav_height);
            if rotation == 3 || rotation == 2 { insets[0] = insets[0].max(nav_width); }
            else { insets[2] = insets[2].max(nav_width); }
            result.set(rotation as usize,WindowBounds::new([0, 0, size[0], size[1]], insets, rotation))?;
        }
        Ok(result)
    }
}

fn dimen_with_fallback(resources: &Resources, name: &str, fallback: &str)
    -> Result<i32, CallbackFailure> {
    let value = get_dimen_by_name(name, resources, -1)?;
    if value > -1 { Ok(value) } else { get_dimen_by_name(fallback, resources, 0) }
}
fn resources(context: &Context) -> Result<Resources, CallbackFailure> {
    context.context_resources().map_err(|error| error.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn rotation_delta(old: i32, new: i32) -> i32 {
    let value = new.wrapping_sub(old);
    if value < 0 { value.wrapping_add(4) } else { value }
}
fn rotate_rect(rect: [i32; 4], rotation: i32) -> Result<[i32; 4], CallbackFailure> {
    match rotation {
        0 => Ok(rect), 1 => Ok([rect[1], rect[2], rect[3], rect[0]]),
        2 => Ok([rect[2], rect[3], rect[0], rect[1]]),
        3 => Ok([rect[3], rect[0], rect[1], rect[2]]),
        _ => Err(unknown_rotation(rotation)),
    }
}
fn unknown_rotation(rotation: i32) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(
        &format!("unknown rotation: {rotation}").to_utf16_vec()))
}
#[derive(Debug)]
struct UnpairedWindowManagerProxy;
impl std::fmt::Display for UnpairedWindowManagerProxy {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Unpaired: resource-selected non-Quickstep WindowManagerProxy constructor")
    }
}
impl std::error::Error for UnpairedWindowManagerProxy {}
