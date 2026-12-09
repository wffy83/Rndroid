// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StatsLogManager factory and inward ActivityContext field.
//! Resource selection uses the actual incoming Context's Application result;
//! ActivityContext lookup still occurs on the incoming XML/themed Context.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_activity_client::ActivitySource;
use native_application_client::{ApplicationContext, InwardApplicationContext};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
use std::sync::{Arc,Mutex};
#[path="stats_compat_logger.rs"]
mod compat_logger;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Implementation { Base, Compat }

pub struct StatsLogManager {
    context: InwardApplicationContext,
    implementation: Implementation,
    // Same original mActivityContext, expressed as its weak inward Activity field.
    activity_context: Option<ActivitySource>,
    default_instance:Mutex<Option<Arc<crate::logging::instance_id::InstanceId>>>,
    /// Original lazily created mKeyboardStateManager: (mUpdatedTime, mKeyboardState ordinal).
    keyboard_state: Mutex<Option<(i64, u8)>>,
}
/// KeyboardStateManager.KeyboardState.HIDE ordinal.
pub(crate) const KEYBOARD_STATE_HIDE: u8 = 2;
impl StatsLogManager {
    /// Original withDefaultInstanceId writes this same manager, including null.
    pub fn with_default_instance_id(self:&Arc<Self>,instance:Option<Arc<crate::logging::instance_id::InstanceId>>)->Arc<Self>{
        let old=std::mem::replace(&mut *self.default_instance.lock().unwrap_or_else(std::sync::PoisonError::into_inner),instance);
        drop(old);self.clone()
    }
    /// Original logger().withCardinality(count).log(LAUNCHER_ALLAPPS_COUNT).
    pub fn log_all_apps_count(self: &Arc<Self>, count: i32) -> Result<(), CallbackFailure> {
        compat_logger::StatsCompatLogger::new(self)?.log(1225, Some(count))
    }
    /// Original keyboardStateManager().setKeyboardState(state), creating the manager lazily.
    pub fn set_keyboard_state(&self, state: u8) {
        *self.keyboard_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((native_system_clock_client::elapsed_realtime(), state));
    }
    /// ActivityContext.hideKeyboard's original logger().log event.
    pub fn log_keyboard_closed(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        compat_logger::StatsCompatLogger::new(self)?.log(694, None)
    }
    pub(crate) fn log_workspace_notification_swipe(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        compat_logger::StatsCompatLogger::new(self)?.log(651, None)
    }
    /// Original logAppLaunch uses a fresh InstanceId and the same bound model item.
    pub(crate) fn log_app_launch(self: &Arc<Self>, item: &crate::model::data::item_info_ref::ItemInfoRef)
        -> Result<(), CallbackFailure> {
        let instance = super::instance_id_sequence::InstanceIdSequence::new()?.new_instance_id()?;
        compat_logger::StatsCompatLogger::new(self)?.log_app_launch(item.clone(), instance)
    }
    /// Same logger() and mutable source/destination/container fields as the
    /// original Launcher.logStopAndResume; logging stays on MODEL.
    pub fn log_launcher_stop_resume(self:&Arc<Self>,resumed:bool,page_index:i32,state_ordinal:i32)
        ->Result<(),CallbackFailure>{
        let logger=compat_logger::StatsCompatLogger::new(self)?;
        if resumed{logger.with_states(1,state_ordinal);}else{logger.with_states(state_ordinal,1);}
        if state_ordinal==2{logger.with_workspace_page(page_index)?;}
        logger.log(if resumed{563}else{562},None)
    }
    /// Workspace.notifyPageSwitchListener records the page the swipe started from.
    pub(crate) fn log_workspace_page_swipe(
        self: &Arc<Self>,
        previous: i32,
        current: i32,
    ) -> Result<(), CallbackFailure> {
        const HOME: i32 = 2;
        const SWIPE_LEFT: i32 = 564;
        const SWIPE_RIGHT: i32 = 565;
        let logger = compat_logger::StatsCompatLogger::new(self)?;
        logger.with_states(HOME, HOME);
        logger.with_workspace_page(previous)?;
        logger.log(if previous < current { SWIPE_RIGHT } else { SWIPE_LEFT }, None)
    }
    /// Original newInstance(Context): finish override construction before
    /// evaluating ActivityContext.lookupContextNoThrow on the original receiver.
    pub fn new_instance(incoming: &ConstructorContext,
        issuer: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let issued = incoming.application_context()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let application = ApplicationContext::from(issued);
        let application = application.into_inward(issuer.source_binding())?;
        let rooted = application.rooted()?;
        let context = Context::from(&rooted);
        let resources = context.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let name = resources.text(crate::r::STATS_LOG_MANAGER_CLASS)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let implementation = if name.is_empty() { Implementation::Base }
            else if name == "com.android.quickstep.logging.StatsLogCompatManager"
                .to_utf16_vec() {
                // Same class initialization as the real override constructor.
                crate::image::class_fields()?.stats_log_compat_fields(&application)?;
                Implementation::Compat
            } else {
                // No native declaration exists for an arbitrary overlay class.
                // Do not pretend Class.forName failed and silently pick Base.
                return Err(CallbackFailure::new(UnpairedStatsOverride));
            };
        // The original constructor has now succeeded. Only now do the virtual
        // class/base reads required by ActivityContext.lookupContextNoThrow.
        let activity_context = lookup_activity_context(incoming)?;
        Ok(Arc::new(Self { context: application, implementation, activity_context,default_instance:Mutex::new(None), keyboard_state:Mutex::new(None) }))
    }
    /// Inward field metadata, never an outward Activity or a fake lookup result.
    pub fn original_activity_field(&self) -> Option<ActivitySource> {
        self.activity_context.clone()
    }
    pub(crate) fn application_context(&self) -> &InwardApplicationContext { &self.context }
    pub(crate) fn implementation(&self) -> Implementation { self.implementation }
}

fn lookup_activity_context(context: &ConstructorContext)
    -> Result<Option<ActivitySource>, CallbackFailure> {
    let class = context.declaring_class()?;
    // These are the actual finite APP declarations that implement the original
    // ActivityContext interface. A generic Activity component is not proof.
    let activity_context = class.name == "com.android.launcher3.Launcher".to_utf16_vec()
        || class.name == "com.android.launcher3.uioverrides.QuickstepLauncher"
            .to_utf16_vec();
    if activity_context {
        let component = class.component.ok_or_else(|| CallbackFailure::new(UnpairedActivityContext))?;
        return Ok(Some(ActivitySource::from_context_component(component)));
    }
    if class.is_wrapper {
        let base = context.base_context()?;
        // instanceof(null) is false for both tests in the original recursion.
        match base { Some(base) => lookup_activity_context(&base), None => Ok(None) }
    } else { Ok(None) }
}
#[derive(Debug)]
struct UnpairedStatsOverride;
impl std::fmt::Display for UnpairedStatsOverride {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Unpaired: resource-selected StatsLogManager declaration")
    }
}
impl std::error::Error for UnpairedStatsOverride {}
#[derive(Debug)]
struct UnpairedActivityContext;
impl std::fmt::Display for UnpairedActivityContext {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("NativeBoundary: ActivityContext declaration without its original Activity source")
    }
}
impl std::error::Error for UnpairedActivityContext {}
