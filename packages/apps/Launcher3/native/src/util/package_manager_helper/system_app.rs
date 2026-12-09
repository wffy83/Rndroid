// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PackageManagerHelper.isSystemApp, with its same Context/PM query.
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_intent_sdk::Intent;

pub fn is_system_app(context:&InwardApplicationContext,intent:&Intent)->Result<bool,CallbackFailure>{
    let application=context.rooted()?;
    let body=(||{
        let manager=Context::from(&application).package_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let component=intent.get_component()?;
        let mut package=match component.as_ref(){
            Some(component)=>Some(component.package_name()?),
            None=>manager.resolve_activity_info(Some(intent),0x0001_0000)?
                .map(|activity|activity.package_name()).transpose()?,
        };
        if package.is_none(){package=intent.get_package()?;}
        let Some(package)=package else{return Ok(false);};
        match manager.package_info_original(Some(&package),0){
            Ok(info)=>Ok(info.application_info().map_or(false,|info|info.flags()&1!=0)),
            Err(original) if native_throwable_sdk::has_catch_membership(&original,
                native_throwable_sdk::CatchMembership::NameNotFound)=>Ok(false),
            Err(original)=>Err(original),
        }
    })();
    drop(application);body
}
