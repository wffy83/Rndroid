// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TaskView dismissal using the original RecentsView, AnimatorSet and UI_HELPER executor.
use super::{RecentsView, View, ViewResult, ViewWeak};
use crate::{anim::pending_animation::{AnimationEvents, FloatTarget, PendingAnimation},
    quickstep::{util::recents_oriented_state::Handler,
        views::task_view::TaskView}, util::looper_executor::Runnable};
use native_binder_failure_sdk::BinderTransactionFailure;
use native_handler_runtime::CallbackFailure;
use native_value_animator_client::AnimatorSet;
use std::rc::Rc;

const DISMISS_TASK_DURATION: i64 = 300;
type Result<T> = std::result::Result<T, CallbackFailure>;
type DismissalCompletion = Box<dyn FnOnce() -> Result<()>>;

pub(super) enum Dismissal {
    Dragging(DismissedCard),
    Settling(Rc<ActiveDismissal>),
}

pub(super) struct ActiveDismissal {
    generation: u64,
    set: AnimatorSet,
    target: Rc<Target>,
}

/// Identity of a bound card through the drag and its terminal animation.
#[derive(Clone)]
pub(crate) struct DismissedCard {
    view: ViewWeak,
    id: i32,
    tasks: [Option<(i32, i32)>; 2],
    orientation: Handler,
}

impl DismissedCard {
    fn capture(owner: &RecentsView, card: &ViewResult) -> Result<Self> {
        let (id, tasks) = TaskView::with_result(card, |task| Ok((task.view_id(), task.task_identity())))?;
        Ok(Self { view: card.weak_binding()?, id, tasks, orientation: owner.orientation_handler.get() })
    }

    fn same_binding(&self, other: &Self) -> bool {
        self.view.identity() == other.view.identity() && self.id == other.id
            && self.tasks == other.tasks && self.orientation == other.orientation
    }

    fn resolve(&self, owner: &RecentsView, view: &View) -> Result<Option<ViewResult>> {
        if owner.orientation_handler.get() != self.orientation || !self.view.is_alive() { return Ok(None); }
        let card = self.view.rooted()?;
        if view.index_of_child(card.view())? < 0 { return Ok(None); }
        let current = TaskView::with_result(&card, |task|
            Ok(task.view_id() == self.id && task.task_identity() == self.tasks))?;
        Ok(current.then_some(card))
    }
}

enum Target {
    All,
    Card { binding: DismissedCard, remove_task: bool },
}

impl RecentsView {
    pub(super) unsafe fn dismiss_all_tasks(&self, view: &View) -> Result<()> {
        unsafe { self.start_dismissal(view, Target::All, true, DISMISS_TASK_DURATION, None) }
    }

    pub(super) unsafe fn dismiss_keyboard_task(&self, view: &View) -> Result<()> {
        let Some(card) = self.task_at(view, self.paged.next_page())? else { return Ok(()); };
        let binding = DismissedCard::capture(self, &card)?;
        unsafe { self.start_dismissal(view, Target::Card { binding, remove_task: true }, true,
            DISMISS_TASK_DURATION, None) }
    }

    pub(super) unsafe fn dismiss_removed_task(&self, view: &View, id: i32, user: i32) -> Result<()> {
        if !self.handle_task_stack_changes.get() { return Ok(()); }
        let Some(card) = self.card_for_task_id(view, id)? else { return Ok(()); };
        let binding = DismissedCard::capture(self, &card)?;
        if !binding.tasks.contains(&Some((id, user))) { return Ok(()); }
        if matches!(self.pending_dismissal.borrow().as_ref(), Some(Dismissal::Settling(active))
            if matches!(active.target.as_ref(), Target::Card { binding: current, remove_task: false }
                if current.same_binding(&binding))) {
            return Ok(());
        }
        // This callback already confirmed removal through PM or ATMS. A plan
        // obtained before that confirmation can still have the old card.
        if self.task_load_request.borrow_mut().take().is_some() {
            self.task_list_change_id.set(-1);
        }
        if self.deferred_dismiss_load.borrow_mut().take().is_some() {
            self.task_list_change_id.set(-1);
        }
        // Keep the last drawn pixels until the card leaves; the removed task can
        // no longer publish or start a new visual load during the animation.
        TaskView::with_result(&card, |task| task.stop_removed_task_loads(card.view(), id))?;
        unsafe { self.start_dismissal(view, Target::Card { binding, remove_task: false }, true,
            DISMISS_TASK_DURATION, None) }
    }

