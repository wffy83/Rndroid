// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original overloaded newInstance(context, allApps.data, dataModel.folders).
use crate::model::{all_apps_list::AllAppsList,bg_data_model::BgDataModel,
    data::folder_info::FolderInfo};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Mutex};
pub struct FolderNameProvider{
    // Same original list/map fields, not Arrays.asList(copyData()) (the other
    // overload's worker). No AppState/full Application reverse edge is added.
    _app_infos:Arc<Mutex<AllAppsList>>,_folder_infos:Arc<BgDataModel>,
}
impl FolderNameProvider{
    pub fn new_instance(context:&InwardApplicationContext,apps:Arc<Mutex<AllAppsList>>,
        folders:Arc<BgDataModel>)->Result<Self,CallbackFailure>{
        // This overload's studio-only assert precedes Overrides.getObject.
        // IS_STUDIO_BUILD=false does not fetch/start MODEL_EXECUTOR.
        let application=context.rooted()?;
        let resources=Context::from(&application).context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let name=resources.text(crate::r::FOLDER_NAME_PROVIDER_CLASS)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        if !name.is_empty(){return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,"Unpaired: resource-selected FolderNameProvider override")));}
        // Original implicit base ctor succeeds before load's two assignments.
        Ok(Self{_app_infos:apps,_folder_infos:folders})
    }
    pub fn get_suggested_folder_name(&self,_context:&InwardApplicationContext,
        _folder:&Arc<Mutex<FolderInfo>>,_result:&Arc<Mutex<super::folder_name_infos::FolderNameInfos>>)
        ->Result<(),CallbackFailure>{
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Unpaired: actual folder suggestion generation")))
    }
}
