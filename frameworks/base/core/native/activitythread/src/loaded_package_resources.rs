// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LoadedApk's default Resources binding, separate from registry/storage ownership.
use super::loaded_package::ProcessLoadedPackage;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use std::path::Path;

pub(super) use crate::native_loaded_apk_resource_assets::default_resource_assets;

impl ProcessLoadedPackage {
    /// ActivityThread's same getPackageInfoNoCheck LoadedApk, not its normal app Context.
    /// The actual H caller supplies the display and override from its original record.
    // Keep this original owner boundary while the complete Launch/H caller is isolated.
    // A synthetic invocation here would alter bindApplication's resource/lifecycle order.
    #[allow(dead_code)]
    pub fn create_activity_context(&self,
        info: &crate::native_package_manager_internal_client::ResolvedActivity,
        token: &binder::SpIBinder, display_id: i32,
        override_configuration: Option<&crate::native_configuration::Configuration>)
        -> Result<super::context::NativeApplicationContext, native_handler_runtime::CallbackFailure> {
        use native_handler_runtime::CallbackFailure;
        // Retain the same original selected package image. No new
        // image, default Context or Application is created for this factory invocation.
        let image = self.image().map_err(CallbackFailure::new)?;
        let context = self.context();
        context.create_activity_context(info.activity_split_name.as_deref(),
            &info.activity_attribution_tags, token, display_id, override_configuration,
            image, || {
                // This is the exact original getApplication argument point. Cache reads
                // neither make an Application nor substitute LoadedApk.getResources for
                // the derived Application's virtual getter, and span no field borrow.
                let Some(application) = super::application_publication::for_package(
                    &context, &self.facts().package_name) else {
                    return Ok(native_framework_resources::AssetManagerLoaders::None);
                };
                let application = application.activity_application();
                let resources = application.application_resources()?
                    .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
                // Same returned Resources/root is retained until the original member
                // dereference completes; borrowed_handle is never an Impl or APP data.
                unsafe { crate::native_system_resources::reference_loaders(resources.borrowed_handle()) }
            })
    }

    // LoadedApk.getResources/getSplitPaths(null). Package supplies all paths and the original
    // base split dependency indices; selection and application-owned initialization stay here.
    pub fn bind_resources(&self, facts: &native_framework_resources::PackageResourcesAssetFacts,
        base_configuration_splits: Option<&[usize]>) -> Result<(), super::ActivityThreadStartupError> {
        if self.context().resources_are_bound() { return Ok(()); }
        let selected = default_resource_assets(facts, base_configuration_splits)?;
        let context = self.context();
        extern "C" { fn getuid() -> u32; }
        if unsafe { getuid() } == self.facts().uid {
            if let Some(base) = selected.base_apk() {
                let path = |value: &Path| value.to_str().map(str::to_owned)
                    .ok_or_else(|| "Package resource path is not UTF-8".to_owned());
                let splits = selected.split_apks().iter().map(|value| path(value))
                    .collect::<Result<Vec<_>, _>>()?;
                crate::native_resources_manager::initialize_application_paths(&path(base)?, &splits)?;
            }
        }
        context.bind_package_resources(&selected)?;
        context.bind_component_application_resource_info(facts, base_configuration_splits);
        Ok(())
    }
}
