// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WindowState insets handling and the animation leash shared by window and
//! InsetsSourceProvider animations.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use super::*;
use crate::window_manager::display_area::SurfaceAnimationAdapter;
use crate::window_manager::local_animation_adapter::LocalAnimationAdapter;
use crate::window_manager::window_animation_spec::{AnimationSpec, WindowAnimationSpec};

const WINDOW_ANIMATION: i32 = 16;
const INSETS_ANIMATION: i32 = 32;

impl WindowState {
    pub(in crate::window_manager) fn original_identity_hash_code_for_policy(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
    /// Original getEffectiveTouchableRegion, in display/global coordinates.
    /// This differs from the input-dispatch surface-local touchable region.
    pub(in crate::window_manager) fn effective_touchable_region(&self, region: &mut Region) -> Result<(), CallbackFailure> {
        let display = self.display()?;
        match (self.attributes.flags.load(Ordering::Relaxed) & (8 | 32) == 0, display) {
          (true, Some(display)) => {
            let bounds = display.configuration_pair_for_child()
                .map_err(crate::window_manager::display_area::ordering_failure)?.0.window.bounds;
            region.set_rect(bounds.left, bounds.top, bounds.right, bounds.bottom);
            self.crop_input_region_to_root_task(region)?;
            self.subtract_input_exclude_region(region);
            Ok(())
          },
          _ => self.touchable_region(region),
        }
    }
    pub(in crate::window_manager) fn check_policy_visibility_change_for_insets(&self) -> Result<(), CallbackFailure> {
        let after = self.fields.lock()
            .as_ref().expect("original WindowState fields").legacy_policy_visibility_after_animation;
        if self.is_legacy_policy_visible() == after { return Ok(()); }
        self.set_policy_visibility_flag(1, after)?;
        if !self.visible_by_policy() {
            self.window_animator()?.hide_global_for_policy_change()?;
            let service = self.service_for_surface()?;
            if self.is_focused()? { service.set_focus_may_change(true); }
            self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .set_layout_needed_for_policy();
            service.enable_screen_if_needed_for_placement()?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn given_content_insets_for_ime(&self) -> Rect {
        self.fields.lock()
            .as_ref().expect("original WindowState fields").given_content_insets
    }
    pub(in crate::window_manager) fn in_transition_self_or_parent_for_ime(&self) -> Result<bool, CallbackFailure> {
        let controller = self.with_container(|container| container.transition_controller());
        if controller.is_shell_transitions_enabled() { controller.is_container_in_transition(self) }
        else { self.is_animating(1 | 2, 1 | 8) }
    }
    pub(in crate::window_manager) fn set_insets_provider(&self, id: i32,
        provider: Arc<dyn crate::window_manager::insets_state_controller::InsetsVisibilityProvider>, controllable: bool) {
        let providers = self.with_container(|container| container.get_or_create_insets_source_providers());
        let retired = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, provider.clone());
        drop(retired);
        if controllable {
            let retired = self.controllable_inset_provider.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).replace(provider);
            drop(retired);
        }
    }
    pub(in crate::window_manager) fn insets_server_visible(&self) -> bool {
        self.would_be_visible_if_policy_ignored() && self.visible_by_policy()
    }
    pub(in crate::window_manager) fn insets_frame_data(&self) -> (Rect, Rect, bool, bool) {
        let fields = self.fields.lock();
        let fields = fields.as_ref().expect("original WindowState fields");
        (fields.window_frames.frame, fields.given_visible_insets,
            fields.window_frames.did_frame_size_change(), fields.given_insets_pending)
    }
    pub(in crate::window_manager) fn insets_surface_position(&self) -> Result<(i32, i32), CallbackFailure> {
        let frame = self.frame_for_policy();
        self.surface_position_for_frame(frame.left, frame.top)
    }

    fn surface_position_for_frame(&self, mut x: i32, mut y: i32) -> Result<(i32, i32), CallbackFailure> {
        let parent = self.parent_for_ordering().as_ref().map(WindowParentLease::retain);
        if self.is_child_window.load(Ordering::Relaxed) {
            let parent = self.parent_window().ok_or_else(native_throwable_sdk::null_pointer_failure)?.reference();
            let frame = parent.frame_for_policy();
            x = x.wrapping_sub(frame.left); y = y.wrapping_sub(frame.top);
            let scale = f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed));
            if scale != 1.0 { x = (x as f32 * scale + 0.5) as i32; y = (y as f32 * scale + 0.5) as i32; }
            let insets = *parent.attributes.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            self.transform_surface_insets_position(insets);
            let point = self.fields.lock()
                .as_ref().expect("original WindowState fields").tmp_point;
            x = x.wrapping_add(point.0); y = y.wrapping_add(point.1);
        } else if let Some(parent) = parent {
            let starting = self.fields.lock()
                .as_ref().expect("original WindowState fields").starting_data.clone();
            let associated = starting.as_ref().and_then(|data| data.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).associated_task.clone());
            let bounds = if associated.is_some() {
                let starting = self.fields.lock()
                    .as_ref().expect("original WindowState fields").starting_data.clone();
                let starting = starting.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let task = starting.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .associated_task.as_ref().and_then(Weak::upgrade);
                let task = task.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                task.window_configuration_for_ordering()?.bounds
            } else { parent.bounds()? };
            x = x.wrapping_sub(bounds.left); y = y.wrapping_sub(bounds.top);
        }
        let insets = *self.attributes.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.transform_surface_insets_position(insets);
        let (point, translation) = {
            let fields = self.fields.lock();
            let fields = fields.as_ref().expect("original WindowState fields");
            (fields.tmp_point, fields.surface_translation_y)
        };
        Ok((x.wrapping_sub(point.0), y.wrapping_sub(point.1).wrapping_add(translation)))
    }

    pub(in crate::window_manager) fn start_insets_control_animation(&self, owner: Arc<Mutex<Option<Transaction>>>,
        adapter: Arc<dyn SurfaceAnimationAdapter>, hidden: bool) -> Result<(), CallbackFailure> {
        self.start_surface_animation(owner, adapter, hidden, INSETS_ANIMATION)
    }

    pub(in crate::window_manager) fn start_window_animation(&self,
        animation: Arc<native_framework::native_view_animation::Animation>) -> Result<(), CallbackFailure> {
        if self.controllable_inset_provider_for_policy().is_some() { return Ok(()); }
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info = display.display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?;
        let frame = self.frame_for_policy();
        animation.initialize(frame.width(), frame.height(), info.app_width, info.app_height)?;
        animation.restrict_duration(3000)?;
        let service = self.service_for_surface()?;
        animation.scale_current_duration(service.window_animation_scale_locked());
        let position = self.fields.lock()
            .as_ref().expect("original WindowState fields").surface_position;
        let spec = WindowAnimationSpec::new(animation, position, Rect::default(), false, 1, 0.0);
        self.start_local_window_animation(&service, AnimationSpec::Window(spec))?;
        service.schedule_animation_locked()
    }

    pub(super) fn start_move_animation(&self, left: i32, top: i32) -> Result<(), CallbackFailure> {
        if self.controllable_inset_provider_for_policy().is_some() { return Ok(()); }
        let previous = self.fields.lock()
            .as_ref().expect("original WindowState fields").window_frames.last_frame;
        let from = self.surface_position_for_frame(previous.left, previous.top)?;
        let to = self.surface_position_for_frame(left, top)?;
        let service = self.service_for_surface()?;
        let context = service.context_for_display_content().map_err(CallbackFailure::new)?;
        let animation = native_framework::native_transition_animation::TransitionAnimation::load_animation_from_context(
            &context, crate::window_manager::wms_instance::resources::WINDOW_MOVE_FROM_DECOR as i32,
        )?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let duration = (animation.compute_duration_hint() as f32 * service.window_animation_scale_locked()) as i64;
        self.start_local_window_animation(&service, AnimationSpec::Move {
            from, to, duration, interpolator: animation.interpolator(),
        })
    }

    fn start_local_window_animation(&self, service: &WindowManagerService, spec: AnimationSpec)
        -> Result<(), CallbackFailure> {
        let runner = service.surface_animation_runner_for_container()?;
        let adapter = LocalAnimationAdapter::for_window(spec, &runner, self.self_reference.clone());
        self.start_surface_animation(self.pending_transaction_for_window()?, adapter,
            self.window_animator()?.last_hidden(), WINDOW_ANIMATION)
    }

    fn start_surface_animation(&self, owner: Arc<Mutex<Option<Transaction>>>,
        adapter: Arc<dyn SurfaceAnimationAdapter>, hidden: bool, kind: i32)
        -> Result<(), CallbackFailure> {
        let mut lease = PendingTransactionLease::new(owner.clone()).map_err(crate::window_manager::display_area::ordering_failure)?;
        let transaction = lease.transaction();
        let values = self.reset_animation_for_cancel(transaction)?;
        self.finish_animation_cancel(transaction, values, true)?;
        let retired = self.with_container(|container| container.begin_animation(kind, adapter.clone(), None, None));
        drop(retired);
        let Some(surface) = self.surface_control() else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "WindowManager", "Unable to start animation, surface is null or no children.");
            // Original no-surface branch calls public cancelAnimation (and commits).
            drop(lease);
            return self.cancel_animation();
        };
        let mut builder = self.make_surface()?;
        let mut name = surface.description_utf16();
        let suffix = if kind == INSETS_ANIMATION { "insets_animation" } else { "window_animation" };
        name.extend(" - animation-leash of ".encode_utf16());
        name.extend(suffix.encode_utf16());
        builder.set_container_layer().set_parent_nullable(self.parent_surface_control()?)
            .set_name_utf16(&name).set_hidden(hidden).set_effect_layer()
            .set_callsite("SurfaceAnimator.createAnimationLeash");
        let leash = builder.build().map_err(SurfaceCreateError::into_callback_failure)?;
        transaction.set_window_crop(&leash, surface.width(), surface.height())?;
        transaction.set_position(&leash, 0.0, 0.0)?;
        transaction.show(&leash)?;
        transaction.set_alpha(&leash, if hidden { 0.0 } else { 1.0 })?;
        transaction.reparent(&surface, &leash)?;
        self.with_container(|container| {
            container.set_animator_leash(leash.clone());
            container.invalidate_animation_layer();
            container.set_current_animation_leash(leash.clone());
        });
        if let Some(parent) = self.parent_for_ordering().as_ref().map(WindowParentLease::retain) {
            parent.assign_child_layers_to(transaction)?;
        }
        transaction.set_position(&surface, 0.0, 0.0)?;
        let sync = self.sync_transaction_for_window()?;
        if !Arc::ptr_eq(&owner, &sync) {
            PendingTransactionLease::new(sync).map_err(crate::window_manager::display_area::ordering_failure)?
                .transaction().set_position(&surface, 0.0, 0.0)?;
        }
        self.with_container(|container| container.commit_surface_position(0, 0));
        if self.with_container(|container| container.animation_start_delayed()) { return Ok(()); }
        if kind == INSETS_ANIMATION {
            // The original ControlAdapter's persistent control ends by cancellation.
            return adapter.start_insets_control(leash, transaction);
        }
        let window = self.self_reference.clone();
        let animation = Arc::downgrade(&adapter);
        adapter.start_local_animation(leash, transaction, Arc::new(move || {
            let Some(animation) = animation.upgrade() else { return Ok(()); };
            window.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .finish_window_animation(animation)
        }))
    }

    fn finish_window_animation(&self, animation: Arc<dyn SurfaceAnimationAdapter>)
        -> Result<(), CallbackFailure> {
        let service = self.service_for_surface()?;
        let global = service.global_lock_for_animator()?;
        global.with_lock(|| {
            if service.take_animation_transfer_for_finish(&animation) {
                return Err(crate::window_manager::display_area::ordering_failure(
                    "actual transferred SurfaceAnimator finish target is not paired"));
            }
            let values = self.with_container(|container| container.animation_cancel_values());
            if !values.animation.as_ref().is_some_and(|active| Arc::ptr_eq(active, &animation)) {
                return Ok(());
            }
            let owner = self.sync_transaction_for_window()?;
            let mut transaction = PendingTransactionLease::new(owner)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            self.reset_surface_animation(transaction.transaction(), &values, true)?;
            drop(transaction);
            DisplayAreaObject::on_animation_finished(self, values.animation_type, Some(animation.as_ref()))?;
            if let Some(finished) = values.finished {
                finished.on_animation_finished(values.animation_type, animation.as_ref())?;
            }
            self.with_container(|container| container.set_animation_finished(true));
            Ok(())
        })
    }
}
