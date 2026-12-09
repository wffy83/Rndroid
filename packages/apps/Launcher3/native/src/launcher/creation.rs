// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher onCreate's selected construction prefix. The lifecycle
//! entry must continue through actual setupViews/Holder/bind/Tracker before it
//! is complete; creating these fields does not publish a ready Home.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Launcher,LauncherCallbacks};
use crate::{logging::startup_latency_logger::{LatencyType,Event,StartupLatencyLogger},
    states::rotation_helper::RotationHelper};
use native_application_client::ApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::{rc::Rc,sync::atomic::Ordering};

impl Launcher{
    /// Original BaseActivity.fromContext recursion, validated against the
    /// actual constructor-issued same Activity allocation, not a Weak guess.
    pub(crate) fn from_constructor_context(context:Option<&native_view_client::ConstructorContext>,
        expected:&std::rc::Weak<Self>)->Result<Rc<Self>,CallbackFailure>{
        if let Some(context)=context{
            let class=context.declaring_class()?;
            if class.name=="com.android.launcher3.Launcher".to_utf16_vec()
                ||class.name=="com.android.launcher3.uioverrides.QuickstepLauncher".to_utf16_vec(){
                let component=class.component.ok_or_else(||crate::boundary("Launcher Context declaration lost its original component source"))?;
                let activity=expected.upgrade().ok_or_else(||crate::boundary("Constructor lost its original Launcher"))?;
                if component.allocation_identity()!=activity.activity_source()?.allocation_identity(){
                    return Err(crate::boundary("Constructor resolved a different original Launcher allocation"));}
                return Ok(activity);
            }
            if class.is_wrapper{return Self::from_constructor_context(context.base_context()?.as_ref(),expected);}
        }
        Err(native_throwable_sdk::illegal_argument_message(Some(&"Cannot find BaseActivity in parent tree".to_utf16_vec())))
    }
    /// The original logger/trace prefix occurs BEFORE super.onCreate. Cached
    /// LockedUserState does not re-evaluate Context.getApplicationContext.
    pub(crate) fn begin_launcher_creation(&self)->Result<(),CallbackFailure>{
        let latency=if self.class_statics.is_new_process.load(Ordering::Relaxed){
            let locked=match self.class_statics.locked_user_state_no_create(){
                Some(value)=>value,
                None=>{
                    let incoming=self.base.constructor_context()?;
                    let issued=incoming.application_context()?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let issuer=self.class_statics.application_source_binding()?;
                    let application=ApplicationContext::from(issued).into_inward(&issuer)?;
                    // Only inward same-Application/code metadata is stored; the
                    // actual original getApplicationContext result above is used.
                    if self.application.get().is_none(){
                        self.application.set(application.clone()).unwrap_or_else(|_|unreachable!("same MAIN initialization"));
                        
                    }
                    self.class_statics.locked_user_state(&application)?
                },
            };
            if locked.is_user_unlocked_at_launcher_startup{LatencyType::Cold}else{LatencyType::ColdDeviceRebooting}
        }else{LatencyType::Warm};
        let logger=Rc::new(StartupLatencyLogger::new(latency));
        let old=self.startup_logger.replace(Some(logger));drop(old);
        self.class_statics.is_new_process.store(false,Ordering::Relaxed);
        self.startup_latency_logger()?.log_start(Event::TotalDuration).log_start(Event::ActivityOnCreate);
        if crate::utilities::Utilities::get()?.atleast_s{
            native_trace_client::async_trace_begin(1<<12,Some("DisplayWorkspaceFirstFrame"),0);
            native_trace_client::async_trace_begin(1<<12,Some("DisplayAllApps"),1);
        }
        crate::util::trace_helper::begin_section("Launcher.onCreate",crate::util::trace_helper::FLAG_UI_EVENT);
        // The selected src_build_config declares both DEBUG_STRICT_MODE and
        // IS_DEBUG_DEVICE false; their Java branches (including flag reads)
        // are absent, not a runtime assumption about an eng/userdebug build.
        Ok(())
    }
    /// Launcher.java AppState/model -> RotationHelper -> profile/IDP listener
    /// -> same SharedPreferences and IconCache, after inherited onCreate.
    pub(crate) unsafe fn create_launcher_model_fields(&self)->Result<(),CallbackFailure>{
        let app=self.class_statics.launcher_app_state(self.application_context())?;
        let old=self.model.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(app.model());
        drop(old);
        // Native metadata for this SAME `this` must exist before getWriter;
        // the original Model callbacks list is still untouched until its later
        // addCallbacksAndLoad call after setup/Holder/Tracker/restoreState.
        if self.model_callbacks.borrow().is_none(){
            let callback=LauncherCallbacks::new_for_launcher(&self.same_instance()?,self.binding_fields.clone())?;
            let old=self.model_callbacks.replace(Some(callback));drop(old);
        }
        let rotation=unsafe { RotationHelper::new(&self.same_instance()?) }?;
        let old=self.rotation_helper.replace(Some(rotation));drop(old);
        let idp=app.invariant_device_profile();
        self.init_device_profile(&idp)?;
        self.add_idp_change_listener(&idp)?;
        let prefs=crate::launcher_prefs::LauncherPrefs::prefs_from_constructor(&self.base.constructor_context()?)?;
        let old=self.shared_prefs.replace(Some(prefs));drop(old);
        let old=self.icon_cache.replace(Some(app.icon_cache()));drop(old);
        Ok(())
    }
    /// Original Quickstep override: complete constructor/listener registration
    /// before assigning mOnboardingPrefs, preserving its failure prefix.
    pub(crate) fn initialize_onboarding_prefs(&self)->Result<(),CallbackFailure>{
        let preferences=self.shared_preferences()?;
        let onboarding=crate::quickstep::util::quickstep_onboarding_prefs::new(&self.same_instance()?,&preferences)?;
        let old=self.onboarding_prefs.replace(Some(onboarding));drop(old);Ok(())
    }
    pub(crate) fn initialize_search_config(&self){
        let value=Rc::new(crate::all_apps::base_search_config::BaseSearchConfig::new());
        let retired=self.base_search_config.replace(Some(value));drop(retired);
    }
    pub(crate) fn initialize_accessibility_delegate(&self)->Result<(),CallbackFailure>{
        let value=crate::accessibility::launcher_accessibility_delegate::LauncherAccessibilityDelegate::new(
            &self.same_instance()?)?;
        let retired=self.accessibility_delegate.replace(Some(value));drop(retired);Ok(())
    }
    pub(crate) fn initialize_drag_controller(&self)->Result<(),CallbackFailure>{
        let value=crate::dragndrop::launcher_drag_controller::LauncherDragController::new(&self.same_instance()?)?;
        let retired=self.drag_controller.replace(Some(value));drop(retired);Ok(())
    }
    pub(crate) fn initialize_all_apps_transition_controller(&self)->Result<(),CallbackFailure>{
        let value=crate::all_apps::all_apps_transition_controller::AllAppsTransitionController::new(&self.same_instance()?)?;
        let retired=self.all_apps_controller.replace(Some(value));drop(retired);Ok(())
    }
    /// Actual Quickstep.setupViews statement after both remote-animation
    /// registrations. A constructor failure leaves this original field unset;
    /// previously accepted LoadedApk/Message prefixes remain independently rooted.
    pub(crate) fn initialize_tis_bind_helper(&self)->Result<(),CallbackFailure>{
        let value=crate::quickstep::util::tis_bind_helper::TISBindHelper::new(&self.same_instance()?)?;
        let retired=self.tis_bind_helper.replace(Some(value));drop(retired);Ok(())
    }
    pub(crate) fn shared_preferences(&self)->Result<native_shared_preferences_client::NativeSharedPreferences,CallbackFailure>{
        self.shared_prefs.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn icon_cache(&self)->Result<std::sync::Arc<crate::icons::icon_cache::IconCache>,CallbackFailure>{
        self.icon_cache.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
