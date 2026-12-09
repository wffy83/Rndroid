// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/NavigationBar.java
// Copyright (C) 2020 The Android Open Source Project

//! NavigationBar's original per-display window attributes and rotation variants.
use crate::{
    key_button_view::ButtonEffects,
    navigation_bar_inflater_view::{self as inflater, InflationInputs},
    navigation_bar_view::{self, NavigationBarFrame, NavigationBarView},
    navigation_dead_zone::{DeadZone, DeadZoneController},
    navigation_mode_controller::NavigationModeController,
    overview_proxy_service::OverviewProxyService,
};
use binder::SpIBinder;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, Handler};
use native_system_resources_client::{ResourceReadError, Resources};
use native_throwable_sdk::class_cast_message;
use native_view_client::{OwnedView, ViewMember, ViewOwner};
use native_window_layout_params_sdk::{
    InsetsFrameProvider, InsetsFrameProviders, InsetsSizeOverride, InsetsSizeOverrides, IntField,
    LayoutParams,
};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::Arc};

use crate::navigation_mode_controller::ids;
pub(crate) mod layout_ids {
    include!(concat!(env!("OUT_DIR"), "/systemui_navigation_layout_resource_ids.rs"));
}

/// Same NavigationBar window and View hierarchy created by NavigationBarModule.
/// The window Context and Views are retained inward until the owning bar is destroyed.
pub(crate) struct NavigationBarWindow {
    frame: ViewMember<NavigationBarFrame>,
    view: ViewMember<NavigationBarView>,
    handler: Handler,
    application: InwardApplicationContext,
    // NavigationBarController supplies a distinct derived Context only for
    // external displays. The default display uses the original Application.
    display_context: Option<Context>,
    source_owner: SpIBinder,
    added: Cell<bool>,
    params: RefCell<Option<LayoutParams>>,
}

impl NavigationBarWindow {
    /// Inflates the original window frame and bar in the selected visual Context.
    pub(crate) fn inflate(
        application: InwardApplicationContext,
        display_context: Option<Context>,
        modes: Arc<NavigationModeController>,
        overview: Option<Arc<OverviewProxyService>>,
        button_effects: Rc<dyn ButtonEffects>,
        handler: Handler,
    ) -> Result<Self, CallbackFailure> {
        let source = application.rooted()?;
        let default_context = Context::from_borrowed(source.as_abi());
        let outer = display_context.as_ref().unwrap_or(&default_context);
        let layout_inflater = outer.layout_inflater()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let inputs = Rc::new(InflationInputs { context: outer.clone(), modes, overview, button_effects });
        let (frame, view) = inflater::with_inflation_inputs(inputs, || {
            let frame = layout_inflater.outward()?.inflate(layout_ids::NAVIGATION_BAR_WINDOW, None)?;
            layout_inflater.outward()?.inflate_with_attach(layout_ids::NAVIGATION_BAR, Some(frame.view()), true)?;
            let view = inflater::find(frame.view(), layout_ids::BAR_VIEW)?;
            let frame = navigation_bar_view::FRAME_CLASS.borrow(&frame)?
                .ok_or_else(|| class_cast_message(None))?.member();
            let view = navigation_bar_view::NAVIGATION_CLASS.borrow(&view)?
                .ok_or_else(|| class_cast_message(None))?.member();
            Ok::<_, CallbackFailure>((frame, view))
        })?;
        let source_owner = native_binder_constructor_sdk::new_plain_token()?;
        Ok(Self { frame, view, handler, application, display_context, source_owner, added: Cell::new(false),
            params: RefCell::new(None) })
    }

