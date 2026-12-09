// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/statusbar/window/StatusBarWindowController.java
// Copyright (C) 2019 The Android Open Source Project

//! StatusBarWindowController's actual status-bar LayoutParams producer. View
//! attachment and its content-insets/launch-animation consumers use these same
//! objects; this module does not create an alternative window or surface owner.
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_window_layout_params_sdk::{IntField, LayoutParams, InsetsFrameProvider, InsetsFrameProviders};
use binder::SpIBinder;

pub(super) mod ids { include!(concat!(env!("OUT_DIR"), "/systemui_system_bar_resource_ids.rs")); }

/// Original getBarLayoutParams, with four independently allocated variants.
/// The same source owner Binder is used across all descriptions; each original
/// LayoutParams constructor still creates its own window token.
pub fn bar_layout_params(context: &Context, source_owner: &SpIBinder, rotation: i32)
    -> Result<LayoutParams, CallbackFailure> {
    let params = bar_layout_params_for_rotation(context, source_owner, rotation)?;
    let mut rotations = Vec::with_capacity(4);
    for rotation in 0..4 { rotations.push(bar_layout_params_for_rotation(context, source_owner, rotation)?); }
    let rotations: Vec<_> = rotations.iter().map(Some).collect();
    // All five freshly created objects are confined to this original MAIN call;
    // variants are leaves and no other owner can mutate the graph during setup.
    params.set_rotation_params_on_main(Some(&rotations))?;
    Ok(params)
}

fn bar_layout_params_for_rotation(context: &Context, source_owner: &SpIBinder, rotation: i32)
    -> Result<LayoutParams, CallbackFailure> {
    let height = native_system_bar_utils_sdk::status_bar_height_for_rotation(context, rotation)?;
    let params = LayoutParams::new(-1, height, 2000, 8 | 0x0080_0000 | i32::MIN, -3)?;
    params.set_integer(IntField::PrivateFlags, 1 << 24)?;
    let token = native_binder_constructor_sdk::new_plain_token()?;
    params.set_token(Some(&token))?;
    params.set_integer(IntField::Gravity, 48)?;
    params.set_integer(IntField::FitInsetsTypes, 0)?;
    params.set_title(Some(&"StatusBar".encode_utf16().collect::<Vec<_>>()))?;
    params.set_package(Some(&context.package_name().encode_utf16().collect::<Vec<_>>()))?;
    params.set_integer(IntField::CutoutMode, 3)?;

    let gesture = InsetsFrameProvider::new(Some(source_owner), 0, 32)?;
    let safe_touch_height = context.context_resources()
        .map_err(|error| error.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .dimension(ids::DISPLAY_CUTOUT_TOUCHABLE_REGION_SIZE)
        .map_err(|error| error.into_callback_failure())?;
    if safe_touch_height > 0 {
        gesture.set_minimal_insets_size_in_display_cutout_safe(Some([0, safe_touch_height, 0, 0]))?;
    }
    let status = InsetsFrameProvider::new(Some(source_owner), 0, 1)?;
    status.set_insets_size(Some([0, height, 0, 0]))?;
    let tappable = InsetsFrameProvider::new(Some(source_owner), 0, 64)?;
    tappable.set_insets_size(Some([0, height, 0, 0]))?;
    let providers = InsetsFrameProviders::new(3)?;
    providers.set(0, Some(&status))?;
    providers.set(1, Some(&tappable))?;
    providers.set(2, Some(&gesture))?;
    params.set_provided_insets(Some(&providers))?;
    Ok(params)
}

use crate::status_bar_content_insets_provider::{StatusBarContentInsetsProvider,
    StatusBarContentInsetsChangedListener};
use native_application_client::InwardApplicationContext;
use native_view_client::{View, ViewMember};
use crate::status_bar_content_insets_provider::ids as window_ids;
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone, Copy, Default)]
struct State { force_visible: bool, launch_running: bool, ongoing_visible: bool }
struct Fields {
    attached: bool,
    view_added: bool,
    bar_height: i32,
    state: State,
    params: Option<LayoutParams>,
    insets_listener: Option<Arc<dyn StatusBarContentInsetsChangedListener>>,
}

