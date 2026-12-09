// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecentsAnimationDeviceState default-false constructor and its real
//! listeners/explicit destruction. Navigation/settings remain real queries.
use super::{cold_actions::{Action,Actions},rotation_touch_helper::RotationTouchHelper,util::nav_bar_position::NavBarPosition};
use crate::{util::{display_controller::{DisplayController,DisplayInfoChangeListener,Info,NavigationMode,CHANGE_ALL,
    CHANGE_ROTATION,CHANGE_NAVIGATION_MODE},settings_cache::{OnChangeListener,SettingsCache},
    simple_broadcast_receiver::SimpleBroadcastReceiver},
    systemui::shared::system::task_stack_change_listeners::{self,Listener,MainDispatch,TaskStackChangeListener}};
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context,ContentUri,Intent};
use native_graphics_region_sdk::Region;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_view_client::OwnerBackedge;
use once_cell::sync::OnceCell;
use std::sync::{Arc,Mutex,MutexGuard,Weak};
type Result<T>=std::result::Result<T,CallbackFailure>;
type Exclusion=crate::systemui::shared::system::system_gesture_exclusion_listener_compat::SystemGestureExclusionListenerCompat;
struct State{
    system_ui_flags:i32,mode:NavigationMode,assistant_available:bool,
    assistant_visibility:f32,user_setup_complete:bool,one_handed_enabled:bool,swipe_to_notification_enabled:bool,
    one_handed_supported:bool,pip_active:bool,user_unlocked:bool,gesture_blocking_task_id:i32,
}
pub struct RecentsAnimationDeviceState{
    context:InwardApplicationContext,display:OnceCell<Arc<DisplayController>>,display_id:i32,
    rotation:OnceCell<Arc<RotationTouchHelper>>,pip_listener:OnceCell<Listener>,
    can_ime_render_gestural_nav_buttons:bool,destroy_actions:Actions,state:Mutex<State>,
    deferred_gesture_region:Region,user_unlocked_actions:Actions,user_unlocked_receiver:SimpleBroadcastReceiver,
    exclusion_region:Mutex<Option<Region>>,exclusion_listener:OnceCell<Arc<Exclusion>>,
    source:OnceCell<OwnerBackedge>,same:Weak<Self>,
    navigation_mode_changed: OnceCell<Arc<Action>>,
}
impl RecentsAnimationDeviceState{
    pub fn new(context:InwardApplicationContext,is_instance_for_touches:bool)->Result<Arc<Self>>{
        // Preserve the original initializer order around the IME property query.
        let can_ime_render_gestural_nav_buttons=native_input_method_service_navigation_sdk::can_ime_render_gestural_nav_buttons()?;
        let destroy_actions=Actions::default();
        let deferred_gesture_region=Region::new()?;
        let user_unlocked_actions=Actions::default();
        let this=Arc::new_cyclic(|same|Self{context:context.clone(),display:OnceCell::new(),display_id:0,
            rotation:OnceCell::new(),pip_listener:OnceCell::new(),
            can_ime_render_gestural_nav_buttons,destroy_actions,state:Mutex::new(State{
                system_ui_flags:1<<28,mode:NavigationMode::ThreeButtons,assistant_available:false,
                assistant_visibility:0.0,user_setup_complete:false,one_handed_enabled:false,swipe_to_notification_enabled:false,
                one_handed_supported:false,pip_active:false,user_unlocked:false,gesture_blocking_task_id:-1}),
            deferred_gesture_region,user_unlocked_actions,
            user_unlocked_receiver:SimpleBroadcastReceiver::new_with_outward_reference(same.clone(),Self::on_receive,
                context.source_binding(),Self::rooted),exclusion_region:Mutex::new(None),exclusion_listener:OnceCell::new(),
            source:OnceCell::new(),same:same.clone(), navigation_mode_changed: OnceCell::new()});
        // Region initializer follows construction of the original receiver.
        *lock(&this.exclusion_region)=Some(Region::new()?);
        this.source.set(OwnerBackedge::new(&Arc::downgrade(&this)))
            .unwrap_or_else(|_|unreachable!("one original DeviceState"));
        this.user_unlocked_receiver.bind_source(context.source_binding())?;
        let result=(||{
            this.display.set(crate::image::class_fields()?.display_controller(&context)?)
                .unwrap_or_else(|_|unreachable!("original final DisplayController"));
            lock(&this.state).one_handed_supported=native_system_properties_read_sdk::get_boolean("ro.support_one_handed_mode",false)?;
            this.rotation.set(RotationTouchHelper::get(&context)?)
                .unwrap_or_else(|_|unreachable!("unconditional original RotationTouchHelper get"));
            if is_instance_for_touches{
                this.rotation()?.init()?;
                let helper=this.rotation()?;
                let action=Action::new(move||helper.destroy());
                this.destroy_actions.add(&action)?;
            }
            let application=context.rooted()?;let ctx=Context::from(&application);
            let manager=ctx.user_manager().map_err(native_context_sdk::Error::into_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let user=native_process_user_handle_sdk::my_user_handle()?;
            lock(&this.state).user_unlocked=manager.is_user_unlocked_object(Some(&user))?;
            if !lock(&this.state).user_unlocked{this.user_unlocked_receiver.register(&ctx,&["android.intent.action.USER_UNLOCKED"])?;}
            this.add_own_destroy(|this|{
                let application=this.context.rooted()?;
                this.user_unlocked_receiver.unregister_receiver_safely(&Context::from(&application))
            })?;
            let callback=Arc::new(ExclusionCallback{owner:Arc::downgrade(&this),source:this.original_source()});
            let exclusion=Exclusion::new(this.display_id,callback,this.context.source_binding())?;
            this.exclusion_listener.set(exclusion.clone()).unwrap_or_else(|_|unreachable!("original exclusion listener"));
            let action=Action::new({
                let exclusion=exclusion.clone();move||exclusion.unregister()
            });this.destroy_actions.add(&action)?;
            let listener:Arc<dyn DisplayInfoChangeListener>=Arc::new(DisplayListener{owner:Arc::downgrade(&this),source:this.original_source()});
            this.display()?.add_change_listener(Some(listener))?;
            this.on_display_info_changed(this.display()?.get_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?,CHANGE_ALL)?;
            this.add_own_destroy(|this|{
                let listener:Arc<dyn DisplayInfoChangeListener>=Arc::new(DisplayListener{owner:this.same.clone(),source:this.original_source()});
                this.display()?.remove_change_listener(&Some(listener))
            })?;
            let cache=SettingsCache::get(&this.context)?;
            if lock(&this.state).one_handed_supported{
                this.register_setting(cache.clone(),"one_handed_mode_enabled",Setting::OneHanded,1)?;
            }else{lock(&this.state).one_handed_enabled=false;}
            this.register_setting(cache.clone(),"swipe_bottom_to_notification_enabled",Setting::SwipeNotification,1)?;
            let uri=secure_uri("user_setup_complete")?;
            lock(&this.state).user_setup_complete=cache.value(&uri,0)?;
            if !lock(&this.state).user_setup_complete{
                this.register_setting_listener(cache.clone(),uri,Setting::SetupComplete,None)?;
            }
            match native_activity_task_manager_root_info_sdk::get_root_task_info(2,0){
                Ok(info)=>lock(&this.state).pip_active=info.is_some(),
                Err(error)if error.remote_exception=>{},Err(error)=>return Err(error.failure),
            }
            let pip=Arc::new(PipListener{owner:this.same.clone()});let identity=Arc::as_ptr(&pip)as usize;
            this.pip_listener.set(Listener::new(pip,identity))
                .unwrap_or_else(|_|unreachable!("original anonymous Pip listener"));
            task_stack_change_listeners::get_instance()?.register_listener(Some(this.pip()?))?;
            this.add_own_destroy(|this|{task_stack_change_listeners::get_instance()?.unregister_listener(Some(this.pip()?))})?;
            drop(cache);
            Ok(())
        })();
        if let Err(error) = result {
            if let Err(cleanup) = this.destroy() {
                native_log_output::warning(native_log_output::MAIN, "RecentsAnimationDeviceState",
                    &format!("Failed to release a partial DeviceState: {cleanup}"));
            }
            return Err(error);
        }
        Ok(this)
    }
    pub fn original_source(&self)->OwnerBackedge{self.source.get().expect("before first listener escape").clone()}
    fn rooted(&self)->Result<Reference>{self.original_source().rooted()}
    fn display(&self)->Result<Arc<DisplayController>>{self.display.get().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn rotation(&self)->Result<Arc<RotationTouchHelper>>{self.rotation.get().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn pip(&self)->Result<&Listener>{self.pip_listener.get().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn add_own_destroy(&self,run:fn(&Self)->Result<()>)->Result<()>{
        let weak=self.same.clone();
        let action=Action::new(move||{
            let owner=required(&weak)?;run(owner.as_ref())
        });
        self.destroy_actions.add(&action)
    }
    fn register_setting(&self,cache:Arc<SettingsCache>,key:&str,kind:Setting,default:i32)->Result<()>{
        self.register_setting_listener(cache,secure_uri(key)?,kind,Some(default))
    }
    fn register_setting_listener(&self,cache:Arc<SettingsCache>,uri:ContentUri,kind:Setting,default:Option<i32>)->Result<()>{
        let callback:Arc<dyn OnChangeListener>=Arc::new(SettingsListener{owner:self.same.clone(),source:self.original_source(),kind});
        cache.register(&uri,callback.clone())?;
        if let Some(default)=default{kind.store(self,cache.value(&uri,default)?);}
        let action=Action::new(move||cache.unregister(&uri,&callback));
        self.destroy_actions.add(&action)
    }
    fn on_display_info_changed(&self,info:Arc<Info>,flags:i32)->Result<()>{
        if flags&(CHANGE_ROTATION|CHANGE_NAVIGATION_MODE)!=0{
            let mode=info.navigation_mode;lock(&self.state).mode=mode;
            let exclusion=self.exclusion_listener.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if mode==NavigationMode::NoButton{exclusion.register()?;}else{exclusion.unregister()?;}
        }
        if flags & CHANGE_NAVIGATION_MODE != 0 {
            if let Some(callback) = self.navigation_mode_changed.get() { callback.run()?; }
        }
        Ok(())
    }
    pub(super) fn set_navigation_mode_callback(&self, callback: Arc<Action>) -> Result<()> {
        self.navigation_mode_changed.set(callback)
            .map_err(|_| crate::boundary("TouchInteractionService navigation callback already bound"))?;
        self.navigation_mode_changed.get().expect("installed callback").run()
    }
    fn on_receive(&self,intent:&Intent)->Result<()>{
        if intent.action.as_deref()==Some("android.intent.action.USER_UNLOCKED"){
            lock(&self.state).user_unlocked=true;
            self.user_unlocked_actions.run_iterator()?;
            self.user_unlocked_actions.clear();
            let application=self.context.rooted()?;
            self.user_unlocked_receiver.unregister_receiver_safely(&Context::from(&application))?;
        }Ok(())
    }
    pub fn is_user_unlocked(&self) -> bool { lock(&self.state).user_unlocked }
    pub fn is_user_setup_complete(&self) -> bool { lock(&self.state).user_setup_complete }
    pub fn is_button_nav_mode(&self) -> bool { lock(&self.state).mode == NavigationMode::ThreeButtons }
    pub(super) fn is_fully_gestural(&self) -> bool {
        lock(&self.state).mode == NavigationMode::NoButton
    }

    pub(super) fn defer_swipe_window_start(&self, x: f32, y: f32) -> Result<bool> {
        const IME_SHOWING: i32 = 1 << 18;
        let ime_owns_navigation = {
            let state = lock(&self.state);
            self.can_ime_render_gestural_nav_buttons
                && state.mode == NavigationMode::NoButton && state.system_ui_flags & IME_SHOWING != 0
        };
        if ime_owns_navigation { return Ok(true); }
        self.deferred_gesture_region.contains(x as i32, y as i32)
    }

    pub(super) fn display_id(&self) -> Result<i32> { Ok(self.rotation()?.display_id()) }
    pub(super) fn update_gesture_touch_regions(&self) -> Result<()> {
        self.rotation()?.update_gesture_touch_regions()
    }

    pub(super) fn on_swipe_started(&self) -> Result<()> {
        self.rotation()?.on_start_gesture()
    }
    pub(super) fn finish_swipe_rotation(&self, target: super::touch_interaction_service::EndTarget)
        -> Result<()> {
        use super::touch_interaction_service::EndTarget;
        let rotation = self.rotation()?;
        if matches!(target, EndTarget::LastTask) { return rotation.on_start_gesture(); }
        let activity = crate::launcher::Launcher::created_activity()?;
        match (target, activity.as_ref()) {
            (EndTarget::Recents, Some(activity)) => rotation.on_swipe_into_overview(activity),
            (EndTarget::Home, Some(activity)) => rotation.on_swipe_to_home(activity),
            _ => Ok(()),
        }
    }
    pub(super) fn begin_swipe(&self, event: BorrowedMotionEvent<'_>) -> Result<Option<NavBarPosition>> {
        const NAV_BAR_HIDDEN: i32 = 1 << 1;
        const OVERVIEW_DISABLED: i32 = 1 << 7;
        const HOME_DISABLED: i32 = 1 << 8;
        const ALLOW_HIDDEN_BAR_GESTURE: i32 = 1 << 17;
        let flags = self.system_ui_state_flags();
        let rotation = self.rotation()?;
        let can_start_with_bar = flags & NAV_BAR_HIDDEN == 0
            || flags & ALLOW_HIDDEN_BAR_GESTURE != 0 || rotation.task_list_frozen();
        let both_disabled = HOME_DISABLED | OVERVIEW_DISABLED;
        if !can_start_with_bar || self.swipe_interrupted() || flags & both_disabled == both_disabled {
            return Ok(None);
        }
        let mode = lock(&self.state).mode;
        Ok(rotation.begin_swipe(event)?.map(|rotation| NavBarPosition::for_rotation(mode, rotation)))
    }
    pub(super) fn transform_swipe(&self, event: BorrowedMotionEvent<'_>) -> Result<()> {
        self.rotation()?.transform_swipe(event)
    }
    pub(super) fn active_swipe_contains(&self, x: f32, y: f32) -> Result<bool> {
        self.rotation()?.active_region_contains(x, y)
    }
    pub(super) fn end_swipe(&self) -> Result<()> {
        self.rotation()?.end_swipe()
    }
    pub(super) fn swipe_interrupted(&self) -> bool {
        const SCREEN_PINNING: i32 = 1;
        const NOTIFICATION_PANEL_EXPANDED: i32 = 1 << 2;
        const BOUNCER_SHOWING: i32 = 1 << 3;
        const KEYGUARD_SHOWING: i32 = 1 << 6;
        const KEYGUARD_OCCLUDED: i32 = 1 << 9;
        const QUICK_SETTINGS_EXPANDED: i32 = 1 << 11;
        const ONE_HANDED_ACTIVE: i32 = 1 << 16;
        const MAGNIFICATION_OVERLAP: i32 = 1 << 19;
        const DEVICE_DREAMING: i32 = 1 << 27;
        const AWAKE: i32 = 1 << 28;
        let state = lock(&self.state);
        let blocked = SCREEN_PINNING | NOTIFICATION_PANEL_EXPANDED | BOUNCER_SHOWING | KEYGUARD_SHOWING
            | KEYGUARD_OCCLUDED | QUICK_SETTINGS_EXPANDED | ONE_HANDED_ACTIVE | MAGNIFICATION_OVERLAP | DEVICE_DREAMING;
        !state.user_unlocked || state.system_ui_flags & blocked != 0 || state.system_ui_flags & AWAKE == 0
    }
    pub(super) fn overview_disabled(&self) -> bool { self.system_ui_state_flags() & (1 << 7) != 0 }
    pub fn is_screen_pinning_active(&self) -> bool { lock(&self.state).system_ui_flags & 1 != 0 }
    pub fn system_ui_state_flags(&self) -> i32 { lock(&self.state).system_ui_flags }
    pub fn set_system_ui_flags(&self, flags: i32) -> i32 {
        std::mem::replace(&mut lock(&self.state).system_ui_flags, flags)
    }
    pub fn set_deferred_gesture_region(&self, region: Option<&Region>) -> Result<()> {
        self.deferred_gesture_region.op(region, Some(native_graphics_region_sdk::Op::Replace))?;
        Ok(())
    }
    pub fn set_assistant_available(&self, available: bool) {
        lock(&self.state).assistant_available = available;
    }
    pub fn assistant_visibility(&self) -> f32 { lock(&self.state).assistant_visibility }
    pub fn set_assistant_visibility(&self, visibility: f32) {
        lock(&self.state).assistant_visibility = visibility;
    }
    pub fn run_on_user_unlocked(&self, action: &Arc<Action>) -> Result<()> {
        if self.is_user_unlocked() { action.run() } else { self.user_unlocked_actions.add(action) }
    }
    pub fn remove_unlock_action(&self, action: &Arc<Action>) -> Result<()> {
        self.user_unlocked_actions.remove(action);
        Ok(())
    }
    pub fn on_one_handed_mode_changed(&self, height: i32) -> Result<()> {
        self.rotation()?.set_gestural_height(height)
    }
    pub fn is_home_disabled(&self)->bool{lock(&self.state).system_ui_flags&(1<<8)!=0}
    pub fn destroy(&self)->Result<()>{
        self.destroy_actions.run_iterator()}
}
struct DisplayListener{owner:Weak<RecentsAnimationDeviceState>,source:OwnerBackedge}
impl DisplayInfoChangeListener for DisplayListener{
    fn original_identity(&self)->Option<u64>{Some(self.source.allocation_identity()as u64)}
    fn on_display_info_changed(&self,_context:&Context,info:Arc<Info>,flags:i32)->Result<()>{required(&self.owner)?.on_display_info_changed(info,flags)}
}
#[derive(Clone,Copy)]
enum Setting{OneHanded,SwipeNotification,SetupComplete}
impl Setting{fn store(self,owner:&RecentsAnimationDeviceState,value:bool){let mut state=lock(&owner.state);match self{
    Self::OneHanded=>state.one_handed_enabled=value,Self::SwipeNotification=>state.swipe_to_notification_enabled=value,
    Self::SetupComplete=>state.user_setup_complete=value,
}}}
struct SettingsListener{owner:Weak<RecentsAnimationDeviceState>,source:OwnerBackedge,kind:Setting}
impl OnChangeListener for SettingsListener{
    fn on_settings_changed(&self,value:bool)->Result<()>{let owner=required(&self.owner)?;self.kind.store(owner.as_ref(),value);Ok(())}
}
struct PipListener{owner:Weak<RecentsAnimationDeviceState>}
impl TaskStackChangeListener for PipListener{
    fn on_activity_pinned(&self, _main: &MainDispatch, _package:Option<&[u16]>,_user:i32,_task:i32,_stack:i32)->Result<()>{
        lock(&required(&self.owner)?.state).pip_active=true;Ok(())
    }
    fn on_activity_unpinned(&self, _main: &MainDispatch)->Result<()>{lock(&required(&self.owner)?.state).pip_active=false;Ok(())}
}
struct ExclusionCallback{owner:Weak<RecentsAnimationDeviceState>,source:OwnerBackedge}
impl crate::systemui::shared::system::system_gesture_exclusion_listener_compat::OnExclusionChanged for ExclusionCallback{
    fn on_exclusion_changed(&self,region:Option<&Region>)->Result<()>{
        let region=match region{Some(region)=>region.clone(),None=>Region::new()?};
        let owner=required(&self.owner)?;let old=lock(&owner.exclusion_region).replace(region);drop(old);Ok(())
    }
}
fn secure_uri(key:&str)->Result<ContentUri>{ContentUri::from_uri(&native_settings_app_sdk::secure_uri_for(key))
    .map_err(native_context_sdk::Error::into_callback_failure)}
fn required(owner:&Weak<RecentsAnimationDeviceState>)->Result<Arc<RecentsAnimationDeviceState>>{
    owner.upgrade().ok_or_else(||crate::boundary("original DeviceState listener lost its same enclosing owner"))
}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
