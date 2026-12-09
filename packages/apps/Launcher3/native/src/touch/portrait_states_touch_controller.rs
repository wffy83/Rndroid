// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PortraitStatesTouchController and its original overview helper construction.
//! No gesture animation is started by these constructors.
use super::{abstract_state_change_touch_controller::{AbstractStateChangeFields, CancelState},
    single_axis_swipe_detector::{Direction, Listener}};
use crate::{launcher::Launcher, views::base_drag_layer::TouchController};
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewMember;
use once_cell::unsync::OnceCell;
use std::rc::{Rc, Weak};

struct PortraitOverviewStateTouchHelper {
    _launcher: Weak<Launcher>,
    // The original constructor stores a nullable getOverviewPanel result. A
    // later use, not this assignment, dereferences it.
    _recents_view: Option<ViewMember>,
}
pub(crate) struct PortraitStatesTouchController {
    same: Weak<Self>,
    inherited: AbstractStateChangeFields,
    overview_helper: OnceCell<PortraitOverviewStateTouchHelper>,
}
impl PortraitStatesTouchController {
    pub fn new(launcher: &Rc<Launcher>) -> Result<Rc<Self>, CallbackFailure> {
        let this = Rc::new_cyclic(|same: &Weak<Self>| {
            let cancel: Weak<dyn CancelState> = same.clone();
            Self { same: same.clone(), inherited: AbstractStateChangeFields::zeroed(cancel),
                overview_helper: OnceCell::new() }
        });
        let listener: Rc<dyn Listener> = this.clone();
        this.inherited.initialize(launcher, Rc::downgrade(&listener), Direction::Vertical)?;
        let helper = PortraitOverviewStateTouchHelper { _launcher: Rc::downgrade(launcher),
            _recents_view: launcher.overview_panel_member() };
        this.overview_helper.set(helper).unwrap_or_else(|_| unreachable!("same helper final assignment"));
        Ok(this)
    }
}
impl CancelState for PortraitStatesTouchController {
    fn clear_state(&self) -> Result<(), CallbackFailure> {
        self.inherited.clear_gesture()
    }
}
impl Listener for PortraitStatesTouchController {
    fn on_drag_start(&self, _start: bool, displacement: f32) -> Result<(), CallbackFailure> {
        let same = self.same.clone();
        unsafe { self.inherited.begin_vertical_swipe(displacement, Self::target_state,
            move || same.upgrade().map_or(Ok(()), |controller| controller.clear_state())) }
    }
    fn on_drag(&self, displacement: f32, _orthogonal: f32, _event:native_motion_event_client::BorrowedMotionEvent<'_>) -> Result<bool, CallbackFailure> {
        self.inherited.update_vertical_swipe(displacement)
    }
    fn on_drag_end(&self, velocity: f32) -> Result<(), CallbackFailure> {
        unsafe { self.inherited.end_vertical_swipe(velocity) }
    }
}
impl PortraitStatesTouchController {
    unsafe fn can_intercept(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        unsafe { Self::can_intercept_portrait(&self.inherited, event) }
    }

    pub(super) unsafe fn can_intercept_portrait(inherited: &AbstractStateChangeFields,
        event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        use crate::launcher_state::LauncherState::{Normal,AllApps,Overview};
        let activity = inherited.launcher()?;
        let anywhere = activity.is_in_state(Normal)?;
        if inherited.has_animation() {
            let apps = activity.all_apps_controller()?;
            return Ok(anywhere || event.y(0)? >= apps.shift_range() * apps.progress());
        }
        let intercepted = if activity.is_in_state(AllApps)? {
            let apps = activity.apps_view()?.acquire_on_owner()?;
            apps.fields().should_container_scroll(apps.view(), event)?
        } else if activity.is_in_state(Overview)? {
            let overview = activity.overview_panel()?;
            let view = overview.view();
            let panel = overview.fields();
            let bottom = if panel.task_view_count(view)? <= 0 {
                None
            } else {
                panel.task_at(view, 0)?.map(|task| task.view().bounds().map(|bounds| bounds[3])).transpose()?
            };
            if let Some(bottom) = bottom { event.y(0)? >= bottom as f32 }
            else { Self::over_hotseat(&activity, event.y(0)?)? }
        } else {
            anywhere || Self::over_hotseat(&activity, event.y(0)?)?
        };
        if !intercepted {
            return Ok(false);
        }
        let mask=crate::abstract_floating_view::TYPE_ALL&!(1<<6)&!(1<<8);
        Ok(activity.top_open_floating_view(mask)?.is_none())
    }

    fn over_hotseat(activity: &Launcher, y: f32) -> Result<bool, CallbackFailure> {
        let layer = activity.drag_layer()?.rooted()?;
        let bounds = layer.view().bounds()?;
        let height = bounds[3] - bounds[1];
        let hotseat_height = activity.device_profile()?.layout().hotseat_bar_size_px;
        Ok(y >= (height - hotseat_height) as f32)
    }
    pub(super) fn target_state(from:crate::launcher_state::LauncherState,positive:bool)->Result<crate::launcher_state::LauncherState,CallbackFailure>{
        use crate::launcher_state::LauncherState::{Normal,AllApps,Overview};
        Ok(match from{AllApps if !positive=>Normal,Overview=>if positive{Overview}else{Normal},Normal if positive=>AllApps,_=>from})
    }
}
impl TouchController for PortraitStatesTouchController {
    fn on_controller_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{self.inherited.on_touch(event)}
    fn on_controller_intercept_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{unsafe{
        self.inherited.intercept(event,||self.can_intercept(event),Self::target_state)
    }}
}