/// context/view / inward component members / actual WindowManager and window / component lifetime.
/// launch_container / inward child member / same XML anchor / component lifetime.
/// content_insets / root-owned shared provider / geometry and registration / root lifetime.
/// changed/params / owned actual Frame attributes / original copy/update / controller lifetime.
/// MAIN serializes operations; callers retain the complete Application/component
/// across every WindowManager/View operation and callback RETURN. The provider's
/// listener uses an inward weak member to avoid provider -> controller -> provider.
pub struct StatusBarWindowController {
    context: InwardApplicationContext,
    view: ViewMember,
    launch_container: Option<ViewMember>,
    content_insets: Arc<StatusBarContentInsetsProvider>,
    window_service: native_window_manager_service_sdk::WindowManagerService,
    source_owner: SpIBinder,
    changed: LayoutParams,
    fields: Mutex<Fields>,
}
struct InsetsChanged { controller: Weak<StatusBarWindowController> }
impl StatusBarContentInsetsChangedListener for InsetsChanged {
    fn on_status_bar_content_insets_changed(&self) -> Result<(), CallbackFailure> {
        let controller = self.controller.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        controller.calculate_locations()
    }
}
impl StatusBarWindowController {
    /// Original StatusBarWindowModule provider and window constructor. The scope
    /// is the original component, and the inflater receives its actual Context.
    pub(crate) fn new(
        context: InwardApplicationContext,
        content_insets: Arc<StatusBarContentInsetsProvider>,
        window_service: native_window_manager_service_sdk::WindowManagerService,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let source = context.rooted()?;
        let outer = Context::from_borrowed(source.as_abi());
        let inflater = outer.layout_inflater().map_err(native_context_sdk::Error::into_callback_failure)?;
        let root = inflater.outward()?.inflate(window_ids::SUPER_STATUS_BAR, None)?;
        if !root.class_name().iter().copied().eq(
            "com.android.systemui.statusbar.window.StatusBarWindowView".encode_utf16())
        {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        let launch_container = root.view()
            .find_view_by_id(window_ids::STATUS_BAR_LAUNCH_ANIMATION_CONTAINER as i32)?
            .map(|view| view.into_member());
        let changed = LayoutParams::new(-1, -1, 2, 0, -1)?;
        let height = current_height(&outer)?;
        let source_owner = native_binder_constructor_sdk::new_plain_token()?;
        Ok(Arc::new(Self {
            context,
            view: root.into_member(),
            launch_container,
            content_insets,
            window_service,
            source_owner,
            changed,
            fields: Mutex::new(Fields {
                attached: false, view_added: false, bar_height: height, state: State::default(),
                params: None, insets_listener: None,
            }),
        }))
    }
    /// Add the actual original child with the supplied LayoutParams.
    /// # Safety
    /// Same original main hierarchy and complete source.
    pub fn add_view_to_window(&self, child: &View, params: &native_view_client::LayoutParams)
        -> Result<(), CallbackFailure> {
        self.view.with_rooted(|root| root.view().add_view(Some(child), -1, params))
    }
    /// Same background view of the original inflated status-bar window.
    /// # Safety
    /// Same original main hierarchy and complete source.
    pub fn background_view(&self) -> Result<Option<native_view_client::ViewResult>, CallbackFailure> {
        self.view.with_rooted(|root|
            root.view().find_view_by_id(window_ids::STATUS_BAR_CONTAINER as i32))
    }
    /// Actual super_status_bar.xml root used by FragmentService.getFragmentHostManager.
    pub(crate) fn window_view(&self) -> &ViewMember {
        &self.view
    }
    /// Same child used by the original launch animation controller.
    pub fn launch_animation_container(&self) -> Option<&ViewMember> {
        self.launch_container.as_ref()
    }
    /// Original attach, preserving assignment/addView/copy/register/update/apply order.
    pub fn attach(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let rotation = context.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rotation()?;
        let params = bar_layout_params(&context, &self.source_owner, rotation)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).params = Some(params.clone());
        let manager = context.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
        self.view.with_rooted(|root| manager.add_view(Some(root.view()), &params))?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_added = true;
        self.changed.copy_from_on_main(&params)?;
        let listener = Arc::new(InsetsChanged { controller: Arc::downgrade(self) });
        self.content_insets.add_callback(listener.clone());
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insets_listener = Some(listener);
        self.calculate_locations()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).attached = true;
        self.apply()
    }

    /// Removes the same system-bar window and its published local inset listener.
    pub fn detach(&self) -> Result<(), CallbackFailure> {
        let (listener, view_added) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.attached = false;
            (fields.insets_listener.take(), fields.view_added)
        };
        if let Some(listener) = listener {
            self.content_insets.remove_callback(&listener);
        }
        if view_added {
            let source = self.context.rooted()?;
            let context = Context::from_borrowed(source.as_abi());
            let manager = context.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
            self.view.with_rooted(|root| manager.remove_view_immediate(root.view()))?;
        }
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.view_added = false;
            fields.params.take()
        };
        drop(retired);
        Ok(())
    }
    fn calculate_locations(&self) -> Result<(), CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let cutout = context.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.cutout()?;
        let mut bounds = Vec::with_capacity(4);
        for rotation in 0..4 {
            bounds.push(self.content_insets.privacy_chip_bounds_for_rotation(rotation, cutout.clone())?);
        }
        let references: Vec<_> = bounds.iter().map(Some).collect();
        let display = context.display_id().map_err(native_context_sdk::Error::into_callback_failure)?;
        match self.window_service.update_static_privacy_indicator_bounds(display, Some(&references)) {
            Ok(()) => Ok(()), Err(failure) if failure.remote_exception => Ok(()),
            Err(failure) => Err(failure.original),
        }
    }
    /// Original config refresh; commits new bar height before applying state.
    pub fn refresh_status_bar_height(&self) -> Result<(), CallbackFailure> {
        let source = self.context.rooted()?;
        let height = current_height(&Context::from_borrowed(source.as_abi()))?;
        let changed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.bar_height == height { false } else { fields.bar_height = height; true }
        };
        if changed { self.apply()?; } Ok(())
    }
    /// Original force-visible state; other force sources keep their priority.
    pub fn set_force_status_bar_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state.force_visible = visible;
        self.apply()
    }
    /// Original ongoing-process visibility state.
    pub fn set_ongoing_process_requires_status_bar_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state.ongoing_visible = visible;
        self.apply()
    }
    /// Original launch state, including its unchanged-value early return.
    pub fn set_launch_animation_running(&self, running: bool) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.state.launch_running == running { return Ok(()); }
            fields.state.launch_running = running;
        }
        self.apply()
    }
    fn apply(&self) -> Result<(), CallbackFailure> {
        let (state, height, params) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.attached { return Ok(()); }
            (fields.state, fields.bar_height, fields.params.clone())
        };
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let old = self.changed.integer(IntField::PrivateFlags)?;
        let force = state.force_visible || state.launch_running || state.ongoing_visible;
        self.changed.set_integer(IntField::PrivateFlags, if force { old | (1 << 11) } else { old & !(1 << 11) })?;
        self.changed.set_integer(IntField::Height, if state.launch_running { -1 } else { height })?;
        for rotation in 0..4 {
            let height = native_system_bar_utils_sdk::status_bar_height_for_rotation(&context, rotation)?;
            let variant = self.changed.for_rotation(rotation)?;
            variant.set_integer(IntField::Height, if state.launch_running { -1 } else { height })?;
            if let Some(providers) = variant.provided_insets()? {
                for index in 0..providers.len()? {
                    providers.get(index as i32)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .set_insets_size(Some([0, height, 0, 0]))?;
                }
            }
        }
        if let Some(params) = params {
            if params.copy_from_on_main(&self.changed)? != 0 {
                let manager = context.window_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
                self.view.with_rooted(|root| manager.update_view_layout(root.view(), &params))?;
            }
        }
        Ok(())
    }
}
impl Drop for StatusBarWindowController {
    fn drop(&mut self) {
        let fields = self.fields.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(listener) = fields.insets_listener.take() {
            self.content_insets.remove_callback(&listener);
        }
    }
}
fn current_height(context: &Context) -> Result<i32, CallbackFailure> {
    let resources = context.context_resources().map_err(|error| error.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let cutout = context.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.cutout()?;
    native_system_bar_utils_sdk::status_bar_height(&resources, cutout.as_ref())
}
