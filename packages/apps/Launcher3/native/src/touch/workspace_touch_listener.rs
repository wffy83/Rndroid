// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Workspace listener, using the same Frame MotionEvent and detector.
use crate::{launcher::Launcher,workspace::Workspace,views::declared_view::cast_declared_view};
use native_gesture_detector_client::{GestureDetectorMember, LongPressAction};
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent as Event;
use native_view_client::{ScopedViewResult, TouchAction, TouchDispatch, TouchListener, TypedView, ViewWeak};
use once_cell::unsync::OnceCell;
use std::{cell::Cell,rc::{Rc,Weak}};
pub struct WorkspaceTouchListener{
    detector:OnceCell<GestureDetectorMember>,
    temp_rect:native_rect_client::Rect,launcher:Weak<Launcher>,workspace:ViewWeak<Workspace>,
    touch_down_point:Cell<[f32;2]>,touch_slop:Cell<f32>,long_press_state:Cell<i32>,
}
impl WorkspaceTouchListener{
    pub fn new(launcher:&Rc<Launcher>,workspace:&TypedView<'_, '_, Workspace>)->Result<Rc<Self>,CallbackFailure>{
        let this=Rc::new(Self{detector:OnceCell::new(),temp_rect:native_rect_client::Rect::new()?,
            launcher:Rc::downgrade(launcher),workspace:workspace.downgrade()?,touch_down_point:Cell::new([0.;2]),
            touch_slop:Cell::new(0.),long_press_state:Cell::new(0)});
        let configuration=native_view_configuration_client::ViewConfiguration::get(&launcher.base.constructor_context()?)?;
        this.touch_slop.set(configuration.scaled_touch_slop()?.wrapping_mul(2) as f32);
        let context=workspace.view().context()?;
        let listener = Rc::new(WorkspaceLongPress(Rc::downgrade(&this)));
        let detector = GestureDetectorMember::new(&context, workspace, listener)?;
        assert!(this.detector.set(detector).is_ok(),"original final GestureDetector field");Ok(this)
    }
    pub fn assign(this: &Rc<Self>, view: &native_view_client::View) -> Result<(), CallbackFailure> {
        let listener = TouchListener::new(this.clone(), Some(&this.workspace.erase()));
        view.set_touch_listener(Some(&listener))
    }
    fn launcher(&self)->Result<Rc<Launcher>,CallbackFailure>{
        self.launcher.upgrade().ok_or_else(||crate::boundary("Workspace listener lost its actual Launcher owner"))
    }
    unsafe fn can_handle_long_press(&self)->Result<bool,CallbackFailure>{
        let launcher=self.launcher()?;
        Ok(launcher.top_open_floating_view(crate::abstract_floating_view::TYPE_ALL)?.is_none()
            &&launcher.is_in_state(crate::launcher_state::LauncherState::Normal)?)
    }
    unsafe fn maybe_show_menu(&self)->Result<(),CallbackFailure>{
        if self.long_press_state.get()!=1{return Ok(());}
        if unsafe { self.can_handle_long_press() }?{
            return Err(crate::boundary("WorkspaceTouchListener requested options menu is not paired"));
        }
        self.long_press_state.set(0);Ok(())
    }
    unsafe fn touch(&self,receiver:ScopedViewResult<'_>,event:Event<'_>,source:&TouchDispatch<'_>)->Result<bool,CallbackFailure>{
        if receiver.member().identity()!=self.workspace.identity(){
            return Err(crate::boundary("Workspace listener received a different original View"));
        }
        self.detector.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .on_touch_event(event, source)?;
        let action=event.action_masked()?;
        let workspace_view = cast_declared_view::<Workspace>(&receiver)?;
        let workspace = workspace_view.fields();
        let view = workspace_view.view();
        unsafe {
            if action==0{
                let mut handle=self.can_handle_long_press()?;
                if handle{
                    let launcher=self.launcher()?;let dp=launcher.device_profile()?;
                    let layer=launcher.drag_layer()?;let insets=dp.insets();
                    let bounds=layer.rooted()?.view().bounds()?;
                    self.temp_rect.set([insets[0],insets[1],bounds[2].wrapping_sub(bounds[0]).wrapping_sub(insets[2]),
                        bounds[3].wrapping_sub(bounds[1]).wrapping_sub(insets[3])])?;
                    let margin=dp.edge_margin_px;let rect=self.temp_rect.values()?;
                    self.temp_rect.set([rect[0].wrapping_add(margin),rect[1].wrapping_add(margin),
                        rect[2].wrapping_sub(margin),rect[3].wrapping_sub(margin)])?;
                    let x=event.x(0)? as i32;let y=event.y(0)? as i32;
                    handle=self.temp_rect.contains(x,y)?;
                }
                if handle{
                    self.long_press_state.set(1);self.touch_down_point.set([event.x(0)?,event.y(0)?]);
                    if event.source()?&0x2002==0x2002&&event.button_state()?&2!=0{
                        self.maybe_show_menu()?;return Ok(true);
                    }
                }
                workspace.touch(view,event)?;return Ok(true);
            }
            if self.long_press_state.get()==2{
                event.set_action(3)?;workspace.touch(view,event)?;
                // Original normal suffix restores the masked action, not a finally.
                event.set_action(action)?;self.long_press_state.set(3);
            }
            let launcher=self.launcher()?;
            let bottom_sheet=launcher.is_in_state(crate::launcher_state::LauncherState::AllApps)?&&launcher.device_profile()?.is_tablet;
            let result=if self.long_press_state.get()==3{true}else if self.long_press_state.get()==1{
                workspace.touch(view,event)?;
                if workspace.paged.is_handling_touch(){self.long_press_state.set(0);}
                else if action==2{
                    let down=self.touch_down_point.get();let dx=down[0]-event.x(0)?;let dy=down[1]-event.y(0)?;
                    if ((dx*dx+dy*dy) as f64).sqrt() as f32>self.touch_slop.get(){self.long_press_state.set(0);}
                }
                true
            }else{bottom_sheet};
            if (action==1||action==6)&&!workspace.paged.is_handling_touch()
                &&view.child_at(workspace.paged.current_page())?.is_some(){
                workspace.wallpaper_tap(view,event)?;
            }
            if action==1||action==3{self.long_press_state.set(0);}
            if action==1&&bottom_sheet{return Err(crate::boundary("AllApps bottom-sheet state/stats transition is unpaired"));}
            Ok(result)
        }
    }
}
struct WorkspaceLongPress(Weak<WorkspaceTouchListener>);

impl LongPressAction for WorkspaceLongPress {
    fn long_press(&self, _event: Option<Event<'_>>) -> Result<(), CallbackFailure> {
        let listener = self.0.upgrade()
            .ok_or_else(|| crate::boundary("WorkspaceTouchListener lost its original field root"))?;
        unsafe { listener.maybe_show_menu() }
    }
}

impl TouchAction for WorkspaceTouchListener {
    fn touch(&self, view: ScopedViewResult<'_>, event: Event<'_>, source: TouchDispatch<'_>)
        -> Result<bool, CallbackFailure> {
        unsafe { WorkspaceTouchListener::touch(self, view, event, &source) }
    }
}