    /// Original NavigationBar.onInit addView with Keyguard visibility and the
    /// same display/user-specific Insets providers.
    pub(crate) fn attach(&self, user: &Context, edge: EdgeInsets, visible: bool,
        display: i32, dead_zone_controller: Rc<dyn DeadZoneController>) -> Result<(), CallbackFailure> {
        self.with_display_context(|outer| {
            let manager = outer.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
            let params = self.params(outer, user, edge)?;
            {
                let owner = ViewOwner::on_handler(&self.handler)?;
                let view = self.view.acquire(&owner)?;
                let dead_zone = DeadZone::new(view.view(), display, dead_zone_controller)?;
                view.view().set_visibility(if visible { 0 } else { 4 })?;
                let frame = self.frame.acquire(&owner)?;
                navigation_bar_view::set_dead_zone(&frame, &view, dead_zone)?;
                manager.add_view(Some(frame.view()), &params)?;
            }
            let retired = self.params.replace(Some(params));
            drop(retired);
            Ok(())
        })?;
        self.added.set(true);
        Ok(())
    }

    /// Original repositionNavigationBar on this same NavigationBarFrame.
    pub(crate) fn reposition(&self, user: &Context, edge: EdgeInsets, rotation: Option<i32>)
        -> Result<(), CallbackFailure> {
        self.with_display_context(|outer| {
            let manager = outer.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
            let params = match rotation {
                Some(rotation) => bar_layout_params(outer, user, &self.source_owner, rotation, edge)?,
                None => self.params(outer, user, edge)?,
            };
            {
                let frame = self.frame.acquire(&ViewOwner::on_handler(&self.handler)?)?;
                manager.update_view_layout(frame.view(), &params)?;
            }
            let retired = self.params.replace(Some(params));
            drop(retired);
            Ok(())
        })
    }

    pub(crate) fn set_keyguard_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.view()?.view().set_visibility(if visible { 0 } else { 4 })
    }

    /// NavigationBarView.setWindowFlag on its window's admitted LayoutParams.
    pub(crate) fn set_slippery(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let params = self.params.borrow().clone();
        let Some(params) = params else { return Ok(()); };
        let current = params.integer(IntField::Flags)?;
        if (current & FLAG_SLIPPERY != 0) == enabled {
            return Ok(());
        }
        params.set_integer(IntField::Flags,
            if enabled { current | FLAG_SLIPPERY } else { current & !FLAG_SLIPPERY })?;
        self.with_display_context(|outer| {
            let manager = outer.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
            let frame = self.frame.acquire(&ViewOwner::on_handler(&self.handler)?)?;
            manager.update_view_layout(frame.view(), &params)
        })
    }

    /// Same callback used by the actual OverviewProxyService connection.
    pub(crate) fn report_active_touch_regions(&self, enabled: bool) -> Result<(), CallbackFailure> {
        navigation_bar_view::set_report_regions(&self.view()?, enabled)
    }

    /// Same NavigationBarView for light-bar, Overview and CommandQueue callbacks.
    pub(crate) fn view(&self) -> Result<OwnedView<NavigationBarView>, CallbackFailure> {
        self.view.acquire(&ViewOwner::on_handler(&self.handler)?)
    }

    /// Retires the ViewRoot through WindowManager, including original detach callbacks.
    pub(crate) fn remove(&self) -> Result<(), CallbackFailure> {
        if !self.added.get() {
            return Ok(());
        }
        self.with_display_context(|outer| {
            let manager = outer.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
            let disable = self.report_active_touch_regions(false);
            let removed = ViewOwner::on_handler(&self.handler)
                .and_then(|owner| self.frame.acquire(&owner))
                .and_then(|frame| manager.remove_view_immediate(frame.view()));
            if removed.is_ok() {
                self.added.set(false);
                let retired = self.params.borrow_mut().take();
                drop(retired);
            }
            disable.and(removed)
        })
    }

    pub(super) fn with_display_context<T>(&self, body: impl FnOnce(&Context) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        let source = self.application.rooted()?;
        let default_context = Context::from_borrowed(source.as_abi());
        body(self.display_context.as_ref().unwrap_or(&default_context))
    }

    fn params(&self, outer: &Context, user: &Context, edge: EdgeInsets) -> Result<LayoutParams, CallbackFailure> {
        let resources = outer.context_resources().map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let rotation = resources.configuration()?.window_rotation()?;
        bar_layout_params(outer, user, &self.source_owner, rotation, edge)
    }
}