    /// Gesture completion keeps the exact card and Task identities until the settled frame.
    pub(crate) unsafe fn dismiss_dragged_task(&self, view: &View, card: &DismissedCard,
        complete: bool, duration: i64, completion: DismissalCompletion) -> Result<()> {
        if !self.is_dragging_card(card) { return completion(); }
        if card.resolve(self, view)?.is_none() { return unsafe { self.cancel_dismissal(view) }.and(completion()); }
        unsafe { self.start_dismissal(view, Target::Card { binding: card.clone(), remove_task: true },
            complete, duration, Some(completion)) }
    }

    pub(crate) unsafe fn begin_task_drag(&self, view: &View, card: &DismissedCard, recatch: bool)
        -> Result<Option<f32>> {
        let Some(bound) = card.resolve(self, view)? else { return Ok(None); };
        if recatch {
            let saved = {
                let active = self.pending_dismissal.borrow();
                match active.as_ref() {
                    Some(Dismissal::Settling(anim)) if matches!(anim.target.as_ref(),
                        Target::Card { binding, remove_task: true } if binding.same_binding(card)) => Some(anim.clone()),
                    _ => None,
                }
            };
            let Some(saved) = saved else { return Ok(None); };
            let distance = dismiss_end_translation(bound.view(), card.orientation)?;
            let translation = TaskView::with_result(&bound, |task| Ok(task.secondary_dismiss_translation(card.orientation)))?;
            // Transfer ownership before cancelling so the old listener cannot retire the drag
            // or apply a load plan held for this same card between the two sequences.
            self.pending_dismissal.replace(Some(Dismissal::Dragging(card.clone())));
            if let Err(cause) = saved.set.cancel() {
                unsafe { self.cancel_dismissal(view) }?;
                return Err(cause);
            }
            return Ok(Some(if distance == 0.0 { 0.0 } else { (translation / distance).clamp(0.0, 1.0) }));
        }
        unsafe { self.cancel_dismissal(view) }?;
        if card.resolve(self, view)?.is_none() { return Ok(None); }
        self.pending_dismissal.replace(Some(Dismissal::Dragging(card.clone())));
        Ok(Some(0.0))
    }

    fn is_dragging_card(&self, card: &DismissedCard) -> bool {
        matches!(self.pending_dismissal.borrow().as_ref(), Some(Dismissal::Dragging(current))
            if current.same_binding(card))
    }

    pub(super) unsafe fn cancel_dismissal(&self, view: &View) -> Result<()> {
        let active = self.pending_dismissal.borrow_mut().take();
        match active {
            Some(Dismissal::Settling(active)) => {
                self.pending_dismissal.replace(Some(Dismissal::Settling(active.clone())));
                active.set.cancel()
            }
            Some(Dismissal::Dragging(_)) => unsafe { self.restore_after_dismissal(view) },
            None => Ok(()),
        }
    }

    unsafe fn restore_after_dismissal(&self, view: &View) -> Result<()> {
        let deferred = self.deferred_dismiss_load.borrow_mut().take();
        if view.is_attached_to_window()? {
            unsafe { self.reset_task_visuals(view) }?;
            if self.overview_enabled.get() {
                if let Some(groups) = deferred { unsafe { self.apply_load_plan(view, groups) }?; }
                return Ok(());
            }
        }
        if deferred.is_some() { self.task_list_change_id.set(-1); }
        Ok(())
    }

