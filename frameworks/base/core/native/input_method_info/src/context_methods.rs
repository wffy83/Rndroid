// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputMethodInfo.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! Original InputMethodInfo Context-dependent methods on the same object.
//! This same-owner adapter keeps the parcel/value class independent of Context -> IMM.
use crate::native_context_impl::{NativeApplicationContext, NativeContextPackageManager};
use native_handler_runtime::CallbackFailure;
use crate::native_input_method_info::{InputMethodInfo, InputMethodInfoContext,
    InputMethodInfoPackageManager};
use crate::native_input_method_subtype::InputMethodSubtype;
use crate::native_package_client::ServiceResolveInfo;
use native_system_resources_client::{PackageResources, ResourceReadError, XmlResourceParser};
use std::sync::Arc;

/// Original Context-dependent constructor and methods, without a second Info allocation.
pub trait InputMethodInfoContextMethods {
    /// The XML constructor retains the same ResolveInfo and ordered subtype objects.
    #[allow(clippy::new_ret_no_self)] // Original constructor returns this same retained Info allocation.
    fn new(context: &NativeApplicationContext, service: Arc<ServiceResolveInfo>,
        additional: Option<&[Option<Arc<InputMethodSubtype>>]>)
        -> Result<Arc<InputMethodInfo>, CallbackFailure>;
    /// Original ResolveInfo.loadLabel on this same PackageManager.
    fn load_label(&self, manager: &NativeContextPackageManager)
        -> Result<Option<Arc<Vec<u16>>>, CallbackFailure>;
    /// Original package Context/resources boolean, with the class's original catch.
    fn is_default(&self, context: &NativeApplicationContext) -> Result<bool, CallbackFailure>;
}
impl InputMethodInfoContextMethods for InputMethodInfo {
    fn new(context: &NativeApplicationContext, service: Arc<ServiceResolveInfo>,
        additional: Option<&[Option<Arc<InputMethodSubtype>>]>)
        -> Result<Arc<InputMethodInfo>, CallbackFailure> {
        Self::new_with_context(&Context(context), service, additional)
    }
    fn load_label(&self, manager: &NativeContextPackageManager)
        -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> {
        self.load_label_with_package_manager(&Manager(manager))
    }
    fn is_default(&self, context: &NativeApplicationContext) -> Result<bool, CallbackFailure> {
        self.is_default_with_context(&Context(context))
    }
}
struct Context<'a>(&'a NativeApplicationContext);
impl InputMethodInfoContext for Context<'_> {
    fn package_manager(&self)
        -> Result<Option<Box<dyn InputMethodInfoPackageManager>>, CallbackFailure> {
        Ok(self.0.package_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .map(|manager| Box::new(OwnedManager(manager)) as Box<dyn InputMethodInfoPackageManager>))
    }
    fn registration_user_id(&self) -> i32 { self.0.registration_user_id() }
    fn package_default_boolean(&self, package: &str, user: u32, resource: u32)
        -> Result<Option<bool>, CallbackFailure> {
        let Some(context) = self.0.create_package_context_resource_only(package, user as i32)?
            else { return Ok(None); };
        let resources = context.context_resources().map_err(ResourceReadError::into_callback_failure)?;
        let resources = resources.as_ref()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        match resources.boolean(resource) {
            Err(error) if error.not_found => Ok(Some(false)),
            result => result.map(Some).map_err(ResourceReadError::into_callback_failure),
        }
    }
}
struct OwnedManager(NativeContextPackageManager);
impl InputMethodInfoPackageManager for OwnedManager {
    fn load_service_xml_metadata(&self, service: &ServiceResolveInfo, name: &str)
        -> Result<Option<XmlResourceParser>, CallbackFailure> {
        self.0.load_service_xml_metadata(service, name)
    }
    fn resolved_service_resources(&self, service: &ServiceResolveInfo)
        -> Result<PackageResources, CallbackFailure> { self.0.resolved_service_resources(service) }
    fn resolved_service_label(&self, service: &ServiceResolveInfo)
        -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> { self.0.resolved_service_label(service) }
}
struct Manager<'a>(&'a NativeContextPackageManager);
impl InputMethodInfoPackageManager for Manager<'_> {
    fn load_service_xml_metadata(&self, service: &ServiceResolveInfo, name: &str)
        -> Result<Option<XmlResourceParser>, CallbackFailure> {
        self.0.load_service_xml_metadata(service, name)
    }
    fn resolved_service_resources(&self, service: &ServiceResolveInfo)
        -> Result<PackageResources, CallbackFailure> { self.0.resolved_service_resources(service) }
    fn resolved_service_label(&self, service: &ServiceResolveInfo)
        -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> { self.0.resolved_service_label(service) }
}