const MATCH_PARENT: i32 = -1;
const TYPE_NAVIGATION_BAR: i32 = 2019;
const TYPE_INPUT_METHOD: i32 = 2011;
const FLAG_NOT_FOCUSABLE: i32 = 0x0000_0008;
const FLAG_NOT_TOUCH_MODAL: i32 = 0x0000_0020;
const FLAG_WATCH_OUTSIDE_TOUCH: i32 = 0x0004_0000;
const FLAG_SPLIT_TOUCH: i32 = 0x0080_0000;
const FLAG_SLIPPERY: i32 = 0x2000_0000;
const PRIVATE_FLAG_LAYOUT_SIZE_EXTENDED_BY_CUTOUT: i32 = 1 << 12;
const PRIVATE_FLAG_COLOR_SPACE_AGNOSTIC: i32 = 1 << 24;
const PRIVATE_FLAG_TRUSTED_OVERLAY: i32 = 1 << 29;
const NAVIGATION_BARS: i32 = 2;
const SYSTEM_GESTURES: i32 = 16;
const MANDATORY_SYSTEM_GESTURES: i32 = 32;
const TAPPABLE_ELEMENT: i32 = 64;
const FLAG_SUPPRESS_SCRIM: i32 = 1;

/// The original EdgeBackGestureHandler query results for the current NavigationBar.
#[derive(Clone, Copy)]
pub struct EdgeInsets {
    /// Whether back is handled with a system gesture.
    pub handling_gestures: bool,
    /// Whether the navigation buttons override the reported navigation bar size.
    pub button_forced_visible: bool,
    /// The current left and right gesture widths, in pixels.
    pub widths: [i32; 2],
}

/// Original getBarLayoutParams. Each rotation gets its own Window token and
/// mutable attributes. All InsetsFrameProviders carry the same source owner.
pub fn bar_layout_params(window_context: &Context, user_context: &Context,
    source_owner: &SpIBinder, rotation: i32, edge: EdgeInsets) -> Result<LayoutParams, CallbackFailure> {
    let base = bar_layout_params_for_rotation(window_context, user_context, source_owner, rotation, edge)?;
    let variants = (0..4).map(|rotation| bar_layout_params_for_rotation(
        window_context, user_context, source_owner, rotation, edge))
        .collect::<Result<Vec<_>, _>>()?;
    let rotations: Vec<_> = variants.iter().map(Some).collect();
    // All variants are fresh leaves created by this original MAIN owner.
    base.set_rotation_params_on_main(Some(&rotations))?;
    Ok(base)
}

