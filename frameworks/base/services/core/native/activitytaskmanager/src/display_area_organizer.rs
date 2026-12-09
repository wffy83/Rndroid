// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayAreaOrganizerController's reached Root/default-TDA/OneHanded paths.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::{ActivityTaskGlobal, ActivityTaskManagerAuthority};
use crate::native_activity_task_manager::window_organizer::WindowOrganizerController;
use binder::{SpIBinder, binder_impl::IBinderInternal};
use native_framework::native_activity_task_manager_framework::display_area_organizer::{
    DisplayAreaOrganizerReference, DisplayAreaAppearedInfo, DisplayAreaOrganizerControllerReference, LocalDisplayAreaOrganizerController};
use native_framework::native_display_area_info::DisplayAreaInfo;
use native_framework::native_surface_control_client::SurfaceControl;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_binder_death::{self as death, BinderDeathRecipient};
use std::{collections::BTreeMap, sync::{Arc, Mutex, Weak}};
/// Inward projection of the actual WMS TDA, not a second area registry or state model.
pub trait OrganizedDisplayArea: Send + Sync {
    /// Original immutable feature.
    fn feature_id(&self) -> Result<i32, CallbackFailure>;
    /// Original containing display ID without constructing an info snapshot.
    fn display_id(&self) -> Result<i32, CallbackFailure>;
    /// Original nullable organizer interface, retaining its true local projection.
    fn organizer(&self) -> Option<DisplayAreaOrganizerReference>;
    /// Original setOrganizer including old-surface migration and notifications.
    fn set_organizer(&self, organizer: Option<DisplayAreaOrganizerReference>, skip_appeared: bool) -> Result<(), CallbackFailure>;
    /// Original same-container info snapshot and RemoteToken.
    fn info(&self) -> Result<Arc<DisplayAreaInfo>, CallbackFailure>;
    /// Original new SurfaceControl(actualSurface,callsite).
    fn leash(&self, callsite: &str) -> Result<Arc<SurfaceControl>, CallbackFailure>;
    /// Actual display trust check.
    fn trusted(&self) -> Result<bool, CallbackFailure>;
    /// Same original WindowContainer.getName.
    fn name(&self) -> Vec<u16>;
}
/// Existing controller allocated by the one WindowOrganizerController.
pub struct ActivityTaskDisplayAreaOrganizerController {
    global: Arc<ActivityTaskGlobal>, enclosing: Weak<WindowOrganizerController>, same: Weak<Self>,
    binder: Mutex<Option<SpIBinder>>, states: Mutex<BTreeMap<i32, Arc<State>>>,
    // Original constructor field; createTaskDisplayArea has no current consumer.
    _next_task_display_area_feature: Mutex<i32>,
}
struct State { organizer: DisplayAreaOrganizerReference, death: BinderDeathRecipient }
struct RegistrationRoot { _owner: Arc<ActivityTaskDisplayAreaOrganizerController>, _enclosing: Arc<WindowOrganizerController>, _service: Arc<ActivityTaskManagerAuthority> }
impl ActivityTaskDisplayAreaOrganizerController {
    pub(in crate::native_activity_task_manager) fn new(global: Arc<ActivityTaskGlobal>, enclosing: Weak<WindowOrganizerController>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self { global, enclosing, same: same.clone(), binder: Mutex::new(None),
            states: Mutex::new(BTreeMap::new()), _next_task_display_area_feature: Mutex::new(20_002) })
    }
    fn enclosing(&self) -> Result<Arc<WindowOrganizerController>, CallbackFailure> { self.enclosing.upgrade().ok_or_else(retired) }
    fn service(&self) -> Result<Arc<ActivityTaskManagerAuthority>, CallbackFailure> { self.enclosing()?.service_for_organizer() }
    pub(super) fn binder(self: &Arc<Self>) -> SpIBinder {
        let mut slot = self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        slot.get_or_insert_with(|| crate::native_activity_task_manager::organizer_binder::display_area_binder(Arc::downgrade(self))).clone()
    }
    pub(in crate::native_activity_task_manager) fn reference(self: &Arc<Self>) -> DisplayAreaOrganizerControllerReference { DisplayAreaOrganizerControllerReference::local(self.binder(), self.clone()) }
    /// Original getOrganizerByFeature; callers already hold the same recursive global monitor.
    pub fn organizer_for_feature(&self, feature: i32) -> Result<Option<SpIBinder>, String> {
        Ok(self.organizer_reference_for_feature(feature).map(|value| value.binder().clone()))
    }
    /// Same retained interface, without losing its actual local Stub attachment.
    pub fn organizer_reference_for_feature(&self, feature: i32) -> Option<DisplayAreaOrganizerReference> {
        let _global = self.global.enter_monitor();
        self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&feature).map(|state| state.organizer.clone())
    }
    fn destroy(&self, state: &State) -> Result<(), CallbackFailure> {
        let root = self.service()?.root_for_task_organizer()?;
        root.for_all_display_areas_for_organizer(&mut |area| {
            if area.organizer().as_ref().map_or(false, |old| old.binder() == state.organizer.binder()) {
                area.set_organizer(None, false)?;
            } Ok(())
        }, None)?;
        state.death.unlink(state.organizer.binder()).map_err(|error|
            death::failure::status_to_callback_failure(error.unlink_exception_status()))?;
        Ok(())
    }
    fn new_state(&self, organizer: &DisplayAreaOrganizerReference, feature: i32) -> Result<Arc<State>, CallbackFailure> {
        let weak = self.same.clone(); let original = organizer.clone();
        let death = BinderDeathRecipient::new_fallible(move |_| {
            let owner = weak.upgrade().ok_or_else(retired)?;
            let _global = owner.global.enter_monitor();
            let current = owner.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&feature).cloned();
            if let Some(current) = current {
                if current.organizer.binder() != original.binder() && current.organizer.binder().is_binder_alive() {
                    return slog(&format!("Dead organizer replaced for feature={feature}"));
                }
                let removed = owner.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&feature);
                if let Some(removed) = removed { owner.destroy(&removed)?; }
            } Ok(())
        });
        let root = Arc::new(RegistrationRoot { _owner: self.same.upgrade().ok_or_else(retired)?,
            _enclosing: self.enclosing()?, _service: self.service()? });
        if let Err(error) = death.link_rooted(organizer.binder(), &root) {
            if !error.is_remote_failure() { return Err(death::failure::status_to_callback_failure(error.original_link_exception_status())); }
            // Original constructor ignores only checked RemoteException, then still creates state.
        }
        Ok(Arc::new(State { organizer: organizer.clone(), death }))
    }
    /// Original controller appeared callback and Remote-only catch.
    pub fn appeared(&self, organizer: &DisplayAreaOrganizerReference, area: &dyn OrganizedDisplayArea) -> Result<(), CallbackFailure> {
        area_log(-1980468143, area)?;
        let leash = area.leash("DisplayAreaOrganizerController.onDisplayAreaAppeared")?;
        catch_remote(organizer.appeared(area.info()?, leash))
    }
    /// Original dead-Binder check precedes info construction on vanished.
    pub fn vanished(&self, organizer: &DisplayAreaOrganizerReference, area: &dyn OrganizedDisplayArea) -> Result<(), CallbackFailure> {
        area_log(487621047, area)?;
        if !organizer.binder().is_binder_alive() { return slog("Organizer died before sending onDisplayAreaVanished"); }
        catch_remote(organizer.vanished(area.info()?))
    }
    /// Original changed notification only catches checked RemoteException.
    pub fn changed(&self, organizer: &DisplayAreaOrganizerReference, area: &dyn OrganizedDisplayArea) -> Result<(), CallbackFailure> {
        area_log(174572959, area)?; catch_remote(organizer.changed(area.info()?))
    }
}
impl LocalDisplayAreaOrganizerController for ActivityTaskDisplayAreaOrganizerController {
    fn register(&self, organizer: Option<&DisplayAreaOrganizerReference>, feature: i32) -> Result<Vec<Arc<DisplayAreaAppearedInfo>>, CallbackFailure> {
        let service = self.service()?; service.enforce_task_permission("registerOrganizer()")?;
        let uid = native_framework::native_binder_process::BinderTransactionContext::capture().calling_uid() as i32;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global.enter_monitor();
        registration_log(251812577, organizer, uid)?;
        if !matches!(feature, 0 | 1 | 3) { return Err(unpaired("DisplayArea feature registration outside the actual Root/RootTDA/OneHanded consumers")); }
        let previous = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&feature);
        if let Some(previous) = previous { self.destroy(&previous)?; slog(&format!("Replacing dead organizer for feature={feature}"))?; }
        let organizer = organizer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let state = self.new_state(organizer, feature)?;
        let mut result = Vec::new();
        let mut display_filter = |display_id: i32, trusted: bool| {
            if !trusted && native_framework::native_protolog_owner::wm_debug_window_organizer_enabled() {
                let id = display_id.to_string().to_utf16_vec();
                native_framework::native_protolog_owner::warn_wm_debug_window_organizer_strings(1699269281, &[Some(&id)])?;
            }
            Ok(trusted)
        };
        service.root_for_task_organizer()?.for_all_display_areas_for_organizer(&mut |area| {
            if area.feature_id()? != feature { return Ok(()); }
            area.set_organizer(Some(organizer.clone()), true)?;
            result.push(Arc::new(DisplayAreaAppearedInfo { info: Some(area.info()?),
                leash: Some(area.leash("DisplayAreaOrganizerController.registerOrganizer")?) }));
            Ok(())
        }, Some(&mut display_filter))?;
        let retired = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(feature, state);
        drop(retired);
        Ok(result)
    }
    fn unregister(&self, organizer: Option<&DisplayAreaOrganizerReference>) -> Result<(), CallbackFailure> {
        let service = self.service()?; service.enforce_task_permission("unregisterTaskOrganizer()")?;
        let uid = native_framework::native_binder_process::BinderTransactionContext::capture().calling_uid() as i32;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global.enter_monitor();
        registration_log(1149424314, organizer, uid)?;
        let features = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keys().copied().collect::<Vec<_>>();
        for feature in features {
            let state = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&feature).cloned();
            if let Some(state) = state {
                let organizer = organizer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if state.organizer.binder() == organizer.binder() {
                    self.destroy(&state)?;
                    let retired = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&feature);
                    drop(retired);
                }
            }
        } Ok(())
    }
}
fn area_log(hash: i32, area: &dyn OrganizedDisplayArea) -> Result<(), CallbackFailure> {
    if !native_framework::native_protolog_owner::wm_debug_window_organizer_enabled() { return Ok(()); }
    native_framework::native_protolog_owner::verbose_wm_debug_window_organizer_strings(hash, &[Some(&area.name())])
}
fn registration_log(hash: i32, organizer: Option<&DisplayAreaOrganizerReference>, uid: i32) -> Result<(), CallbackFailure> {
    if !native_framework::native_protolog_owner::wm_debug_window_organizer_enabled() { return Ok(()); }
    let organizer = organizer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    native_framework::native_protolog_owner::verbose_wm_debug_window_organizer_strings(hash,
        &[Some(&organizer.object_to_string()?), Some(&uid.to_string().to_utf16_vec())])
}
fn catch_remote(value: Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
    match value { Err(error) if death::is_remote_callback_failure(&error) => Ok(()), value => value }
}
fn slog(message: &str) -> Result<(), CallbackFailure> {
    let tag = "DisplayAreaOrganizerController".to_utf16_vec();
    let message = message.to_utf16_vec(); let mut written = 0;
    let failure = unsafe { native_framework::native_log_output::native_slog_sdk_debug(
        tag.as_ptr(), tag.len(), message.as_ptr(), message.len(), &mut written) };
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
fn retired() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected, "DisplayAreaOrganizerController owner retired")) }
fn unpaired(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)) }
