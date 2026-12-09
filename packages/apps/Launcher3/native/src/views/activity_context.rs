// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ActivityContext.lookupContext finite same-image membership and
//! ContextWrapper recursion. Factory metadata proves the SAME Launcher, not a
//! captured Weak guessed to be the result of the Android context lookup.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path="activity_context_keyboard.rs"]mod keyboard;
pub use keyboard::hide_keyboard;
use crate::launcher::Launcher;
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
use std::rc::{Rc,Weak};
use native_view_client::{ViewMember, ViewResult};
use std::{cell::RefCell, sync::Arc};
use crate::{
    all_apps::{
        all_apps_transition_controller::AllAppsTransitionController,
        launcher_all_apps_container_view::LauncherAllAppsContainerView,
    },
    appprediction::prediction_row_view::PredictionRowView,
    device_profile::DeviceProfile,
    hybridhotseat::hotseat_prediction_controller::HotseatPredictionController,
    quickstep_transition_manager::QuickstepTransitionManager,
};
pub fn lookup_launcher(context:Option<&ConstructorContext>,expected:&Weak<Launcher>)->Result<Rc<Launcher>,CallbackFailure>{
    lookup_launcher_no_throw(context,expected)?.ok_or_else(||native_throwable_sdk::illegal_argument_message(Some(
        &"Cannot find ActivityContext in parent tree".to_utf16_vec())))
}
fn lookup_launcher_no_throw(context:Option<&ConstructorContext>,expected:&Weak<Launcher>)->Result<Option<Rc<Launcher>>,CallbackFailure>{
    let Some(context)=context else{return Ok(None);};let class=context.declaring_class()?;
    if class.name=="com.android.launcher3.Launcher".to_utf16_vec()
        ||class.name=="com.android.launcher3.uioverrides.QuickstepLauncher".to_utf16_vec(){
        let component=class.component.ok_or_else(||crate::boundary("ActivityContext declaration lost its same Activity source"))?;
        let launcher=expected.upgrade().ok_or_else(||crate::boundary("same rooted Launcher ActivityContext required"))?;
        if component.allocation_identity()!=launcher.activity_source()?.allocation_identity(){return Err(crate::boundary("ActivityContext lookup resolved another Launcher allocation"));}
        return Ok(Some(launcher));
    }
    if class.is_wrapper{lookup_launcher_no_throw(context.base_context()?.as_ref(),expected)}else{Ok(None)}
}

/// Original listener allocation, held by the Launcher main-thread list.
#[derive(Clone)]
pub struct DeviceProfileListener(Registration);

#[derive(Clone)]
enum Registration {
    Hotseat(Rc<HotseatPredictionController>),
    TransitionManager(Arc<QuickstepTransitionManager>),
    AllAppsTransition(Rc<AllAppsTransitionController>),
    AllAppsView(ViewMember<LauncherAllAppsContainerView>),
    PredictionRow(ViewMember<PredictionRowView>),
}
impl DeviceProfileListener {
    pub fn for_hotseat(value: &Rc<HotseatPredictionController>) -> Self {
        Self(Registration::Hotseat(value.clone()))
    }

    pub fn for_transition_manager(value: &Arc<QuickstepTransitionManager>) -> Self {
        Self(Registration::TransitionManager(value.clone()))
    }

    pub fn for_transition(value: &Rc<AllAppsTransitionController>) -> Self {
        Self(Registration::AllAppsTransition(value.clone()))
    }

    pub fn for_view(view: &ViewResult) -> Result<Self, CallbackFailure> {
        if let Some(view) = crate::appprediction::prediction_row_view::CLASS.borrow(view)? {
            return Ok(Self(Registration::PredictionRow(view.member())));
        }
        if let Some(view) = crate::all_apps::launcher_all_apps_container_view::CLASS.borrow(view)? {
            return Ok(Self(Registration::AllAppsView(view.member())));
        }
        Err(native_throwable_sdk::class_cast_message(Some(
            &"Object cannot be cast to com.android.launcher3.DeviceProfile$OnDeviceProfileChangeListener".to_utf16_vec(),
        )))
    }

    fn identity(&self) -> usize {
        match &self.0 {
            Registration::Hotseat(value) => Rc::as_ptr(value) as usize,
            Registration::TransitionManager(value) => Arc::as_ptr(value) as usize,
            Registration::AllAppsTransition(value) => Rc::as_ptr(value) as usize,
            Registration::AllAppsView(member) => member.identity(),
            Registration::PredictionRow(member) => member.identity(),
        }
    }

    fn invoke(&self, profile: &Arc<DeviceProfile>) -> Result<(), CallbackFailure> {
        match &self.0 {
            Registration::Hotseat(value) => value.on_device_profile_changed(profile),
            Registration::TransitionManager(value) => value.on_device_profile_changed(profile),
            Registration::AllAppsTransition(value) => value.on_device_profile_changed(profile),
            Registration::AllAppsView(member) => {
                let view = member.acquire_on_owner()?;
                unsafe { view.fields().on_device_profile_changed(profile, view.view()) }
            }
            Registration::PredictionRow(member) => {
                let view = member.acquire_on_owner()?;
                unsafe { view.fields().on_device_profile_changed(profile) }
            }
        }
    }
}

/// BaseActivity owns the live list. A callback can change later slots during dispatch.
pub struct DeviceProfileListeners {
    entries: RefCell<Vec<DeviceProfileListener>>,
}
impl DeviceProfileListeners {
    pub fn new() -> Self {
        Self { entries: RefCell::new(Vec::new()) }
    }

    pub fn add(&self, listener: &DeviceProfileListener) -> Result<(), CallbackFailure> {
        let listener = listener.clone();
        let mut entries = self.entries.borrow_mut();
        entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        entries.push(listener);
        Ok(())
    }

    pub fn remove(&self, listener: &DeviceProfileListener) {
        let removed = {
            let mut entries = self.entries.borrow_mut();
            entries.iter().position(|entry| entry.identity() == listener.identity())
                .map(|index| entries.remove(index))
        };
        drop(removed);
    }

    pub fn dispatch(&self, profile: &Arc<DeviceProfile>) -> Result<(), CallbackFailure> {
        let count = self.entries.borrow().len();
        for index in (0..count).rev() {
            let (callback, length) = {
                let entries = self.entries.borrow();
                (entries.get(index).cloned(), entries.len())
            };
            let callback = callback.ok_or_else(|| {
                native_throwable_sdk::index_out_of_bounds_message(Some(
                    &format!("Index {index} out of bounds for length {length}").to_utf16_vec(),
                ))
            })?;
            callback.invoke(profile)?;
        }
        Ok(())
    }
}