fn bar_layout_params_for_rotation(window_context: &Context, user_context: &Context,
    source_owner: &SpIBinder, rotation: i32, edge: EdgeInsets) -> Result<LayoutParams, CallbackFailure> {
    let resources = user_context.context_resources().map_err(ResourceReadError::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let manager = window_context.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
    let metrics = manager.current_window_metrics().map_err(native_context_sdk::Error::into_callback_failure)?;
    let bounds = metrics.bounds().map_err(native_context_sdk::Error::into_callback_failure)?;
    let movable = bounds.width() != bounds.height() && resources.boolean(ids::NAV_BAR_CAN_MOVE)
        .map_err(ResourceReadError::into_callback_failure)?;
    let dim = |id| resources.dimension(id).map_err(ResourceReadError::into_callback_failure);
    let mut width = MATCH_PARENT;
    let mut height = MATCH_PARENT;
    let mut insets_height = -1;
    let mut gravity = 80; // Gravity.BOTTOM
    if !movable || matches!(rotation, -1 | 0 | 2) {
        height = dim(ids::NAV_BAR_FRAME_HEIGHT)?;
        insets_height = dim(ids::NAV_BAR_HEIGHT)?;
    } else if matches!(rotation, 1 | 3) {
        gravity = if rotation == 1 { 5 } else { 3 }; // RIGHT/LEFT
        width = dim(ids::NAV_BAR_WIDTH)?;
    }
    let flags = FLAG_NOT_FOCUSABLE | FLAG_NOT_TOUCH_MODAL | FLAG_WATCH_OUTSIDE_TOUCH
        | FLAG_SPLIT_TOUCH | FLAG_SLIPPERY;
    let params = LayoutParams::new(width, height, TYPE_NAVIGATION_BAR, flags, -3)?;
    params.set_integer(IntField::Gravity, gravity)?;
    params.set_provided_insets(Some(&insets_providers(source_owner, insets_height, &resources, edge)?))?;
    let token = native_binder_constructor_sdk::new_plain_token()?;
    params.set_token(Some(&token))?;
    let title = resources.string(layout_ids::NAV_BAR_TITLE).map_err(ResourceReadError::into_callback_failure)?;
    let title: Vec<_> = title.encode_utf16().collect();
    params.set_accessibility_title(Some(&title))?;
    params.set_integer(IntField::PrivateFlags, PRIVATE_FLAG_COLOR_SPACE_AGNOSTIC
        | PRIVATE_FLAG_LAYOUT_SIZE_EXTENDED_BY_CUTOUT)?;
    params.set_integer(IntField::CutoutMode, 3)?;
    params.set_integer(IntField::WindowAnimations, 0)?;
    let display = user_context.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let name: Vec<_> = format!("NavigationBar{}", display.id()).encode_utf16().collect();
    params.set_title(Some(&name))?;
    params.set_integer(IntField::FitInsetsTypes, 0)?;
    let private_flags = params.integer(IntField::PrivateFlags)?;
    params.set_integer(IntField::PrivateFlags, private_flags | PRIVATE_FLAG_TRUSTED_OVERLAY)?;
    Ok(params)
}

fn insets_providers(owner: &SpIBinder, insets_height: i32, resources: &Resources, edge: EdgeInsets)
    -> Result<InsetsFrameProviders, CallbackFailure> {
    let nav = InsetsFrameProvider::new(Some(owner), 0, NAVIGATION_BARS)?;
    let overrides = InsetsSizeOverrides::new(1)?;
    overrides.set(0, Some(&InsetsSizeOverride::new(TYPE_INPUT_METHOD, None)?))?;
    nav.set_insets_size_overrides(Some(&overrides))?;
    if insets_height != -1 && !edge.button_forced_visible {
        nav.set_insets_size(Some([0, 0, 0, insets_height]))?;
    }
    let scrim = resources.boolean(ids::NAV_BAR_NEEDS_SCRIM)
        .map_err(ResourceReadError::into_callback_failure)?;
    nav.set_flags(if scrim { 0 } else { FLAG_SUPPRESS_SCRIM }, FLAG_SUPPRESS_SCRIM)?;
    let tappable = InsetsFrameProvider::new(Some(owner), 0, TAPPABLE_ELEMENT)?;
    if resources.boolean(ids::NAV_BAR_TAP_THROUGH).map_err(ResourceReadError::into_callback_failure)? {
        tappable.set_insets_size(Some([0; 4]))?;
    }
    let gesture_height = resources.dimension(ids::NAV_BAR_GESTURE_HEIGHT)
        .map_err(ResourceReadError::into_callback_failure)?;
    let mandatory = InsetsFrameProvider::new(Some(owner), 0, MANDATORY_SYSTEM_GESTURES)?;
    if edge.handling_gestures {
        mandatory.set_insets_size(Some([0, 0, 0, gesture_height]))?;
    }
    let [left, right] = if edge.handling_gestures { edge.widths } else { [0, 0] };
    let left = system_gestures(owner, 0, [left, 0, 0, 0])?;
    let right = system_gestures(owner, 1, [0, 0, right, 0])?;
    let providers = InsetsFrameProviders::new(5)?;
    for (index, provider) in [&nav, &tappable, &mandatory, &left, &right].into_iter().enumerate() {
        providers.set(index as i32, Some(provider))?;
    }
    Ok(providers)
}

fn system_gestures(owner: &SpIBinder, index: i32, size: [i32; 4])
    -> Result<InsetsFrameProvider, CallbackFailure> {
    let provider = InsetsFrameProvider::new(Some(owner), index, SYSTEM_GESTURES)?;
    provider.set_source(0)?; // SOURCE_DISPLAY
    provider.set_insets_size(Some(size))?;
    provider.set_minimal_insets_size_in_display_cutout_safe(Some(size))?;
    Ok(provider)
}
