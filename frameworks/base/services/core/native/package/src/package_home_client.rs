// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin adapters on this same retained IPackageManager Binder.
use super::*;
pub use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::{
    NativeActivityInfo::NativeActivityInfo, NativeActivityOption::NativeActivityOption,
    NativeActivityOptionIntent::NativeActivityOptionIntent, NativeActivityQuery::NativeActivityQuery,
    NativeActivityOptionsSlice::NativeActivityOptionsSlice, NativeHomeActivities::NativeHomeActivities};

impl crate::native_parceled_list_slice::ParcelableElement for NativeActivityOption {
    fn class_name() -> &'static str { "com.android.server.pm.nativepackage.NativeActivityOption" }

    fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>, _: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        parcel.write(self).map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))
    }

    fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Option<Self>, native_handler_runtime::CallbackFailure> {
        parcel.read().map(Some).map_err(|error| native_binder_failure_sdk::status_to_callback_failure(error.into()))
    }
}

/// Original ParceledListSlice result on the Package service's Native wire.
pub fn split_intent_activity_options(values: Vec<NativeActivityOption>) -> binder::Result<NativeActivityOptionsSlice> {
    let (inline_options, remaining, retriever) = crate::native_parceled_list_slice::native_wire_parts(values)
        .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
    Ok(NativeActivityOptionsSlice { inlineOptions: inline_options, remaining, retriever })
}

impl NativePackageClient{
    pub(crate) fn query_intent_activity_options(&self, caller: Option<&crate::native_intent::ComponentName>,
        specifics: Option<&[Option<NativeActivityOptionIntent>]>, query: &NativeActivityOptionIntent,
        flags: i64, user: i32) -> binder::Result<Vec<NativeActivityOption>> {
        let result = self.service.queryIntentActivityOptions(caller.map(crate::native_intent::ComponentName::package_name),
            caller.map(crate::native_intent::ComponentName::class_name), specifics, query, flags, user)?;
        crate::native_parceled_list_slice::read_native_wire_tail(result.inlineOptions,
            result.remaining, result.retriever.as_ref()).map_err(native_binder_failure_sdk::callback_failure_to_status)
    }

    pub fn resolve_activity_info(&self,intent:&crate::native_intent::Intent,resolved_type:Option<&str>,flags:i64,user:i32)
        ->binder::Result<Option<NativeActivityInfo>>{
        let categories:Vec<_>=intent.categories.iter().cloned().collect();
        self.service.resolveActivityInfo(intent.action.as_deref(),&categories,intent.data_uri.as_deref(),
            resolved_type,intent.package_name.as_deref(),intent.component.as_ref().map(crate::native_intent::ComponentName::package_name),
            intent.component.as_ref().map(crate::native_intent::ComponentName::class_name),intent.flags as i32,flags,user)
    }
    pub fn activity_info(&self,component:&crate::native_intent::ComponentName,flags:i64,user:i32)
        ->binder::Result<Option<NativeActivityInfo>>{
        self.service.getActivityInfo(component.package_name(),component.class_name(),flags,user)
    }
    pub fn home_activities(&self)->binder::Result<NativeHomeActivities>{self.service.getHomeActivities()}
}
