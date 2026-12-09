// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayAreaOrganizer client interfaces; WMS retains its real DisplayAreas.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use native_binder_failure_sdk::{self as failure, BinderTransactionFailure};
use native_handler_runtime::CallbackFailure;
use crate::native_display_area_info::DisplayAreaInfo;
use crate::native_surface_control_client::SurfaceControl;
use std::sync::Arc;
/// Original returned Parcelable, keeping its nullable fields until dereference.
pub struct DisplayAreaAppearedInfo {
    /// Original final info field.
    pub info: Option<Arc<DisplayAreaInfo>>,
    /// Original final leash field.
    pub leash: Option<Arc<SurfaceControl>>,
}
/// The actual local original anonymous Stub; supplied callbacks retain the original Executor.
pub trait LocalDisplayAreaOrganizer: Send + Sync {
    /// Same original Stub hash across weak carrier retirement.
    fn identity_hash_code(&self) -> i32;
    /// Original appeared callback.
    fn appeared(&self, info: Option<Arc<DisplayAreaInfo>>, leash: Option<Arc<SurfaceControl>>) -> Result<(), CallbackFailure>;
    /// Original vanished callback.
    fn vanished(&self, info: Option<Arc<DisplayAreaInfo>>) -> Result<(), CallbackFailure>;
    /// Original info-changed callback.
    fn changed(&self, info: Option<Arc<DisplayAreaInfo>>) -> Result<(), CallbackFailure>;
}
/// Real Stub.asInterface result, retaining the same Binder/local interface.
#[derive(Clone)]
pub struct DisplayAreaOrganizerReference { binder: SpIBinder, local: Option<Arc<dyn LocalDisplayAreaOrganizer>> }
impl DisplayAreaOrganizerReference {
    /// Original asInterface, not a second authority or copied callbacks.
    pub fn from_binder(binder: SpIBinder) -> Self {
        let local = crate::native_activity_task_manager_framework::display_area_organizer_owner::query_local(&binder);
        Self { binder, local }
    }
    /// Same actual Binder.
    pub fn binder(&self) -> &SpIBinder { &self.binder }
    /// Same original inherited Binder Object.toString.
    pub fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        if let Some(text) = native_binder_death::binder_proxy_object_to_string_utf16(&self.binder) { return Ok(text); }
        if let Some(local) = &self.local {
            return Ok(format!("android.window.DisplayAreaOrganizer$1@{:x}", local.identity_hash_code() as u32).to_utf16_vec());
        }
        Err(boundary("DisplayAreaOrganizer foreign local Stub.toString is not paired"))
    }
    /// Original oneway callback; local dispatch retains argument identity.
    pub fn appeared(&self, info: Arc<DisplayAreaInfo>, leash: Arc<SurfaceControl>) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local { return local.appeared(Some(info), Some(leash)); }
        send(&self.binder, 0, |parcel| {
            write_info(parcel, Some(&info))?; failure::write_int(parcel, 1)?;
            leash.write_to_parcel(parcel, 0)
        })
    }
    /// Original oneway vanished callback.
    pub fn vanished(&self, info: Arc<DisplayAreaInfo>) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local { return local.vanished(Some(info)); }
        send(&self.binder, 1, |parcel| write_info(parcel, Some(&info)))
    }
    /// Original oneway changed callback.
    pub fn changed(&self, info: Arc<DisplayAreaInfo>) -> Result<(), CallbackFailure> {
        if let Some(local) = &self.local { return local.changed(Some(info)); }
        send(&self.binder, 2, |parcel| write_info(parcel, Some(&info)))
    }
}
/// Actual ATMS DisplayAreaOrganizerController local registration endpoints.
pub trait LocalDisplayAreaOrganizerController: Send + Sync {
    /// Same permission/identity/global-lock register path and synchronous list.
    fn register(&self, organizer: Option<&DisplayAreaOrganizerReference>, feature: i32)
        -> Result<Vec<Arc<DisplayAreaAppearedInfo>>, CallbackFailure>;
    /// Same organizer unregister and surface/death release path.
    fn unregister(&self, organizer: Option<&DisplayAreaOrganizerReference>) -> Result<(), CallbackFailure>;
}
/// Same controller obtained from the existing WindowOrganizer Singleton.
#[derive(Clone)]
pub struct DisplayAreaOrganizerControllerReference {
    binder: SpIBinder, local: Option<Arc<dyn LocalDisplayAreaOrganizerController>>,
}
impl DisplayAreaOrganizerControllerReference {
    /// Issued by the actual allocating ATMS controller.
    pub fn local(binder: SpIBinder, local: Arc<dyn LocalDisplayAreaOrganizerController>) -> Self { Self { binder, local: Some(local) } }
    pub(in crate::native_activity_task_manager_framework) fn remote(binder: SpIBinder) -> Self { Self { binder, local: None } }
    /// Original register followed by actual ParceledListSlice.getList.
    pub fn register(&self, organizer: &DisplayAreaOrganizerReference, feature: i32)
        -> Result<Vec<Arc<DisplayAreaAppearedInfo>>, CallbackFailure> {
        let result = if let Some(local) = &self.local { local.register(Some(organizer), feature).map_err(local_failure) }
        else { crate::native_activity_task_manager_framework::window_organizer::transact(&self.binder, "android.window.IDisplayAreaOrganizerController", 0, |parcel| {
            failure::write_strong_binder(parcel, Some(organizer.binder()))?; failure::write_int(parcel, feature)
        }).and_then(|reply| DisplayAreaAppearedInfo::read_list(reply.borrowed_ref()).map_err(local_failure)) };
        result.map_err(rethrow)
    }
    /// Original unregister; only checked RemoteException is rethrown from system_server.
    pub fn unregister(&self, organizer: &DisplayAreaOrganizerReference) -> Result<(), CallbackFailure> {
        let result = if let Some(local) = &self.local { local.unregister(Some(organizer)).map_err(local_failure) }
        else { crate::native_activity_task_manager_framework::window_organizer::transact(&self.binder, "android.window.IDisplayAreaOrganizerController", 1,
            |parcel| failure::write_strong_binder(parcel, Some(organizer.binder()))).map(|_| ()) };
        result.map_err(rethrow)
    }
}
pub(in crate::native_activity_task_manager_framework) fn write_info(parcel: &mut BorrowedParcel<'_>, info: Option<&Arc<DisplayAreaInfo>>) -> Result<(), CallbackFailure> {
    failure::write_int(parcel, i32::from(info.is_some()))?;
    if let Some(info) = info { info.write_to_parcel(parcel, 0)?; } Ok(())
}
pub(in crate::native_activity_task_manager_framework) fn read_info(parcel: &BorrowedParcel<'_>) -> Result<Option<Arc<DisplayAreaInfo>>, CallbackFailure> {
    if native_binder_death::proxy::read_int(parcel) == 0 { Ok(None) } else { DisplayAreaInfo::read_from_parcel(parcel).map(Some) }
}
fn send(binder: &SpIBinder, ordinal: u32, write: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
    let descriptor = "android.window.IDisplayAreaOrganizer".to_utf16_vec();
    failure::transact_with_descriptor(binder, &descriptor, FIRST_CALL_TRANSACTION + ordinal, FLAG_ONEWAY, true,
        |mut parcel| write(&mut parcel)).map(|_| ()).map_err(|error| error.failure)
}
impl crate::native_parceled_list_slice::ParcelableElement for DisplayAreaAppearedInfo {
    fn class_name() -> &'static str { "android.window.DisplayAreaAppearedInfo" }
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<(), CallbackFailure> {
        write_info(parcel, self.info.as_ref())?;
        failure::write_int(parcel, i32::from(self.leash.is_some()))?;
        if let Some(leash) = &self.leash { leash.write_to_parcel(parcel, flags)?; } Ok(())
    }
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
        let info = read_info(parcel)?;
        let leash = if native_binder_death::proxy::read_int(parcel) != 0 {
            let leash = SurfaceControl::new_uninitialized(); leash.read_from_parcel(Some(parcel))?; Some(leash)
        } else { None };
        Ok(Some(Self { info, leash }))
    }
}
impl DisplayAreaAppearedInfo {
    /// Original typed ParceledListSlice with the existing chunk/retriever lifetime.
    pub fn write_list(list: Vec<Arc<Self>>, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        failure::write_int(parcel, 1)?; crate::native_parceled_list_slice::ParceledListSlice::new(list).write_to_parcel(parcel, 1)
    }
    fn read_list(parcel: &BorrowedParcel<'_>) -> Result<Vec<Arc<Self>>, CallbackFailure> {
        if native_binder_death::proxy::read_int(parcel) == 0 { return Err(native_throwable_sdk::null_pointer_failure()); }
        crate::native_parceled_list_slice::read_list_from_parcel(parcel)
    }
}
fn local_failure(failure: CallbackFailure) -> BinderTransactionFailure {
    BinderTransactionFailure { remote_exception: native_binder_death::is_remote_callback_failure(&failure), failure }
}
fn rethrow(error: BinderTransactionFailure) -> CallbackFailure {
    if error.remote_exception { failure::rethrow_callback_failure_from_system_server(error.failure) } else { error.failure }
}
fn boundary(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)) }