    unsafe fn start_dismissal(&self, view: &View, target: Target, complete: bool,
        duration: i64, completion: Option<DismissalCompletion>) -> Result<()> {
        let same_drag = matches!(&target, Target::Card { binding, remove_task: true }
            if self.is_dragging_card(binding));
        if !same_drag { unsafe { self.cancel_dismissal(view) }?; }
        let activity = self.activity()?;
        let source = activity.activity_source()?;
        let root = source.rooted()?;
        let mut animation = PendingAnimation::new(duration)?;
        match &target {
            Target::All => {
                for index in 0..self.task_view_count(view)? {
                    let card = self.task_at(view, index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    self.animate_card(&mut animation, &card, source.clone(), true)?;
                }
            }
            Target::Card { binding, .. } => {
                let Some(bound) = binding.resolve(self, view)? else {
                    return completion.map_or(Ok(()), |callback| callback());
                };
                self.animate_card(&mut animation, &bound, source.clone(), complete)?;
            }
        }
        let generation = self.dismissal_generation.get().wrapping_add(1);
        self.dismissal_generation.set(generation);
        let view = self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target = Rc::new(target);
        let listener_target = target.clone();
        let completion = std::cell::RefCell::new(completion);
        let events = AnimationEvents::new(|| Ok(()), move |finished| {
            let view = view.rooted()?;
            unsafe { RecentsView::with_view(&view, |recents, view| {
                let current = matches!(recents.pending_dismissal.borrow().as_ref(),
                    Some(Dismissal::Settling(active)) if active.generation == generation);
                if !current { return Ok(()); }
                recents.pending_dismissal.borrow_mut().take();
                let result = recents.on_dismissal_finished(view, &listener_target, finished && complete);
                let completion = completion.borrow_mut().take();
                result.and(completion.map_or(Ok(()), |callback| callback()))
            }) }
        });
        animation.add_listener(&events)?;
        let (set, _) = animation.build()?;
        let active = Rc::new(ActiveDismissal { generation, set, target });
        self.pending_dismissal.replace(Some(Dismissal::Settling(active.clone())));
        let start = active.set.start_rooted(&root, activity.application_context().source_binding());
        if let Err(error) = start {
            let matching = matches!(self.pending_dismissal.borrow().as_ref(),
                Some(Dismissal::Settling(current)) if Rc::ptr_eq(current, &active));
            if matching {
                self.pending_dismissal.borrow_mut().take();
                let view = self.original_view()?.rooted()?;
                unsafe { self.restore_after_dismissal(view.view()) }?;
            }
            return Err(error);
        }
        Ok(())
    }

    fn animate_card(&self, animation: &mut PendingAnimation, card: &ViewResult,
        source: native_activity_client::ActivitySource, dismissed: bool) -> Result<()> {
        let handler = self.orientation_handler.get();
        let shift = if dismissed { dismiss_end_translation(card.view(), handler)? } else { 0.0 };
        let weak = card.weak_binding()?;
        let getter = weak.clone();
        let translation = FloatTarget::of_view(card, source.clone(), move |_| {
            TaskView::with_result(&getter.rooted()?, |task| Ok(task.secondary_dismiss_translation(handler)))
        }, move |view, value| {
            TaskView::with_result(&weak.rooted()?, |task| task.set_secondary_dismiss_translation(view, handler, value))
        })?;
        let interpolator = crate::image::class_fields()?.interpolator_fields.fast_out_slow_in()?;
        animation.set_float(translation, "secondaryDismissTranslation", shift, &interpolator)?;
        let alpha = FloatTarget::of_view(card, source, |view| view.alpha(), |view, value| view.set_alpha(value))?;
        animation.set_float(alpha, "alpha", if dismissed { 0.0 } else { self.content_alpha.get() }, &interpolator)
    }

    unsafe fn on_dismissal_finished(&self, view: &View, target: &Target, success: bool) -> Result<()> {
        if !success {
            return unsafe { self.restore_after_dismissal(view) };
        }
        if self.deferred_dismiss_load.borrow_mut().take().is_some() {
            // This snapshot predates removal by ATMS. Let the original stack-change callback
            // query the new order instead of reintroducing a just-dismissed task.
            self.task_list_change_id.set(-1);
        }
        let clear_all = matches!(target, Target::All);
        let mut page_to_snap_to = self.paged.current_page();
        match target {
            Target::All => {
                unsafe { self.finish_recents_animation_with_pip(view, true, false, None) }?;
                self.post_task_removal(None)?;
                unsafe { self.remove_tasks_and_clear_all(view) }?;
            }
            Target::Card { binding: target, remove_task } => {
                let Some(card) = target.resolve(self, view)? else { return unsafe { self.restore_after_dismissal(view) }; };
                let index = view.index_of_child(card.view())?;
                if index >= 0 {
                    if self.running_task_id.get() == target.id {
                        unsafe { self.finish_recents_animation_with_pip(view, true, false, None) }?;
                    }
                    if index < page_to_snap_to || page_to_snap_to == self.task_view_count(view)? - 1 {
                        page_to_snap_to = page_to_snap_to.saturating_sub(1);
                    }
                    if *remove_task { self.post_task_removal(Some(target.tasks))?; }
                    unsafe { self.remove_task_card(view, &card) }?;
                    if self.focused_task_id.get() == target.id {
                        let focused = self.task_at(view, page_to_snap_to)?;
                        self.focused_task_id.set(focused.as_ref().map(|card|
                            TaskView::with_result(card, |task| Ok(task.view_id())))
                            .transpose()?.unwrap_or(-1));
                    }
                }
            }
        }
        let remaining = self.task_view_count(view)?;
        if remaining == 0 {
            if !clear_all { unsafe { self.remove_tasks_and_clear_all(view) }?; }
            self.focused_task_id.set(-1);
            self.running_task_id.set(-1);
            self.paged.set_current_page_field(0);
            self.paged.abort_scroller_animation(view, self, true)?;
            unsafe { self.start_home() }?;
        } else {
            let page = page_to_snap_to.clamp(0, remaining - 1);
            let original = self.original_view()?;
            self.paged.run_on_page_scrolls_initialized(view, Rc::new(move || {
                let receiver = original.rooted()?;
                RecentsView::with_view(&receiver, |recents, view| {
                    recents.paged.set_current_page(view, recents, page, -1)?;
                    recents.update_card_overlays(view)
                })
            }))?;
            self.for_each_task_view(view, |task, view| task.reset_transient_transform(view))?;
            self.update_curve_properties(view)?;
        }
        unsafe { self.update_state_empty_message(view) }?;
        Ok(())
    }

    fn post_task_removal(&self, tasks: Option<[Option<(i32, i32)>; 2]>) -> Result<()> {
        let activity = self.activity()?;
        let context = activity.application_context();
        let root = context.rooted()?.shared_application_reference();
        let work = Runnable::new(move || {
            if let Some(tasks) = tasks {
                for (id, _) in tasks.into_iter().flatten() {
                    if let Err(failure) = native_activity_task_manager_sdk::remove_task(id) {
                        log_remote_failure(&format!("Failed to remove task={id}"), failure)?;
                    }
                }
            } else if let Err(failure) = native_activity_task_manager_sdk::remove_all_visible_recent_tasks() {
                log_remote_failure("Failed to remove all tasks", failure)?;
            }
            Ok(())
        });
        crate::image::class_fields()?.executors(context)?.ui_helper.execute(work, &root)
    }

    /// Hit test the same visible TaskView in the live PagedView child order.
    pub(crate) fn dismiss_hit(&self, view: &View, raw: [f32; 2]) -> Result<Option<(DismissedCard, f32)>> {
        for index in 0..self.task_view_count(view)? {
            let card = self.task_at(view, index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !card.view().is_shown()? { continue; }
            let mut origin = [0; 2];
            card.view().location_on_screen(Some(&mut origin))?;
            let bounds = card.view().bounds()?;
            let mut size = [(bounds[2] - bounds[0]) as f32, (bounds[3] - bounds[1]) as f32];
            size[0] *= card.view().scale_x()?;
            size[1] *= card.view().scale_y()?;
            let mut parent = card.view().parent()?;
            while let Some(ancestor) = parent {
                let Some(ancestor) = ancestor.as_view()? else { break; };
                size[0] *= ancestor.view().scale_x()?;
                size[1] *= ancestor.view().scale_y()?;
                parent = ancestor.view().parent()?;
            }
            if (0..2).all(|axis| raw[axis] >= origin[axis] as f32 && raw[axis] < origin[axis] as f32 + size[axis]) {
                let orientation = self.orientation_handler.get();
                let distance = (dismiss_end_translation(card.view(), orientation)? * 0.5).abs();
                let target = DismissedCard::capture(self, &card)?;
                return Ok(Some((target, distance)));
            }
        }
        Ok(None)
    }

    pub(crate) fn set_drag_progress(&self, view: &View, target: &DismissedCard, fraction: f32)
        -> Result<bool> {
        if !self.is_dragging_card(target) { return Ok(false); }
        let Some(card) = target.resolve(self, view)? else { return Ok(false); };
        let handler = target.orientation;
        let offset = dismiss_end_translation(card.view(), handler)? * fraction;
        TaskView::with_result(&card, |task| task.set_secondary_dismiss_translation(card.view(), handler, offset))?;
        Ok(true)
    }

    pub(crate) unsafe fn abandon_task_drag(&self, view: &View, card: &DismissedCard) -> Result<()> {
        if self.is_dragging_card(card) { unsafe { self.cancel_dismissal(view) }?; }
        Ok(())
    }

    pub(crate) fn drag_resources(&self, view: &View, target: &DismissedCard)
        -> Result<Option<native_system_resources_client::Resources>> {
        if !self.is_dragging_card(target) { return Ok(None); }
        let Some(card) = target.resolve(self, view)? else { return Ok(None); };
        Ok(Some(card.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?))
    }
}

fn dismiss_end_translation(view: &View, handler: Handler) -> Result<f32> {
    let bounds = view.bounds()?;
    let value = match handler {
        Handler::Portrait => -2 * (bounds[3] - bounds[1]),
        Handler::Landscape => 2 * (bounds[2] - bounds[0]),
        Handler::Seascape => -2 * (bounds[2] - bounds[0]),
    };
    Ok(value as f32)
}

fn log_remote_failure(message: &str, failure: BinderTransactionFailure) -> Result<()> {
    if !failure.remote_exception { return Err(failure.failure); }
    let exception = native_throwable_sdk::failure_throwable(&failure.failure)
        .ok_or_else(|| failure.failure.clone())?;
    let tag: Vec<_> = "ActivityManagerWrapper".encode_utf16().collect();
    let message: Vec<_> = message.encode_utf16().collect();
    native_log_output::write_failure_throwable(native_log_output::MAIN, 5, &tag, &message, &exception).map(|_| ())
}
