// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original QuickstepTransitionManager cold setup, actual remote registrations
//! and explicit onActivityDestroyed. No task launch/animation is fabricated.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path="quickstep_transition_manager/starting_window_listener.rs"]mod starting_window_listener;
#[path="quickstep_transition_manager/wallpaper_factory.rs"]pub(crate) mod wallpaper_factory;
#[path = "quickstep_transition_manager/app_launch.rs"]
pub(crate) mod app_launch;
pub(crate) use app_launch::LaunchCompleted;
pub(crate) use starting_window_listener::StartingWindowListener;
use wallpaper_factory::WallpaperFactory;
use crate::{launcher::Launcher,device_profile::DeviceProfile,
    quickstep::{transition_activity::TransitionActivity,
        launcher_back_animation_controller::LauncherBackAnimationController,
        system_ui_proxy::SystemUiProxy},config::feature_flags::FeatureFlags};
use native_handler_runtime::{CallbackFailure,Handler,Looper};
use native_view_client::{OwnerBackedge,ViewMember};
use std::{rc::Rc,sync::{Arc,Mutex,Weak}};
type Result<T>=std::result::Result<T,CallbackFailure>;
const PERMISSION:&str="android.permission.CONTROL_REMOTE_APP_TRANSITION";
const MAX_NUM_TASKS: i32 = 5;
pub struct ClassStatics{starting_surface:once_cell::sync::OnceCell<Result<bool>>}
impl ClassStatics{
    pub fn new()->Self{Self{starting_surface:once_cell::sync::OnceCell::new()}}
    fn initialize(&self)->Result<bool>{self.starting_surface.get_or_init(||
        native_system_properties_read_sdk::get_boolean("persist.debug.shell_starting_surface",true)).clone()}
}
struct Fields{
    drag_layer:Option<ViewMember<crate::dragndrop::drag_layer::DragLayer>>,handler:Option<Handler>,profile:Option<Arc<DeviceProfile>>,
    back:Option<Arc<LauncherBackAnimationController>>,
    closing_window_trans_y:f32,max_shadow_radius:f32,
    task_start_params: Option<std::collections::VecDeque<(i32, starting_window_listener::TaskStartParams)>>,
    opening_x:Option<native_interpolator_client::Interpolator>,
    opening:Option<native_interpolator_client::Interpolator>,
    wallpaper_runner:Option<Arc<WallpaperFactory>>,app_launch_runner:Option<Arc<app_launch::AppLaunchAnimationRunner>>,
    keyguard_runner:Option<Arc<WallpaperFactory>>,wallpaper_transition_runner:Option<Arc<WallpaperFactory>>,
    launcher_transition:Option<native_remote_transition_client::RemoteTransition>,
}
/// Binder's onTaskLaunching shares THIS original cache/manager allocation.
/// Its resident fields contain no Rc/Cell/RefCell or unguarded MAIN payload.
pub struct QuickstepTransitionManager{
    activity:TransitionActivity,same:Weak<Self>,
    owner:once_cell::sync::OnceCell<OwnerBackedge>,
    starting:once_cell::sync::OnceCell<Arc<StartingWindowListener>>,
    force_invisible:once_cell::sync::OnceCell<Arc<ForceInvisibleListener>>,
    starting_surface_enabled:bool,fields:Mutex<Fields>,
}
struct ForceInvisibleListener{owner:Weak<QuickstepTransitionManager>}
impl QuickstepTransitionManager{
    pub unsafe fn new(launcher:&Rc<Launcher>)->Result<Arc<Self>>{
        let starting_surface_enabled=crate::image::class_fields()?.quickstep_transition_fields.initialize()?;
        let activity=TransitionActivity::new(launcher)?;
        let this=Arc::new_cyclic(|same|Self{activity,same:same.clone(),
            owner:once_cell::sync::OnceCell::new(),starting:once_cell::sync::OnceCell::new(),
            force_invisible:once_cell::sync::OnceCell::new(),starting_surface_enabled,fields:Mutex::new(Fields{
                drag_layer:None,handler:None,profile:None,back:None,closing_window_trans_y:0.0,max_shadow_radius:0.0,
                task_start_params:None,opening_x:None,opening:None,wallpaper_runner:None,app_launch_runner:None,
                keyguard_runner:None,wallpaper_transition_runner:None,launcher_transition:None})});
        this.owner.set(OwnerBackedge::new(&this.same)).unwrap_or_else(|_|unreachable!("same QTM owner"));
        // Original field initializers precede constructor body getters.
        this.starting.set(unsafe { StartingWindowListener::new(&this) }?).unwrap_or_else(|_|unreachable!("same final starting listener"));
        this.force_invisible.set(Arc::new(ForceInvisibleListener{owner:this.same.clone()}))
            .unwrap_or_else(|_|unreachable!("same final force-invisible listener"));
        let context=launcher.base.constructor_context()?;
        let actual=crate::views::activity_context::lookup_launcher(Some(&context),&Rc::downgrade(launcher))?;
        let drag=actual.drag_layer()?;
        this.publish_drag_layer(drag)?;
        // A fresh original Handler on Looper.getMainLooper, not MAIN_EXECUTOR's
        // Handler and not incidental initialization of UI_HELPER/MODEL threads.
        let handler=Handler::new_on_queue(Looper::main_queue().as_ref())?;
        lock(&this.fields).handler=Some(handler);
        lock(&this.fields).profile=Some(actual.device_profile()?);
        let back=unsafe { LauncherBackAnimationController::new(&actual,&this) }?;
        lock(&this.fields).back=Some(back);
        let resources=actual.resources()?;
        lock(&this.fields).closing_window_trans_y=resources.dimension(crate::r::CLOSING_WINDOW_TRANS_Y)
            .map_err(|cause|cause.into_callback_failure())? as f32;
        lock(&this.fields).max_shadow_radius=resources.dimension(crate::r::MAX_SHADOW_RADIUS)
            .map_err(|cause|cause.into_callback_failure())? as f32;
        actual.add_on_device_profile_change_listener(&crate::views::activity_context::DeviceProfileListener::for_transition_manager(&this))?;
        if unsafe { this.supports_splash_screen() }?{
            let params=std::collections::VecDeque::new();
            lock(&this.fields).task_start_params=Some(params);
            this.starting()?.set_transition_manager(Some(&this));
            SystemUiProxy::get_for_launcher(&actual)?.set_starting_window_listener(Some(this.starting()?))?;
        }
        let opening_x=actual.base.load_interpolator(crate::r::INTERPOLATOR_APP_OPEN_X)?;
        lock(&this.fields).opening_x=opening_x;
        let opening=actual.base.load_interpolator(crate::r::INTERPOLATOR_THREE_POINT_FAST_OUT_EXTRA_SLOW_IN)?;
        lock(&this.fields).opening=opening;
        Ok(this)
    }
    fn starting(&self)->Result<&Arc<StartingWindowListener>>{self.starting.get().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn own(&self)->Result<&OwnerBackedge>{self.owner.get().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub fn original_activity_source(&self)->&native_activity_client::ActivitySource{self.activity.source()}
    pub(crate) fn owner_backedge(&self)->Result<&OwnerBackedge>{self.own()}
    
    pub(crate) fn actual_activity(&self)->&TransitionActivity{&self.activity}
    fn publish_drag_layer(&self,drag:ViewMember<crate::dragndrop::drag_layer::DragLayer>)->Result<()>{
        let old=lock(&self.fields).drag_layer.replace(drag);drop(old);Ok(())
    }
    pub fn on_device_profile_changed(&self,profile:&Arc<DeviceProfile>)->Result<()>{
        let old=lock(&self.fields).profile.replace(profile.clone());drop(old);Ok(())
    }
    pub unsafe fn has_control_remote_app_transition_permission(&self)->Result<bool>{
        unsafe { self.activity.with_main(|launcher|launcher.base.check_self_permission(Some(PERMISSION)).map(|value|value==0)) }
    }
    unsafe fn supports_splash_screen(&self)->Result<bool>{Ok(unsafe { self.has_control_remote_app_transition_permission() }?
        &&crate::utilities::Utilities::get()?.atleast_s&&self.starting_surface_enabled)}
    unsafe fn separate_recents(&self)->Result<bool>{unsafe { self.activity.with_main(|launcher|
        FeatureFlags::separate_recents_activity(launcher.application_context())) }}
    fn handler(&self)->Result<Handler>{lock(&self.fields).handler.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn same(&self)->Result<Arc<Self>>{self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub unsafe fn register_remote_animations(&self)->Result<()>{
        if unsafe { self.separate_recents() }?{return Ok(());}
        if unsafe { self.has_control_remote_app_transition_permission() }?{
            let definition=native_remote_animation_client::RemoteAnimationDefinition::new()?;
            let factory=WallpaperFactory::new(&self.same()?,false)?;
            let old=lock(&self.fields).wallpaper_runner.replace(factory.clone());drop(old);
            let runner=unsafe { crate::launcher_animation_runner::LauncherAnimationRunner::new(self.handler()?,&factory,false) }?;
            let adapter=native_remote_animation_client::RemoteAnimationAdapter::new_logical(runner.binder(),250,0)?;
            definition.add_remote_animation_for_activity_type(13,1,Some(&adapter))?;
            let keyguard=unsafe { self.activity.with_main(|launcher|FeatureFlags::keyguard_animation(launcher.application_context())) }?;
            if keyguard{
                let factory=WallpaperFactory::new(&self.same()?,true)?;
                let old=lock(&self.fields).keyguard_runner.replace(factory.clone());drop(old);
                let runner=unsafe { crate::launcher_animation_runner::LauncherAnimationRunner::new(self.handler()?,&factory,true) }?;
                let adapter=native_remote_animation_client::RemoteAnimationAdapter::new_logical(runner.binder(),250,0)?;
                definition.add_remote_animation(21,Some(&adapter))?;
            }
            unsafe { self.activity.with_main(|launcher|launcher.base.register_remote_animations(Some(&definition))) }?;
        }Ok(())
    }
    pub unsafe fn register_remote_transitions(&self)->Result<()>{
        if shell_enabled()?{unsafe { self.activity.with_main(|launcher|SystemUiProxy::get_for_launcher(&launcher.same_instance()?)?.share_transaction_queue()) }?;}
        if unsafe { self.separate_recents() }?{return Ok(());}
        if unsafe { self.has_control_remote_app_transition_permission() }?{
            let factory=WallpaperFactory::new(&self.same()?,false)?;
            let old=lock(&self.fields).wallpaper_transition_runner.replace(factory.clone());drop(old);
            let runner=unsafe { crate::launcher_animation_runner::LauncherAnimationRunner::new(self.handler()?,&factory,false) }?;
            let remote=runner.to_remote_transition()?;
            let thread=unsafe { self.activity.with_main(|launcher|launcher.base.i_application_thread()) }?;
            let transition=native_remote_transition_client::RemoteTransition::new_logical(Some(&remote),Some(&thread),Some(&"QuickstepLaunchHome".to_utf16_vec()))?;
            let old=lock(&self.fields).launcher_transition.replace(transition.clone());drop(old);
            let filter=native_remote_transition_client::TransitionFilter::new()?;
            filter.set_not_flags(1<<8)?;
            let [first,second]=filter.set_requirements_with::<2>(|_|native_remote_transition_client::Requirement::new())?;
            first.set_activity_type(2)?;
            let component=unsafe { self.activity.with_main(|launcher|launcher.base.component_name()) }?;
            first.set_top_activity(component.as_ref())?;
            first.set_modes(Some(&[1,3]))?;first.set_order(1)?;
            second.set_activity_type(1)?;second.set_modes(Some(&[2,4]))?;
            unsafe { self.activity.with_main(|launcher|SystemUiProxy::get_for_launcher(&launcher.same_instance()?)?.register_remote_transition(&transition,&filter)) }?;
        }
        let back=lock(&self.fields).back.clone();
        if let Some(back)=back{unsafe { back.register_back_callbacks(&self.handler()?) }?;}Ok(())
    }
    pub unsafe fn on_activity_destroyed(&self)->Result<()>{
        self.cancel_app_launch()?;
        unsafe { self.unregister_remote_animations() }?;
        unsafe { self.unregister_remote_transitions() }?;
        self.starting()?.set_transition_manager(None);
        unsafe { self.activity.with_main(|launcher|SystemUiProxy::get_for_launcher(&launcher.same_instance()?)?.set_starting_window_listener(None)) }
    }
    unsafe fn unregister_remote_animations(&self)->Result<()>{
        if unsafe { self.separate_recents() }?{return Ok(());}
        if unsafe { self.has_control_remote_app_transition_permission() }?{
            unsafe { self.activity.with_main(|launcher|launcher.base.unregister_remote_animations()) }?;
            let retired={let mut fields=lock(&self.fields);(fields.wallpaper_runner.take(),fields.app_launch_runner.take(),fields.keyguard_runner.take())};drop(retired);
        }Ok(())
    }
    unsafe fn unregister_remote_transitions(&self)->Result<()>{
        if shell_enabled()?{unsafe { self.activity.with_main(|launcher|SystemUiProxy::get_for_launcher(&launcher.same_instance()?)?.unshare_transaction_queue()) }?;}
        if unsafe { self.separate_recents() }?{return Ok(());}
        if unsafe { self.has_control_remote_app_transition_permission() }?{
            let Some(transition)=lock(&self.fields).launcher_transition.clone()else{return Ok(());};
            unsafe { self.activity.with_main(|launcher|SystemUiProxy::get_for_launcher(&launcher.same_instance()?)?.unregister_remote_transition(&transition)) }?;
            let retired={let mut fields=lock(&self.fields);(fields.launcher_transition.take(),fields.wallpaper_transition_runner.take())};drop(retired);
        }
        let back=lock(&self.fields).back.clone();
        if let Some(back)=back{unsafe { back.unregister_back_callbacks() }?;let retired=lock(&self.fields).back.take();drop(retired);}Ok(())
    }
}
fn shell_enabled()->Result<bool>{crate::image::class_fields()?.task_animation_manager_fields.shell_transitions_enabled()}
fn lock<T>(value:&Mutex<T>)->std::sync::MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
