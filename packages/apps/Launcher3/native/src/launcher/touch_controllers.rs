// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Quickstep's private TouchController array and its constructor order.
use super::Launcher;
use crate::{touch::{portrait_states_touch_controller::PortraitStatesTouchController,
    gestural_touch_controllers::{NavBarToHomeTouchController, NoButtonNavbarToOverviewTouchController, NoButtonQuickSwitchTouchController},
    status_bar_touch_controller::StatusBarTouchController,launcher_task_view_controller::LauncherTaskViewController,
    two_button_navbar_touch_controller::TwoButtonNavbarTouchController,quick_switch_touch_controller::QuickSwitchTouchController},
    util::display_controller::NavigationMode,views::base_drag_layer::TouchController};
use native_handler_runtime::CallbackFailure;
use std::rc::Rc;

fn push_controller(
    controllers: &mut Vec<Rc<dyn TouchController>>,
    controller: Rc<dyn TouchController>,
) -> Result<(), CallbackFailure> {
    controllers.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    controllers.push(controller);
    Ok(())
}
// Launcher owns its DragController; the DragLayer controller array (original
// mControllers) keeps only a weak edge, since that controller's listener lists reach
// this DragLayer's own class fields. A released controller handles no touch.
struct LauncherOwned<T>(std::rc::Weak<T>);
impl<T:TouchController> TouchController for LauncherOwned<T>{
    fn on_controller_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        match self.0.upgrade(){Some(controller)=>controller.on_controller_touch_event(event),None=>Ok(false)}
    }
    fn on_controller_intercept_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        match self.0.upgrade(){Some(controller)=>controller.on_controller_intercept_touch_event(event),None=>Ok(false)}
    }
}
impl Launcher{
    pub(crate) unsafe fn create_touch_controllers(&self)->Result<Box<[Rc<dyn TouchController>]>,CallbackFailure>{
        let mode=self.class_statics.display_controller(self.application_context())?.get_info()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.navigation_mode;
        let mut controllers = Vec::new();
        push_controller(&mut controllers, Rc::new(LauncherOwned(Rc::downgrade(&self.drag_controller()?))))?;
        let activity=self.same_instance()?;
        match mode{
            NavigationMode::ThreeButtons => {
                push_controller(&mut controllers, PortraitStatesTouchController::new(&activity)?)?;
            }
            NavigationMode::TwoButtons=>{
                push_controller(&mut controllers, TwoButtonNavbarTouchController::new(&activity)?)?;
                let quick=if self.device_profile()?.is_vertical_bar_layout(){QuickSwitchTouchController::new_transposed(&activity)?}
                    else{QuickSwitchTouchController::new(&activity)?};
                push_controller(&mut controllers, quick)?;
                push_controller(&mut controllers, PortraitStatesTouchController::new(&activity)?)?;
            },
            NavigationMode::NoButton => {
                push_controller(&mut controllers, NoButtonQuickSwitchTouchController::new(&activity)?)?;
                push_controller(&mut controllers, NavBarToHomeTouchController::new(&activity)?)?;
                push_controller(&mut controllers, unsafe { NoButtonNavbarToOverviewTouchController::new(&activity) }?)?;
            }
        }
        if !self.device_profile()?.is_multi_window_mode{
            push_controller(&mut controllers, StatusBarTouchController::new(&activity)?)?;
        }
        push_controller(&mut controllers, LauncherTaskViewController::new(&activity)?)?;
        Ok(controllers.into_boxed_slice())
    }
}
