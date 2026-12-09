// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Recents' own fade around an in-place layout rotation, with the activity's real AnimatorSet.
use super::*;
use crate::anim::pending_animation::{AnimationEvents, FloatTarget, PendingAnimation};
use native_value_animator_client::AnimatorSet;

const FADE_DURATION: i64 = 300;

pub(super) struct RotationFade {
    rotation: i32,
    identity: Rc<()>,
    animator: AnimatorSet,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase { Out, In }

impl RecentsView {
    pub(super) unsafe fn animate_rotation_in_place(&self, view: &View, rotation: i32)
        -> Result<(), CallbackFailure> {
        let orientation = self.orientation()?;
        if !self.overview_enabled.get() || !view.is_attached_to_window()? || view.window_visibility()? != 0
            || orientation.recents_activity_rotation_allowed() {
            return Ok(());
        }
        if self.rotation_fade.borrow().as_ref().is_some_and(|fade| fade.rotation == rotation) {
            return Ok(());
        }
        self.cancel_rotation_fade(view)?;
        if orientation.touch_rotation() == rotation { return Ok(()); }
        unsafe { self.cancel_dismissal(view) }?;
        unsafe { self.start_rotation_fade(view, rotation, Phase::Out) }
    }

    pub(super) unsafe fn handle_recents_configuration(&self, view: &View) -> Result<(), CallbackFailure> {
        let rotation = self.activity()?.base.display()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.rotation()?;
        if self.orientation()?.set_recents_rotation(rotation) {
            unsafe { self.prepare_for_rotation(view) }?;
            unsafe { self.update_orientation_handler(view, true) }?;
        } else {
            self.on_orientation_changed()?;
        }
        Ok(())
    }

    pub(super) unsafe fn prepare_for_rotation(&self, view: &View) -> Result<(), CallbackFailure> {
        self.cancel_rotation_fade(view)?;
        unsafe { self.cancel_dismissal(view) }?;
        if self.paged.is_page_in_transition() {
            InteractionJankMonitor::get_instance()?.cancel(CUJ_RECENTS_SCROLLING)?;
        }
        self.paged.cancel_orientation_scroll(view, self)
    }

    pub(super) fn cancel_rotation_fade(&self, view: &View) -> Result<(), CallbackFailure> {
        let animation = self.rotation_fade.borrow_mut().take();
        if let Some(animation) = animation {
            let cancel = animation.animator.cancel();
            let restore = self.restore_task_alpha(view);
            cancel.and(restore)?;
        }
        Ok(())
    }

    fn restore_task_alpha(&self, view: &View) -> Result<(), CallbackFailure> {
        // Recents can leave Overview while the animation is playing. Read each card's
        // current stable alpha so cancelling a rotation cannot overwrite the new state.
        self.for_each_task_view(view, |task, child| child.set_alpha(task.stable_alpha()))
    }

    unsafe fn start_rotation_fade(&self, view: &View, rotation: i32, phase: Phase)
        -> Result<(), CallbackFailure> {
        let activity = self.activity()?;
        let source = activity.activity_source()?;
        let current = self.paged.current_page();
        let mut animation = PendingAnimation::new(FADE_DURATION)?;
        let curve = crate::image::class_fields()?.interpolator_fields.accelerate_decelerate();
        let mut has_targets = false;
        for page in 0..self.task_view_count(view)? {
            let card = self.task_at(view, page)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let alpha = card.view().alpha()?;
            if page == current && alpha != 0.0 { continue; }
            let end = if phase == Phase::Out { 0.0 } else { self.content_alpha.get() };
            if alpha == end { continue; }
            let target = FloatTarget::of_view(&card, source.clone(), |view| view.alpha(),
                |view, value| view.set_alpha(value))?;
            animation.set_float(target, "alpha", end, &curve)?;
            has_targets = true;
        }
        if !has_targets || !native_value_animator_client::are_animators_enabled() {
            return unsafe { self.advance_rotation(view, rotation, phase) };
        }
        let owner = self.original_view()?;
        let identity = Rc::new(());
        let finished = identity.clone();
        animation.add_listener(&AnimationEvents::new(|| Ok(()), move |success| {
            let view = owner.rooted()?;
            unsafe { RecentsView::with_view(&view, |recents, view| {
                recents.finish_rotation_fade(view, &finished, rotation, phase, success)
            }) }
        }))?;
        let (animator, _) = animation.build()?;
        let fade = Rc::new(RotationFade { rotation, identity, animator });
        let root = source.rooted()?;
        self.rotation_fade.replace(Some(fade.clone()));
        let start = fade.animator.start_rooted(&root, activity.application_context().source_binding());
        if let Err(cause) = start {
            self.cancel_rotation_fade(view)?;
            return Err(cause);
        }
        Ok(())
    }

    unsafe fn finish_rotation_fade(&self, view: &View, identity: &Rc<()>, rotation: i32,
        phase: Phase, success: bool) -> Result<(), CallbackFailure> {
        if !self.rotation_fade.borrow().as_ref().is_some_and(|fade| Rc::ptr_eq(&fade.identity, identity)) {
            return Ok(());
        }
        self.rotation_fade.borrow_mut().take();
        if !success || !self.overview_enabled.get() || self.orientation()?.recents_activity_rotation_allowed() {
            return self.restore_task_alpha(view);
        }
        unsafe { self.advance_rotation(view, rotation, phase) }
    }

    unsafe fn advance_rotation(&self, view: &View, rotation: i32, phase: Phase)
        -> Result<(), CallbackFailure> {
        if phase == Phase::Out {
            // resetTaskVisuals during the orientation change restores stable alpha. Keep
            // the same background cards faded on the new axis until their fade-in begins.
            let current = self.paged.current_page();
            unsafe { self.set_layout_rotation(view, rotation, self.orientation()?.display_rotation()?) }?;
            if native_value_animator_client::are_animators_enabled() {
                for page in 0..self.task_view_count(view)? {
                    if page != current {
                        let card = self.task_at(view, page)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        card.view().set_alpha(0.0)?;
                    }
                }
            }
            unsafe { self.start_rotation_fade(view, rotation, Phase::In) }
        } else {
            self.restore_task_alpha(view)
        }
    }
}
