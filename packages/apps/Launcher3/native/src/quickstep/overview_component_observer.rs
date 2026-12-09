// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original OverviewComponentObserver cold PM queries and receiver lifecycle.
//! The real home/default/feature choices remain unknown until those providers
//! answer. No guessed Launcher target or empty observer substitutes for them.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{recents_animation_device_state::RecentsAnimationDeviceState,
    launcher_activity_interface::LauncherActivityInterface,fallback_activity_interface::FallbackActivityInterface};
use crate::util::simple_broadcast_receiver::SimpleBroadcastReceiver;
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_component_name_sdk::ComponentName;
use native_context_sdk::{Context,Intent as BroadcastIntent};
use native_handler_runtime::CallbackFailure;
use native_intent_sdk::Intent;
use native_view_client::OwnerBackedge;
use once_cell::sync::OnceCell;
use std::{collections::HashMap,sync::{Arc,Mutex,MutexGuard}};
type Result<T>=std::result::Result<T,CallbackFailure>;
#[derive(Clone)]
enum ActivityInterface{Launcher(Arc<LauncherActivityInterface>),Fallback(Arc<FallbackActivityInterface>)}
impl ActivityInterface{
    unsafe fn assistant_visibility_changed(&self,visibility:f32)->Result<()>{match self{
        Self::Launcher(interface)=>unsafe { interface.on_assistant_visibility_changed(visibility) },
        Self::Fallback(interface)=>interface.on_assistant_visibility_changed(visibility),
    }}
}
struct Targets{
    home_disabled:bool,is_default_home:bool,home_and_overview_same:bool,
    registered_home_package:Option<Vec<u16>>,activity_interface:Option<ActivityInterface>,overview_intent:Option<Intent>,
}
pub struct OverviewComponentObserver{
    preferred_home_receiver:SimpleBroadcastReceiver,other_home_receiver:SimpleBroadcastReceiver,
    context:InwardApplicationContext,device_state:Arc<RecentsAnimationDeviceState>,
    current_home_intent:OnceCell<Intent>,my_home_intent:OnceCell<Intent>,fallback_intent:OnceCell<Intent>,
    config_changes:Mutex<HashMap<i32,i32>>,setup_wizard_package:OnceCell<Vec<u16>>,
    overview_change_listener:Arc<dyn Fn(bool)->Result<()>+Send+Sync>,targets:Mutex<Targets>,
    source:OnceCell<OwnerBackedge>,
}
impl OverviewComponentObserver{
    pub fn new(context:InwardApplicationContext,device_state:Arc<RecentsAnimationDeviceState>)->Result<Arc<Self>>{
        let this=Arc::new_cyclic(|same|Self{
            preferred_home_receiver:SimpleBroadcastReceiver::new_with_outward_reference(same.clone(),Self::on_intent,
                context.source_binding(),Self::rooted),
            other_home_receiver:SimpleBroadcastReceiver::new_with_outward_reference(same.clone(),Self::on_intent,
                context.source_binding(),Self::rooted),context:context.clone(),device_state,
            current_home_intent:OnceCell::new(),my_home_intent:OnceCell::new(),fallback_intent:OnceCell::new(),config_changes:Mutex::new(HashMap::new()),
            setup_wizard_package:OnceCell::new(),overview_change_listener:Arc::new(|_|Ok(())),
            targets:Mutex::new(Targets{home_disabled:false,is_default_home:false,home_and_overview_same:false,
                registered_home_package:None,activity_interface:None,overview_intent:None}),source:OnceCell::new()});
        lock(&this.config_changes).try_reserve(2).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        this.source.set(OwnerBackedge::new(&Arc::downgrade(&this)))
            .unwrap_or_else(|_|unreachable!("one original OverviewComponentObserver"));
        this.preferred_home_receiver.bind_source(context.source_binding())?;
        this.other_home_receiver.bind_source(context.source_binding())?;
        let result=(||{
            this.current_home_intent.set(create_home_intent()?).unwrap_or_else(|_|unreachable!("original currentHomeIntent"));
            let my_home=Intent::copy_from(Some(this.current()?))?;
            let application=context.rooted()?;let ctx=Context::from(&application);
            my_home.set_package(Some(&ctx.package_name().to_utf16_vec()))?;
            this.my_home_intent.set(my_home).unwrap_or_else(|_|unreachable!("original myHomeIntent"));
            let manager=ctx.package_manager().map_err(native_context_sdk::Error::into_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let activity=manager.resolve_activity_info(Some(this.my_home()?),0)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let component=ComponentName::new(Some(&ctx.package_name().to_utf16_vec()),Some(&activity.name()?))?;
            this.my_home()?.set_component(Some(&component))?;
            let key=component.hash_code()?;
            let changes=activity.config_changes()?;
            lock(&this.config_changes).insert(key,changes);
            let resources=ctx.context_resources().map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            this.setup_wizard_package.set(resources.text(crate::r::SETUP_WIZARD_PKG)
                .map_err(|error|error.into_callback_failure())?)
                .unwrap_or_else(|_|unreachable!("original final setup wizard package"));
            let fallback=ComponentName::new_context_class(Some(&"com.android.quickstep.RecentsActivity".to_utf16_vec()),
                ||Ok(Some(ctx.package_name().to_utf16_vec())))?;
            let fallback_intent=Intent::new_action(Some(&"android.intent.action.MAIN".to_utf16_vec()))?;
            fallback_intent.add_category(Some(&"android.intent.category.DEFAULT".to_utf16_vec()))?;
            fallback_intent.set_component(Some(&fallback))?;fallback_intent.set_flags(0x1000_0000)?;
            this.fallback_intent.set(fallback_intent).unwrap_or_else(|_|unreachable!("original fallback intent"));
            match manager.activity_info(Some(&fallback),0){
                Ok(info)=>{
                    let key=fallback.hash_code()?;
                    let changes=info.config_changes()?;
                    lock(&this.config_changes).insert(key,changes);
                },
                Err(error)if native_throwable_sdk::has_catch_membership(&error,native_throwable_sdk::CatchMembership::NameNotFound)=>{},
                Err(error)=>return Err(error),
            }
            this.preferred_home_receiver.register(&ctx,&["android.intent.action.ACTION_PREFERRED_ACTIVITY_CHANGED"])?;
            this.update_overview_targets()
        })();result?;Ok(this)
    }
    fn rooted(&self)->Result<Reference>{self.source.get().expect("source before receiver registration").rooted()}
    fn current(&self)->Result<&Intent>{self.current_home_intent.get().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn my_home(&self)->Result<&Intent>{self.my_home_intent.get().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn fallback(&self)->Result<&Intent>{self.fallback_intent.get().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn on_intent(&self,_intent:&BroadcastIntent)->Result<()>{self.update_overview_targets()}
    fn update_overview_targets(&self)->Result<()>{unsafe{
        let mut candidates = Vec::new();
        let mut default_home =
            crate::systemui::shared::system::package_manager_wrapper::get_home_activities(&mut candidates)?;
        if let Some(home)=&default_home{
            if home.package_name()?==*self.setup_wizard_package.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?{
                default_home=None;
            }
        }
        let disabled=self.device_state.is_home_disabled();
        lock(&self.targets).home_disabled=disabled;
        let my_component=self.my_home()?.get_component()?;
        let is_default=match(&my_component,&default_home){(None,None)=>true,(Some(a),Some(b))=>a.equals(Some(b))?,_=>false};
        lock(&self.targets).is_default_home=is_default;
        let previous=lock(&self.targets).activity_interface.clone();
        if let Some(previous)=previous{previous.assistant_visibility_changed(0.0)?;}
        if crate::config::feature_flags::FeatureFlags::separate_recents_activity(&self.context)?{
            lock(&self.targets).is_default_home=false;
            if default_home.is_none(){default_home=my_component.clone();}
        }
        let is_default=lock(&self.targets).is_default_home;
        native_log_output::info_record(native_log_output::MAIN,"OverviewComponentObserver",&format!(
            "updateOverviewTargets: mIsHomeDisabled={}, isDefaultHomeNull={}, mIsDefaultHome={}",disabled,default_home.is_none(),is_default));
        if !disabled&&(default_home.is_none()||is_default){
            let interface=crate::image::class_fields()?.launcher_activity_interface_fields.instance();
            lock(&self.targets).activity_interface=Some(ActivityInterface::Launcher(interface));
            lock(&self.targets).home_and_overview_same=true;
            lock(&self.targets).overview_intent=Some(self.my_home()?.clone());
            self.current()?.set_component(my_component.as_ref())?;
            self.unregister_other_home_receiver()?;
        }else{
            let interface=crate::image::class_fields()?.fallback_activity_interface_fields.instance()?;
            lock(&self.targets).activity_interface=Some(ActivityInterface::Fallback(interface));
            lock(&self.targets).home_and_overview_same=false;
            lock(&self.targets).overview_intent=Some(self.fallback()?.clone());
            self.current()?.set_component(default_home.as_ref())?;
            match default_home{
                None=>self.unregister_other_home_receiver()?,
                Some(home)=>{
                    let package=home.package_name()?;
                    let previous=lock(&self.targets).registered_home_package.clone();
                    if previous.as_ref()!=Some(&package){
                        self.unregister_other_home_receiver()?;
                        lock(&self.targets).registered_home_package=Some(package.clone());
                        let application=self.context.rooted()?;let ctx=Context::from(&application);
                        let package=String::from_utf16(&package).map_err(CallbackFailure::new)?;
                        self.other_home_receiver.register_pkg_actions(&ctx,Some(&package),&[
                            "android.intent.action.PACKAGE_ADDED","android.intent.action.PACKAGE_CHANGED","android.intent.action.PACKAGE_REMOVED"])?;
                    }
                }
            }
        }
        let same=lock(&self.targets).home_and_overview_same;
        (self.overview_change_listener)(same)
    }}
    fn unregister_other_home_receiver(&self)->Result<()>{
        if lock(&self.targets).registered_home_package.is_some(){
            let application=self.context.rooted()?;
            self.other_home_receiver.unregister_receiver(&Context::from(&application))?;
            let old=lock(&self.targets).registered_home_package.take();drop(old);
        }Ok(())
    }
    pub fn can_handle_config_changes(&self, component: Option<&ComponentName>, changes: u32)
        -> Result<bool> {
        const ORIENTATION_AND_SCREEN_SIZE: u32 = 0x0080 | 0x0400;
        if changes & ORIENTATION_AND_SCREEN_SIZE == ORIENTATION_AND_SCREEN_SIZE {
            return Ok(true);
        }
        let component = component.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let key = component.hash_code()?;
        let mask = lock(&self.config_changes).get(&key).copied().unwrap_or(0) as u32;
        Ok(mask != 0 && (!mask & changes) == 0)
    }

    pub fn is_home_and_overview_same(&self) -> bool { lock(&self.targets).home_and_overview_same }

    pub(super) fn overview_intent(&self) -> Result<Intent> {
        let original = lock(&self.targets).overview_intent.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Intent::copy_from(Some(&original))
    }

    pub(super) fn overview_intent_for_preload(&self) -> Result<Intent> {
        let targets = lock(&self.targets);
        let intent = if targets.is_default_home { self.my_home()? }
            else { targets.overview_intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)? };
        let intent = intent.clone();
        drop(targets);
        Intent::copy_from(Some(&intent))
    }

    pub fn on_system_ui_state_changed(&self) -> Result<()> {
        if lock(&self.targets).home_disabled != self.device_state.is_home_disabled() {
            self.update_overview_targets()?;
        }
        Ok(())
    }

    pub fn on_assistant_visibility_changed(&self, visibility: f32) -> Result<()> {
        let interface = lock(&self.targets).activity_interface.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { interface.assistant_visibility_changed(visibility) }
    }

    pub fn device_state(&self)->&Arc<RecentsAnimationDeviceState>{&self.device_state}
    pub fn on_destroy(&self)->Result<()>{
        (||{let application=self.context.rooted()?;
            self.preferred_home_receiver.unregister_receiver(&Context::from(&application))?;
            self.unregister_other_home_receiver()
        })()
    }
}
fn create_home_intent()->Result<Intent>{
    let intent=Intent::new_action(Some(&"android.intent.action.MAIN".to_utf16_vec()))?;
    intent.add_category(Some(&"android.intent.category.HOME".to_utf16_vec()))?;
    intent.set_flags(0x1000_0000)?;Ok(intent)
}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
