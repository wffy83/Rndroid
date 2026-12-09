// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PendingHostUpdate Parcelable. This is the same Framework value
//! consumed by AppWidgetHost and produced by AppWidgetServiceImpl.
use crate::native_appwidget_manager_client::provider_info::{ProviderInfo,ProviderInfoAllocation};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::native_parceled_list_slice::ParcelableElement;
use std::sync::Arc;

/// The nonnull RemoteViews body is not yet paired in this selected component
/// group. Null remains a real null. This uninhabited type cannot manufacture an
/// empty RemoteViews or silently discard a nonnull restored/callback payload.
pub enum UnpairedRemoteViews {}
/// Original discriminator and its selected field. Unknown types carry their
/// original tag and have no extra Parcel body, as in the Java switch.
pub enum Update {
    /// Original type 0 with a nullable RemoteViews body.
    Views(Option<UnpairedRemoteViews>),
    /// Original type 1 with the same nullable provider-info allocation.
    ProviderChanged(Option<ProviderInfo>),
    /// Original type 2 with its child-view identifier.
    ViewDataChanged(i32),
    /// Original type 3, whose Parcel body has no further fields.
    Removed,
    /// Unknown original discriminator, likewise with no extra Parcel body.
    Unknown(i32),
}
/// Same original PendingHostUpdate Parcelable allocation.
pub struct PendingHostUpdate {
    /// Original appWidgetId field.
    pub app_widget_id:i32,
    /// Original discriminator and its selected nullable payload.
    pub update:Update,
}
/// Nullable ParceledListSlice loans retaining each original update allocation.
pub type PendingUpdates=Option<Vec<Arc<PendingHostUpdate>>>;
impl PendingHostUpdate {
    /// Original updateAppWidget factory, retaining its nullable views payload.
    pub fn views(app_widget_id:i32,views:Option<UnpairedRemoteViews>)->Arc<Self>{
        Arc::new(Self{app_widget_id,update:Update::Views(views)})
    }
    /// Original providerChanged factory, retaining this same ProviderInfo.
    pub fn provider_changed(app_widget_id:i32,info:Option<ProviderInfo>)->Arc<Self>{
        Arc::new(Self{app_widget_id,update:Update::ProviderChanged(info)})
    }
    /// Original viewDataChanged factory and its child identifier.
    pub fn view_data_changed(app_widget_id:i32,view_id:i32)->Arc<Self>{
        Arc::new(Self{app_widget_id,update:Update::ViewDataChanged(view_id)})
    }
    /// Original appWidgetRemoved factory, with no additional Parcel payload.
    pub fn removed(app_widget_id:i32)->Arc<Self>{Arc::new(Self{app_widget_id,update:Update::Removed})}
}
impl ParcelableElement for PendingHostUpdate {
    fn class_name()->&'static str{"android.appwidget.PendingHostUpdate"}
    fn write_to_parcel(&self,parcel:&mut BorrowedParcel<'_>,flags:i32)->Result<(),CallbackFailure>{
        proxy::write_int(parcel,self.app_widget_id).map_err(status_to_callback_failure)?;
        let kind=match &self.update{Update::Views(_)=>0,Update::ProviderChanged(_)=>1,
            Update::ViewDataChanged(_)=>2,Update::Removed=>3,Update::Unknown(kind)=>*kind};
        proxy::write_int(parcel,kind).map_err(status_to_callback_failure)?;
        match &self.update{
            Update::Views(value)=>write_remote_views(parcel,value.as_ref()),
            Update::ProviderChanged(value)=>write_provider_info(parcel,value.as_ref(),flags),
            Update::ViewDataChanged(view_id)=>proxy::write_int(parcel,*view_id)
                .map_err(status_to_callback_failure),
            Update::Removed|Update::Unknown(_)=>Ok(()),
        }
    }
    fn read_from_parcel(parcel:&BorrowedParcel<'_>)->Result<Option<Self>,CallbackFailure>{
        let app_widget_id=proxy::read_int(parcel);
        let kind=proxy::read_int(parcel);
        let update=match kind{
            0=>Update::Views(read_remote_views(parcel)?),
            1=>Update::ProviderChanged(read_provider_info(parcel)?),
            2=>Update::ViewDataChanged(proxy::read_int(parcel)),
            3=>Update::Removed,
            kind=>Update::Unknown(kind),
        };
        Ok(Some(Self{app_widget_id,update}))
    }
}
pub(in crate::native_appwidget_manager_client) fn write_provider_info(parcel:&mut BorrowedParcel<'_>,value:Option<&ProviderInfo>,flags:i32)
    ->Result<(),CallbackFailure>{
    proxy::write_int(parcel,i32::from(value.is_some())).map_err(status_to_callback_failure)?;
    if let Some(value)=value{value.write_to_parcel(parcel,flags)?;}
    Ok(())
}
pub(in crate::native_appwidget_manager_client) fn read_provider_info(parcel:&BorrowedParcel<'_>)->Result<Option<ProviderInfo>,CallbackFailure>{
    if proxy::read_int(parcel)==0{Ok(None)}else{
        ProviderInfoAllocation::read_from_parcel(parcel).map(|value|value.map(Arc::new))
    }
}
pub(in crate::native_appwidget_manager_client) fn write_remote_views(parcel:&mut BorrowedParcel<'_>,value:Option<&UnpairedRemoteViews>)
    ->Result<(),CallbackFailure>{
    match value{
        None=>proxy::write_int(parcel,0).map_err(status_to_callback_failure),
        Some(value)=>match *value{},
    }
}
pub(in crate::native_appwidget_manager_client) fn read_remote_views(parcel:&BorrowedParcel<'_>)->Result<Option<UnpairedRemoteViews>,CallbackFailure>{
    if proxy::read_int(parcel)==0{Ok(None)}else{Err(CallbackFailure::new(NonNullRemoteViewsUnpaired))}
}
#[derive(Debug)]
struct NonNullRemoteViewsUnpaired;
impl std::fmt::Display for NonNullRemoteViewsUnpaired{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("Native AppWidget Host nonnull RemoteViews Parcel body is not paired")
    }
}
impl std::error::Error for NonNullRemoteViewsUnpaired{}
