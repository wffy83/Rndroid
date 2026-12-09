// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ContextThemeWrapper.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless client of the original shared ContextThemeWrapper owner.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
extern "C" {
    fn native_context_theme_wrapper_new(base: *const Reference, theme_resource: u32) -> Reference;
}

/// A reference to one wrapper; cloning retains its identity, not a second theme/cache.
#[derive(Clone)]
pub struct ContextThemeWrapper(Reference);
impl ContextThemeWrapper {
    // Same-platform client only: both construction paths above come from this exact resident
    // owner. This crate is not used by an APP SDK to interpret a foreign Context reference.
    fn owner(&self) -> &crate::native_context_theme_wrapper::ContextThemeWrapper {
        unsafe { &*self.0.as_ptr().cast::<crate::native_context_theme_wrapper::ContextThemeWrapper>() }
    }

    /// Inherited Resources getter from this same wrapper's actual base/configuration Context.
    pub fn resources(&self) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
        self.owner().resources()
    }

    /// Original same-base resolver getter, transferring its existing opaque owner lease.
    pub fn content_resolver(&self)
        -> Result<native_application_abi::ContentResolver, CallbackFailure> {
        self.owner().content_resolver()
    }

    /// Original attached Context's target SDK, read at the actual lifecycle/theme call site.
    pub fn application_target_sdk(&self) -> Result<i32, CallbackFailure> {
        self.owner().application_target_sdk()
    }

    /// Same attached ApplicationInfo's named Back callback projection.
    pub fn application_on_back_invoked_callback_enabled(&self) -> Result<bool, CallbackFailure> {
        self.owner().application_on_back_invoked_callback_enabled()
    }

    /// Original ContextWrapper display delegation, not a copied H/Activity display ID.
    pub fn display_id(&self) -> Result<i32, CallbackFailure> { self.owner().display_id() }

    /// Original moved-display prefix delegates to the same attached base.
    pub fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.owner().update_display(display_id)
    }

    /// StrictMode/Window checks observe this original base's configuration-context property.
    pub fn is_configuration_context(&self) -> Result<bool, CallbackFailure> {
        self.owner().is_configuration_context()
    }

    /// PhoneWindow's original settings read on this same Context resolver/cache.
    pub fn global_setting(&self, name: &str, fallback: i32) -> Result<i32, CallbackFailure> {
        self.owner().global_setting(name, fallback)
    }

    /// Original same Context PackageManager feature query.
    pub fn has_system_feature(&self, name: &str) -> Result<bool, CallbackFailure> {
        self.owner().has_system_feature(name)
    }

    /// Original Context's cached WindowManager, preserving its reference and nullable errors.
    pub fn window_manager(&self)
        -> Result<crate::native_window_manager_impl::WindowManagerReference, CallbackFailure> {
        self.owner().window_manager()
    }
    /// Construction does not resolve Resources, create a Theme or apply its style yet.
    /// The allocating Context supplies its original outer-context reference and lifetime.
    pub fn new(base: Reference, theme_resource: u32) -> Self {
        Self(unsafe { native_context_theme_wrapper_new(&base, theme_resource) })
    }
    /// Original no-argument construction, with the same owner's actual null base field.
    pub fn new_default() -> Self {
        Self(crate::native_context_theme_wrapper::new_default_reference())
    }
    /// Original protected attach; the reference can only come from this wrapper's constructors.
    pub fn attach_base_context(&self, base: Option<Reference>) -> Result<(), CallbackFailure> {
        unsafe { crate::native_context_theme_wrapper::attach_base_context(&self.0, base) }
    }
    /// Same-platform attach uses the real allocating Context facet, never a foreign cast.
    pub fn attach_context(&self, base: Arc<dyn crate::native_context_theme_wrapper::BaseContext>)
        -> Result<(), CallbackFailure> {
        unsafe { (*self.0.as_ptr().cast::<crate::native_context_theme_wrapper::ContextThemeWrapper>())
            .attach_context(base) }
    }
    /// Original setTheme and derived onApplyThemeResource are one synchronous call. The
    /// allocating APP supplies its real override; this client never manufactures a callback.
    pub fn set_theme(&self, resource: u32,
        resources: &impl Fn() -> Result<Option<native_system_resources_client::Resources>, CallbackFailure>,
        apply: &impl Fn(&native_system_resources_client::Theme, u32, bool)
            -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        unsafe { (*self.0.as_ptr().cast::<crate::native_context_theme_wrapper::ContextThemeWrapper>())
            .set_theme(resource, resources, apply) }
    }
    /// Borrows the same selected Theme without making an APP-owned resource/cache copy.
    pub fn theme(&self,
        resources: &impl Fn() -> Result<Option<native_system_resources_client::Resources>, CallbackFailure>,
        apply: &impl Fn(&native_system_resources_client::Theme, u32, bool)
            -> Result<(), CallbackFailure>)
        -> Result<Option<native_system_resources_client::Theme>, CallbackFailure> {
        unsafe { (*self.0.as_ptr().cast::<crate::native_context_theme_wrapper::ContextThemeWrapper>())
            .theme(resources, apply) }
    }
    /// Original nullable Theme assignment, not a new Theme/cache or an APP lifecycle hook.
    pub fn set_theme_object(&self, theme: Option<native_system_resources_client::Theme>) {
        unsafe { (*self.0.as_ptr().cast::<crate::native_context_theme_wrapper::ContextThemeWrapper>())
            .set_theme_object(theme) }
    }
    /// Original one-time override application on the same owner object.
    pub fn apply_override_configuration(&self,
        configuration: Option<&crate::native_configuration::ConfigurationReference>)
        -> Result<(), CallbackFailure> {
        unsafe { (*self.0.as_ptr().cast::<crate::native_context_theme_wrapper::ContextThemeWrapper>())
            .apply_override_configuration(configuration) }
    }
    /// The original stored override object; cloning this reference preserves its identity.
    pub fn override_configuration(&self) -> Option<crate::native_configuration::ConfigurationReference> {
        unsafe { (*self.0.as_ptr().cast::<crate::native_context_theme_wrapper::ContextThemeWrapper>())
            .override_configuration() }
    }
    /// Original Context reference passed to another owner through the shared narrow C ABI.
    pub fn as_reference(&self) -> &Reference { &self.0 }
}
