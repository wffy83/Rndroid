// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! LocalAnimationAdapter owns no independent animation/timer/Surface state.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use crate::window_manager::display_area::SurfaceAnimationAdapter;
use crate::window_manager::surface_animation_runner::SurfaceAnimationRunner;
use crate::window_manager::surface_animator::{AnimationOwner, RunningAnimationOwner};
use crate::window_manager::window_animation_spec::{AnimationSpec, WindowAnimationSpec};
use crate::window_manager::window_state::WindowState;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use std::sync::{Arc, Weak};
use std::sync::atomic::AtomicI32;

pub(in crate::window_manager) struct LocalAnimationAdapter {
    spec: AnimationSpec,
    object_hash: AtomicI32,
    // These are original inward member edges. Accepted frame/finish work pins
    // the complete owner separately, never Task -> adapter -> runner -> Task.
    runner: Weak<SurfaceAnimationRunner>,
    owner: Owner,
    defer_finish: bool,
}
enum Owner {
    Task(Weak<crate::window_manager::task::Task>),
    Window(Weak<WindowState>),
    WindowToken(Weak<crate::window_manager::window_token::WindowToken>),
}
impl LocalAnimationAdapter {
    pub(in crate::window_manager) fn new(spec: Arc<WindowAnimationSpec>, runner: &Arc<SurfaceAnimationRunner>,
        owner: &Arc<crate::window_manager::task::Task>) -> Arc<Self> {
        Arc::new(Self { spec: AnimationSpec::Window(spec), object_hash: AtomicI32::new(0), runner: Arc::downgrade(runner),
            owner: Owner::Task(Arc::downgrade(owner)), defer_finish: false })
    }
    pub(super) fn for_window(spec: AnimationSpec, runner: &Arc<SurfaceAnimationRunner>,
        window: Weak<WindowState>) -> Arc<Self> {
        Arc::new(Self { spec, object_hash: AtomicI32::new(0), runner: Arc::downgrade(runner),
            owner: Owner::Window(window), defer_finish: false })
    }
    pub(in crate::window_manager) fn for_token_fade(spec: Arc<WindowAnimationSpec>, runner: &Arc<SurfaceAnimationRunner>,
        token: &Arc<crate::window_manager::window_token::WindowToken>, show: bool) -> Arc<Self> {
        Arc::new(Self { spec: AnimationSpec::Window(spec), object_hash: AtomicI32::new(0), runner: Arc::downgrade(runner),
            owner: Owner::WindowToken(Arc::downgrade(token)), defer_finish: !show })
    }
}
impl SurfaceAnimationAdapter for LocalAnimationAdapter {
    fn duration_hint(&self) -> i64 { self.spec.duration() }
    fn show_wallpaper(&self) -> bool { self.spec.show_wallpaper() }
    fn description_for_dump(&self) -> String {
        let identity = native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash);
        format!("com.android.server.wm.LocalAnimationAdapter@{:x}", identity as u32)
    }
    fn dump(&self, writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix: &[u16]) -> Result<(), CallbackFailure> {
        let duration = self.spec.duration();
        let description = match &self.spec {
            AnimationSpec::Window(spec) => format!("{} duration={duration}ms", spec.animation.class_name()),
            AnimationSpec::Move { from, to, .. } => format!("from={from:?} to={to:?} duration={duration}"),
            AnimationSpec::Alpha { from, to, .. } => format!("alpha {from} to {to} duration={duration}"),
        };
        crate::window_manager::wms_instance::anr_diagnostics::line_prefix_str(writer, prefix, &description)
    }
    fn status_bar_transition_start_time(&self) -> Result<i64, CallbackFailure> {
        Ok(self.spec.status_bar_start_time())
    }
    fn should_defer_animation_finish(&self) -> bool { self.defer_finish }
    fn start_local_animation(self: Arc<Self>, leash: Arc<SurfaceControl>, transaction: &mut Transaction,
        finished: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>) -> Result<(), CallbackFailure> {
        let owner = match &self.owner {
            Owner::Task(task) => RunningAnimationOwner::Container(AnimationOwner::new(
                task.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?),
            Owner::Window(window) => RunningAnimationOwner::Window(
                window.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.outward_reference()),
            Owner::WindowToken(token) => RunningAnimationOwner::Container(AnimationOwner::for_token(
                token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?),
        };
        self.runner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .start_animation(self.spec.clone(), leash, transaction, finished, owner)
    }
    fn on_animation_cancelled(&self, leash: Option<&SurfaceControl>) -> Result<(), CallbackFailure> {
        self.runner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .on_animation_cancelled(leash)
    }
}
