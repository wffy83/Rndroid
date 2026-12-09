// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same Recents receiver and its distinct original TaskStack anonymous listener.
//! Model/cache owner supplies the real list/dispatch contracts; these bodies
//! retain the original cold guards and actual empty field/child reads.
use super::*;
use crate::quickstep::views::task_view::TaskView;
use crate::systemui::shared::system::task_stack_change_listeners::{MainDispatch, TaskStackChangeListener};
use crate::util::looper_executor::Runnable;
use native_context_sdk::Context;
use native_systemui_shared::thumbnail_data::ThumbnailData;
pub struct RecentsCallbacks {
    view: ViewWeak,
}
impl RecentsCallbacks {
    pub fn new(view: ViewWeak) -> Arc<Self> {
        Arc::new(Self { view })
    }
    /// This facet is the original RecentsView `this`, not another listener
    /// allocation. Public Reference.data is an envelope, never that identity.
    pub fn original_identity(&self) -> usize {
        self.view.identity()
    }
    pub fn high_res_loading_changed(&self, _enabled: bool) -> Result<(), CallbackFailure> {
        self.with_view(|recents, view| unsafe { recents.load_visible_thumbnails(view, true) })
    }

    pub fn task_thumbnail_changed(&self, task_id: i32, thumbnail: &Arc<ThumbnailData>)
        -> Result<(), CallbackFailure> {
        self.with_view(|recents, view| unsafe { recents.apply_thumbnail_update(view, task_id, thumbnail) })
    }

    pub fn task_package_icon_changed(&self, package: &[u16], user: i32) -> Result<(), CallbackFailure> {
        self.with_view(|recents, view| {
            if recents.task_view_count(view)? == 0 { return Ok(()); }
            let model = recents.model.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let cache = model.icon_cache()?;
            unsafe { recents.for_each_task_view(view, |task, card| task.package_icon_changed(card, &cache, package, user)) }
        })
    }

    pub fn task_icon_changed(&self, task_id: i32) -> Result<(), CallbackFailure> {
        self.with_view(|recents, view| {
            unsafe { recents.for_each_task_view(view, |task, card| {
                if task.task_identity().iter().flatten().any(|&(id, _)| id == task_id) {
                    let activity = recents.activity()?;
                    let dp = activity.device_profile()?;
                    let [left, top, right, bottom] = recents.get_task_size(view)?;
                    let dimension = crate::quickstep::base_activity_interface::BaseActivityInterface::<crate::launcher_state::LauncherState>::task_dimension(
                        &activity.application_context(), &dp)?;
                    let scale = (dimension[0] / (right - left) as f32).min(dimension[1] / (bottom - top) as f32);
                    task.refresh_thumbnail_splash(card, scale)?;
                }
                Ok(())
            }) }?;
            // LauncherRecentsView reads the Activity field even with no matching TaskView.
            if recents.activity()?.has_pending_split_select_info() {
                return Err(crate::boundary(
                    "Launcher pending split-select icon recovery is outside cold Home",
                ));
            }
            Ok(())
        })
    }

    fn with_view(&self, callback: impl FnOnce(&RecentsView, &View) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        with_recents_view(&self.view, callback)
    }
}

fn with_recents_view(view: &ViewWeak, callback: impl FnOnce(&RecentsView, &View) -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    view.with_rooted(|result| RecentsView::with_view(result, callback))
}

pub struct TaskStackCallbacks {
    // Weak RecentsView backedge; the shared TaskStack list owns this object.
    view: ViewWeak,
}
impl TaskStackCallbacks {
    pub fn new(view: ViewWeak) -> Arc<Self> {
        Arc::new(Self { view })
    }
    /// Unlike the two facets above, Java allocates this anonymous object.
    pub fn original_identity(this: &Arc<Self>) -> usize {
        Arc::as_ptr(this) as usize
    }
    /// Ignore callbacks while Overview is not handling stack changes.
    fn task_stack_event(&self) -> Result<(), CallbackFailure> {
        with_recents_view(&self.view, |recents, view| {
            if recents.handle_task_stack_changes.get() {
                unsafe { recents.reload_if_needed(view) }?;
            }
            Ok(())
        })
    }
}
impl TaskStackChangeListener for TaskStackCallbacks {
    fn on_activity_pinned(&self, _main: &MainDispatch, _package: Option<&[u16]>, _user: i32,
        _task: i32, _stack: i32) -> Result<(), CallbackFailure> {
        self.task_stack_event()
    }

    fn on_activity_unpinned(&self, _main: &MainDispatch) -> Result<(), CallbackFailure> {
        self.task_stack_event()
    }

    fn on_task_removed(&self, _main: &MainDispatch, task_id: i32) -> Result<(), CallbackFailure> {
        with_recents_view(&self.view, |recents, view| unsafe { recents.check_removed_task(view, task_id) })
    }
}

impl RecentsView {
    unsafe fn check_removed_task(&self, view: &View, id: i32) -> Result<(), CallbackFailure> {
        if !self.handle_task_stack_changes.get() { return Ok(()); }
        let Some(card) = self.card_for_task_id(view, id)? else { return Ok(()); };
        let Some(task) = TaskView::with_result(&card, |task| Ok(task.task_info(id)))? else { return Ok(()); };
        let user = task.user_id();
        let component = task.base_component();
        let activity = self.activity()?;
        let context = activity.application_context().clone();
        let source = context.rooted()?.shared_application_reference();
        let executors = crate::image::class_fields()?.executors(&context)?;
        let main = executors.main.clone();
        let original = self.original_view()?;
        let publication = source.clone();
        executors.ui_helper.execute(Runnable::new(move || {
            let application = context.rooted()?;
            let manager = Context::from(&application).package_manager()
                .map_err(native_context_sdk::Error::into_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let apk_removed = manager.task_activity_info(component.as_ref(), user)?.is_none();
            let original = original.clone();
            main.execute(Runnable::new(move || unsafe {
                if !original.is_alive() { return Ok(()); }
                RecentsView::with_view(&original.rooted()?, |recents, view|
                    recents.on_removed_task_checked(view, id, user, apk_removed))
            }), &publication)
        }), &source)
    }

    unsafe fn on_removed_task_checked(&self, view: &View, id: i32, user: i32, apk_removed: bool)
        -> Result<(), CallbackFailure> {
        if !self.handle_task_stack_changes.get() { return Ok(()); }
        let model = self.current_model()?;
        if apk_removed {
            model.invalidate_recent_tasks()?;
            return unsafe { self.dismiss_removed_task(view, id, user) };
        }
        let original = self.original_view()?;
        model.is_task_removed(id, Arc::new(move |removed| unsafe {
            if !removed || !original.is_alive() { return Ok(()); }
            RecentsView::with_view(&original.rooted()?, |recents, view|
                recents.dismiss_removed_task(view, id, user))
        }), self.task_filter())
    }
}
