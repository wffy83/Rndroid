// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RotationTouchHelper's display, sensor, and navigation-region state.
use super::{cold_actions::{Action,Actions},orientation_touch_transformer::OrientationTouchTransformer};
use crate::{launcher::{CreatedLauncher, Launcher}, launcher_state::LauncherState,
    quickstep::views::recents_view::RecentsView,
    statemanager::state_manager::{StateListener, StateListenerBody, StateManager},
    util::{display_controller::{DisplayController,DisplayInfoChangeListener,Info,NavigationMode,
    CHANGE_ALL,CHANGE_ACTIVE_SCREEN,CHANGE_ROTATION,CHANGE_NAVIGATION_MODE,CHANGE_SUPPORTED_BOUNDS},
    looper_executor::Runnable},systemui::shared::system::task_stack_change_listeners::{self,Listener,MainDispatch,TaskStackChangeListener}};
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_orientation_event_listener_client::OrientationEventListener;
use native_view_client::{OwnerBackedge, ViewWeak};
use once_cell::sync::OnceCell;
use std::sync::{Arc,Mutex,MutexGuard,Weak};
use std::rc::{Rc, Weak as RcWeak};
type Result<T>=std::result::Result<T,CallbackFailure>;
struct State{display_rotation:i32,mode:NavigationMode,sensor_rotation:i32,current_app_rotation:i32,
    prioritize_device_rotation:bool,overview:Option<usize>,task_list_frozen:bool,needs_init:bool}
