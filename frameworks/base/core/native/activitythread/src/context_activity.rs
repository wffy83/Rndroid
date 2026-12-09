// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextImpl.createActivityContext over this same original LoadedApk.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use super::{context_failure, context_visual, lock_unpoisoned, process_user_id,
    ContextOptions, ContextResources, NativeApplicationContext};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use binder::SpIBinder;
use crate::native_configuration::Configuration;
use crate::native_default_compatibility_info_client::CompatibilityInfo;
use native_framework_resources::AssetManagerLoaders;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

impl NativeApplicationContext {
    /// Captures the same bound LoadedApk ApplicationInfo guard and original constructor
    /// CompatibilityInfo. No ActivityInfo, resource fallback or live Package query is used.
    pub fn set_activity_resource_policy(&self, private_flags: u32, compatibility: CompatibilityInfo) {
        // DisplayAdjustments.setCompatibilityInfo keeps the input only when scaling
        // is required or the screen is unsupported; otherwise its original DEFAULT.
        let compatibility = if compatibility.compatibility_flags & (1 | 8) != 0 {
            compatibility
        } else { crate::native_default_compatibility_info_client::default_compatibility_info() };
        *lock_unpoisoned(&self.inner.activity_resource_policy) =
            Some((private_flags & (1 << 15) != 0, compatibility));
    }

    /// ContextImpl.getActivityToken checks the original Context kind before returning mToken.
    /// Normal application/system and non-Activity derived Contexts keep the original null.
    pub fn activity_token(&self) -> Option<SpIBinder> {
        let visual = lock_unpoisoned(&self.visual);
        if visual.kind == 2 { visual.activity_token.clone() } else { None }
    }

    /// Original createActivityContext. The allocating LoadedApk supplies its same class
    /// image lease and evaluates the derived Application getResources/getLoaders exactly
    /// at the RM argument point through `application_loaders`, with no Context field lock.
    /// The result's service, option, outer, resolver and Resources slots are fresh; only the
    /// original LoadedApk/H/application fields are shared with this handle.
    #[allow(clippy::too_many_arguments)] // Original constructor inputs, not a new request DTO.
    pub fn create_activity_context(&self, split_name: Option<&str>, attribution_tags: &[String],
        token: &SpIBinder, display_id: i32, override_configuration: Option<&Configuration>,
        image_lease: Arc<dyn std::any::Any + Send + Sync>,
        application_loaders: impl FnOnce() -> Result<AssetManagerLoaders, CallbackFailure>)
        -> Result<Self, CallbackFailure> {
        // The caller already retained the same selected native image.
        let isolated = lock_unpoisoned(&self.inner.activity_resource_policy).as_ref()
            .map(|(isolated, _)| *isolated).ok_or_else(||
                context_failure::boundary("LoadedApk activity compatibility/split guard is not bound"))?;
        let info = lock_unpoisoned(&self.inner.resource_application_info).clone()
            .ok_or_else(|| context_failure::boundary(
                "createActivityContext requires the same LoadedApk ApplicationInfo"))?;
        let assets = info.assets(process_user_id(), true)?;
        if isolated {
            // The selected Home does not request isolated splits. A true guard must not
            // silently use the base image or ordinary split array until its same original
            // actual split-resource and selected native image facts are supplied.
            native_trace_client::trace_begin(1 << 13, Some("SplitDependencies"));
            let failure = context_failure::boundary(
                "LoadedApk isolated Activity split resources/image branch is not implemented");
            native_trace_client::trace_end(1 << 13);
            return Err(failure);
        }

        let tag = attribution_tags.first().map(String::as_str);
        extern "C" { fn getuid() -> u32; }
        let loaded_uid = lock_unpoisoned(&self.inner.state).as_ref()
            .map_or(1000, |state| state.paths.uid);
        let operation_package = if loaded_uid == 1000 && unsafe { getuid() } != loaded_uid {
            lock_unpoisoned(&self.content_resolver).as_ref()
                .map(|resolver| resolver.attribution().calling_package.clone())
        } else { Some(self.package_name()) };
        // This original factory passes flags=0. The full Context constructor then
        // selects the dataDir/CE/DE default-storage branch, without inheriting flags.
        let mut context = self.create_context_for_loaded_apk_with_attribution(
            process_user_id(), tag, operation_package, 0);
        context.options = Arc::new(Mutex::new(ContextOptions::default()));
        context.system_resources = Arc::new(Mutex::new(None));
        let mut visual = context_visual::VisualState::default();
        visual.activity_token = Some(token.clone());
        visual.split_name = split_name.map(str::to_owned);
        visual.image_lease = Some(image_lease);
        visual.kind = 2;
        visual.is_configuration_based_context = true;
        context.visual = Arc::new(Mutex::new(visual));

        let display_id = if display_id == -1 { 0 } else { display_id };
        let compatibility = if display_id == 0 {
            lock_unpoisoned(&self.inner.activity_resource_policy).as_ref()
                .map(|(_, compatibility)| *compatibility).ok_or_else(||
                    context_failure::boundary("LoadedApk CompatibilityInfo is not bound"))?
        }
            else { crate::native_default_compatibility_info_client::default_compatibility_info() };
        let resources = crate::native_resources_manager::create_base_token_resources(
            &assets, token, display_id, override_configuration, compatibility,
            application_loaders()?)?;
        *lock_unpoisoned(&context.system_resources) = resources.map(ContextResources::Package);
        let display = crate::native_resources_manager::get_adjusted_display_diagnostic(display_id,
            context.display_resources().map_err(context_failure::boundary)?)
            .map_err(context_failure::boundary)?;
        // setDisplay commits its nullable field before the original VDM/device notification
        // suffix. A failure keeps that prefix, without publishing an attached Activity.
        context.set_display(display)?;
        Ok(context)
    }
}
