// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextImpl and ApplicationPackageManager projection for the original Icon owner.
#[cfg(native_framework_libcore)]
use crate::native_process_uid;
use super::NativeApplicationContext;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_icon_owner::{Icon, ResourceContext};
use crate::native_view_context::ViewContext;
use native_system_resources_client::{Resources, Theme};
use std::ffi::c_void;

const MATCH_UNINSTALLED_PACKAGES: i64 = 0x2000;
const CONTEXT_INCLUDE_CODE: i32 = 1;
const CONTEXT_RESTRICTED: i32 = 4;

impl ResourceContext for NativeApplicationContext {
    fn icon_package_name(&self) -> Result<String, CallbackFailure> { Ok(self.package_name()) }

    fn icon_resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        crate::native_context_theme_wrapper::BaseContext::resources(self)
    }

    fn icon_theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        self.get_theme_classified().map(Some)
    }

    fn icon_package_resources(&self, package: &str) -> Result<Resources, CallbackFailure> {
        let manager = self.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.resources_for_application_with_flags(package, MATCH_UNINSTALLED_PACKAGES)
            .map(Resources::from_package)
    }
}

impl ResourceContext for dyn ViewContext + '_ {
    fn icon_package_name(&self) -> Result<String, CallbackFailure> {
        self.package_name()?.map(|name| String::from_utf16_lossy(&name))
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn icon_resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        // Icon is loaded by the CompoundButton's synchronous owner path.
        unsafe { self.view_resources() }
    }

    fn icon_theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        unsafe { self.view_theme() }
    }

    fn icon_package_resources(&self, package: &str) -> Result<Resources, CallbackFailure> {
        self.application_package_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .resources_for_application_with_flags(package, MATCH_UNINSTALLED_PACKAGES).map(Resources::from_package)
    }
}

impl NativeApplicationContext {
    fn icon_package_resources_as_user(&self, package: &str, user: i32)
        -> Result<Resources, CallbackFailure> {
        let user_context;
        let context = if user == self.registration_user_id() {
            self
        } else {
            let own_package = self.package_name();
            let include_code = if matches!(own_package.as_str(), "android" | "system") {
                native_process_uid::my_uid() % 100_000 == 1000
            } else {
                let info = self.data_paths_snapshot().map_err(super::context_failure::boundary)?;
                info.uid % 100_000 == (native_process_uid::my_uid() as u32) % 100_000
            };
            let flags = CONTEXT_RESTRICTED | if include_code { CONTEXT_INCLUDE_CODE } else { 0 };
            user_context = self.create_context_as_user(user, flags)?;
            &user_context
        };
        let manager = context.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.resources_for_application(package).map(Resources::from_package)
    }
}

unsafe fn load(reference: *const Reference, context: *const c_void, user: Option<i32>,
    present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void {
    let outcome = (|| {
        let icon = Icon::from_reference(reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let context = context.cast::<NativeApplicationContext>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match user {
            Some(user) => icon.load_drawable_as_user(context, user,
                |package, user| context.icon_package_resources_as_user(package, user)),
            None => icon.load_drawable(context),
        }
    })();
    match outcome {
        Ok(result) => {
            present.write(result.is_some());
            if let Some(drawable) = result { output.write(native_drawable_client::class_abi::DrawableValue::from_owner(drawable.as_reference().clone())); }
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

// API: M:android.graphics.drawable.Icon#loadDrawable(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_icon_sdk_load_drawable(reference: *const Reference,
    context: *const c_void, present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void {
    load(reference, context, None, present, output)
}

// API: M:android.graphics.drawable.Icon#loadDrawableAsUser(android.content.Context,int)
#[no_mangle]
pub unsafe extern "C" fn native_icon_sdk_load_drawable_as_user(reference: *const Reference,
    context: *const c_void, user: i32, present: *mut bool, output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut c_void {
    load(reference, context, Some(user), present, output)
}