pub struct RotationTouchHelper{
    transformer:Mutex<Option<Arc<OrientationTouchTransformer>>>,display:Mutex<Option<Arc<DisplayController>>>,
    display_id:i32,destroy_actions:Actions,state:Mutex<State>,
    frozen_listener:OnceCell<Listener>,
    exit_overview:OnceCell<Arc<Action>>,orientation:Mutex<Option<OrientationEventListener>>,
    destroy_frozen:Mutex<Option<Arc<Action>>>,
    context:InwardApplicationContext,source:OnceCell<OwnerBackedge>,same:Weak<Self>,
}
impl RotationTouchHelper{
    pub fn get(context:&InwardApplicationContext)->Result<Arc<Self>>{
        crate::image::class_fields()?.rotation_touch_helper(context)
    }
    pub fn new(context:InwardApplicationContext)->Result<Arc<Self>>{
        let destroy_actions=Actions::default();
        let this=Arc::new_cyclic(|same|Self{transformer:Mutex::new(None),display:Mutex::new(None),display_id:0,
            destroy_actions,state:Mutex::new(State{display_rotation:0,mode:NavigationMode::ThreeButtons,sensor_rotation:0,
                current_app_rotation:-1,prioritize_device_rotation:false,overview:None,task_list_frozen:false,needs_init:true}),
            frozen_listener:OnceCell::new(),exit_overview:OnceCell::new(),orientation:Mutex::new(None),
            destroy_frozen:Mutex::new(None),context,source:OnceCell::new(),same:same.clone()});
        this.source.set(OwnerBackedge::new(&Arc::downgrade(&this)))
            .unwrap_or_else(|_|unreachable!("one original RTH allocation"));
        let source=this.original_source();
        let body=Arc::new(FrozenListener{owner:Arc::downgrade(&this),source:source.clone()});
        let identity=Arc::as_ptr(&body)as usize;
        this.frozen_listener.set(Listener::new(body,identity))
            .unwrap_or_else(|_|unreachable!("original anonymous frozen listener"));
        let weak=Arc::downgrade(&this);
        let action=Action::new(move||{
            let this=required(&weak)?;lock(&this.state).overview=None;this.enable_multiple_regions(false)
        });
        this.exit_overview.set(action).unwrap_or_else(|_|unreachable!("original exit runnable"));
        // Original private constructor reads mNeedsInit, and init sets it false
        // only after constructing its real OrientationEventListener.
        if lock(&this.state).needs_init{this.init()?;}Ok(this)
    }
    pub fn original_source(&self)->OwnerBackedge{self.source.get().expect("before any escape").clone()}
    fn rooted(&self)->Result<Reference>{self.original_source().rooted()}
    fn display(&self)->Result<Arc<DisplayController>>{lock(&self.display).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn info(&self)->Result<Arc<Info>>{self.display()?.get_info().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn transformer(&self)->Result<Arc<OrientationTouchTransformer>>{lock(&self.transformer).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn frozen(&self)->Result<&Listener>{self.frozen_listener.get().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn resources(&self)->Result<native_system_resources_client::Resources>{
        let application=self.context.rooted()?;Context::from(&application).context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn init(&self)->Result<()>{unsafe{
        if !lock(&self.state).needs_init{return Ok(());}
        let result=(||{
            let display=crate::image::class_fields()?.display_controller(&self.context)?;
            let old=lock(&self.display).replace(display);drop(old);
            let resources=self.resources()?;
            let context=self.context.clone();
            let mode=lock(&self.state).mode;
            let transformer=OrientationTouchTransformer::new(resources,mode,Arc::new(move||{
                let application=context.rooted()?;let ctx=Context::from(&application).constructor_context()?;
                native_systemui_shared::quick_step_contract::window_corner_radius(&ctx)
            }))?;
            let old=lock(&self.transformer).replace(transformer);drop(old);
            let listener:Arc<dyn DisplayInfoChangeListener>=Arc::new(DisplayListener{owner:self.same.clone(),source:self.original_source()});
            // Store the original same-object identity on the interface facet,
            // not the temporary Arc<DisplayListener> identity.
            self.display()?.add_change_listener(Some(listener))?;
            let info=self.info()?;self.on_display_info_changed_internal(info.clone(),CHANGE_ALL,info.navigation_mode.has_gestures())?;
            let weak=self.same.clone();
            let action=Action::new(move||{
                let this=required(&weak)?;
                let listener:Arc<dyn DisplayInfoChangeListener>=Arc::new(DisplayListener{owner:this.same.clone(),source:this.original_source()});
                this.display()?.remove_change_listener(&Some(listener))
            });
            self.destroy_actions.add(&action)?;
            let application=self.context.rooted()?;
            let context=Context::from(&application).constructor_context()?;
            let body = OrientationCallback { owner: self.same.clone() };
            let listener = OrientationEventListener::new(
                &context, None, body, self.context.source_binding(), orientation_changed,
            )?;
            let old = lock(&self.orientation).replace(listener);
            drop(old);
            lock(&self.state).needs_init=false;Ok(())
        })();result
    }}
    fn setup_orientation_swipe_handler(&self)->Result<()>{
        task_stack_change_listeners::get_instance()?.register_listener(Some(self.frozen()?))?;
        let weak=self.same.clone();
        let action=Action::new(move||{
            let this=required(&weak)?;task_stack_change_listeners::get_instance()?.unregister_listener(Some(this.frozen()?))
        });
        let old=lock(&self.destroy_frozen).replace(action.clone());drop(old);
        self.destroy_actions.add(&action)
    }
    fn destroy_orientation_swipe_handler(&self)->Result<()>{
        task_stack_change_listeners::get_instance()?.unregister_listener(Some(self.frozen()?))?;
        let action=lock(&self.destroy_frozen).clone();
        if let Some(action)=action{self.destroy_actions.remove(&action);}
        Ok(())
    }
    fn on_display_info_changed_internal(&self,info:Arc<Info>,flags:i32,force_register:bool)->Result<()>{
        if flags&(CHANGE_ROTATION|CHANGE_ACTIVE_SCREEN|CHANGE_NAVIGATION_MODE|CHANGE_SUPPORTED_BOUNDS)!=0{
            lock(&self.state).display_rotation=info.rotation;
            if lock(&self.state).mode.has_gestures(){
                self.update_gesture_touch_regions()?;self.transformer()?.create_or_add_touch_region(&info)?;
                {let mut state=lock(&self.state);state.current_app_rotation=state.display_rotation;}
                let toggle={let state=lock(&self.state);(state.prioritize_device_rotation||state.current_app_rotation==state.sensor_rotation)
                    &&state.overview.is_none()&&state.task_list_frozen};
                if toggle{self.toggle_secondary_nav_bars_for_rotation()?;}
            }
        }
        if flags&CHANGE_NAVIGATION_MODE!=0{
            let new_mode=info.navigation_mode;
            // Java evaluates both getInfo and getResources even when the
            // transformer's same-mode branch immediately returns.
            self.transformer()?.set_navigation_mode(new_mode,self.info()?.as_ref(),self.resources()?)?;
            let old_mode=lock(&self.state).mode;
            if force_register||(!old_mode.has_gestures()&&new_mode.has_gestures()){self.setup_orientation_swipe_handler()?;}
            else if old_mode.has_gestures()&&!new_mode.has_gestures(){self.destroy_orientation_swipe_handler()?;}
            lock(&self.state).mode=new_mode;
        }Ok(())
    }
    pub(super) fn set_gestural_height(&self, height: i32) -> Result<()> {
        let transformer = self.transformer()?;
        let info = self.info()?;
        let resources = self.resources()?;
        transformer.set_gestural_height(height, &info, resources)
    }
    pub(super) fn update_gesture_touch_regions(&self)->Result<()>{
        if !lock(&self.state).mode.has_gestures(){return Ok(());}
        self.transformer()?.create_or_add_touch_region(self.info()?.as_ref())
    }
    pub(super) fn display_id(&self) -> i32 { self.display_id }
    pub(super) fn task_list_frozen(&self) -> bool { lock(&self.state).task_list_frozen }
    pub(super) fn begin_swipe(&self, event: BorrowedMotionEvent<'_>) -> Result<Option<i32>> {
        Self::clamp_motion_location(event)?;
        self.transformer()?.begin_swipe(event)
    }

    pub(super) fn transform_swipe(&self, event: BorrowedMotionEvent<'_>) -> Result<()> {
        Self::clamp_motion_location(event)?;
        let shell_rotation = crate::image::class_fields()?.task_animation_manager_fields.shell_transitions_rotation()?;
        self.transformer()?.transform_swipe(event, shell_rotation)
    }

    fn clamp_motion_location(event: BorrowedMotionEvent<'_>) -> Result<()> {
        let (x, y) = (event.x(0)?, event.y(0)?);
        if x < 0.0 || y < 0.0 { event.set_location(x.max(0.0), y.max(0.0))?; }
        Ok(())
    }

    pub(super) fn active_region_contains(&self, x: f32, y: f32) -> Result<bool> {
        self.transformer()?.active_region_contains(x, y)
    }

    pub(super) fn end_swipe(&self) -> Result<()> {
        self.transformer()?.end_swipe();
        Ok(())
    }

    pub(super) fn on_start_gesture(&self) -> Result<()> {
        if self.task_list_frozen() {
            self.notify_sysui(self.transformer()?.current_active_rotation())?;
        }
        Ok(())
    }

    pub(super) fn on_swipe_into_overview(&self, activity: &CreatedLauncher) -> Result<()> {
        unsafe { activity.with_activity(|launcher| {
            let manager = launcher.state_manager()?;
            let view = launcher.with_overview_panel(|recents, _| recents.original_view())?;
            let identity = view.identity();
            let frozen = {
                let mut state = lock(&self.state);
                if state.overview == Some(identity) { return Ok(()); }
                state.overview = Some(identity);
                state.task_list_frozen
            };
            let registered = (|| {
                if !frozen { self.enable_multiple_regions(true)?; }
                let listener = StateListener::new(OverviewExit {
                    helper: self.same.clone(), manager: Rc::downgrade(&manager), view, identity,
                }, launcher.activity_source()?);
                manager.add_state_listener(&listener)
            })();
            if let Err(failure) = registered {
                let _ = self.exit_overview();
                return Err(failure);
            }
            Ok(())
        }) }
    }

    pub(super) fn on_swipe_to_home(&self, activity: &CreatedLauncher) -> Result<()> {
        self.exit_overview()?;
        unsafe { activity.with_activity(|launcher| self.update_overview_rotation(launcher)) }
    }

    fn exit_overview(&self) -> Result<()> {
        self.exit_overview.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.run()
    }

    unsafe fn update_overview_rotation(&self, launcher: &Launcher) -> Result<()> {
        unsafe { launcher.with_overview_panel(|recents, view| {
            let touch = self.transformer()?.current_active_rotation();
            let display = lock(&self.state).display_rotation;
            recents.set_layout_rotation(view, touch, display)
        }) }
    }
    fn notify_sysui(&self,rotation:i32)->Result<()>{
        let source=self.original_source().rooted_shared()?;let context=self.context.clone();
        crate::image::class_fields()?.executors(&self.context)?.ui_helper.execute(Runnable::new(move||{
            crate::image::class_fields()?.system_ui_proxy(&context)?.notify_prioritized_rotation(rotation)
        }),&source)
    }
    fn enable_multiple_regions(&self,enable:bool)->Result<()>{
        self.transformer()?.enable_multiple_regions(enable,self.info()?.as_ref())?;
        self.notify_sysui(self.transformer()?.quick_step_starting_rotation())?;
        let enabled=enable&&lock(&self.state).overview.is_none()&&!crate::image::class_fields()?.test_protocol_fields.disable_sensor_rotation();
        if enabled{let rotation=lock(&self.state).current_app_rotation;lock(&self.state).sensor_rotation=rotation;}
        let orientation=lock(&self.orientation).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source=self.original_source().rooted_shared()?;
        crate::image::class_fields()?.executors(&self.context)?.ui_helper.execute(Runnable::new(move||{
            if enabled{orientation.enable()}else{orientation.disable()}
        }),&source)
    }
    fn toggle_secondary_nav_bars_for_rotation(&self)->Result<()>{
        self.transformer()?.set_single_active_region(self.info()?.as_ref())?;self.notify_sysui(self.transformer()?.current_active_rotation())
    }
    pub fn destroy(&self)->Result<()>{
        self.end_swipe()?;
        self.destroy_actions.run_iterator()?;
        lock(&self.state).needs_init=true;Ok(())
    }
}
struct DisplayListener{owner:Weak<RotationTouchHelper>,source:OwnerBackedge}
impl DisplayInfoChangeListener for DisplayListener{
    fn original_identity(&self)->Option<u64>{Some(self.source.allocation_identity()as u64)}
    fn on_display_info_changed(&self,_context:&Context,info:Arc<Info>,flags:i32)->Result<()>{
        required(&self.owner)?.on_display_info_changed_internal(info,flags,false)
    }
}
struct FrozenListener{owner:Weak<RotationTouchHelper>,source:OwnerBackedge}
impl TaskStackChangeListener for FrozenListener{
    fn on_recent_task_list_frozen_changed(&self, _main: &MainDispatch, frozen:bool)->Result<()>{
        let this=required(&self.owner)?;lock(&this.state).task_list_frozen=frozen;
        if frozen||lock(&this.state).overview.is_some(){return Ok(());}this.enable_multiple_regions(false)
    }
    fn on_activity_rotation(&self, _main: &MainDispatch, display_id:i32)->Result<()>{
        let this=required(&self.owner)?;if display_id!=this.display_id{return Ok(());}
        lock(&this.state).prioritize_device_rotation=true;
        if lock(&this.state).overview.is_some(){this.exit_overview()?;}
        Ok(())
    }
}
struct OverviewExit {
    helper: Weak<RotationTouchHelper>,
    manager: RcWeak<StateManager>,
    view: ViewWeak,
    identity: usize,
}
impl StateListenerBody for OverviewExit {
    fn complete(&self, listener: &Rc<StateListener>, state: LauncherState) -> Result<()> {
        if state != LauncherState::Normal { return Ok(()); }
        let result = self.helper.upgrade().map_or(Ok(()), |helper| {
            let selected = lock(&helper.state).overview;
            if selected.is_some_and(|identity| identity != self.identity) { return Ok(()); }
            if selected.is_some() { helper.exit_overview()?; }
            if !self.view.is_alive() { return Ok(()); }
            unsafe {
                RecentsView::with_view(&self.view.rooted()?, |recents, view| {
                    let touch = helper.transformer()?.current_active_rotation();
                    let display = lock(&helper.state).display_rotation;
                    recents.set_layout_rotation(view, touch, display)
                })
            }
        });
        let retired = self.manager.upgrade().map_or(Ok(()), |manager| manager.remove_state_listener(listener));
        result.and(retired)
    }
}
struct OrientationCallback{owner:Weak<RotationTouchHelper>}
fn orientation_changed(callback:&OrientationCallback,degrees:i32)->Result<()>{
    let this=required(&callback.owner)?;
    let old=lock(&this.state).sensor_rotation;
    let rotation=super::util::recents_oriented_state::rotation_for_degrees(degrees as f32,old);
    if rotation==old{return Ok(());}
    {let mut state=lock(&this.state);state.sensor_rotation=rotation;state.prioritize_device_rotation=true;}
    if rotation==lock(&this.state).current_app_rotation{this.toggle_secondary_nav_bars_for_rotation()?;}Ok(())
}
fn required(owner:&Weak<RotationTouchHelper>)->Result<Arc<RotationTouchHelper>>{
    owner.upgrade().ok_or_else(||crate::boundary("original RTH callback lost its enclosing source"))
}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
