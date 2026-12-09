// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! The actual Resources parent retained by Display, without a Display-to-Resources linker cycle.
use super::{package_resources, SystemResources};
use crate::native_configuration::Configuration;
#[cfg(not(native_framework_libcore))]
use crate::native_configuration::wire::ConfigurationWire;
use crate::native_display_adjustments::DisplayAdjustments;
#[cfg(not(native_framework_libcore))]
use crate::native_display_adjustments::ResourcesParent;
#[cfg(not(native_framework_libcore))]
use native_display_client::ResourceReference;
#[cfg(not(native_framework_libcore))]
use std::ffi::c_char;
use std::ffi::c_void;
use std::sync::Arc;

enum Parent {
    System(Arc<SystemResources>),
    Package(Arc<package_resources::PackageResource>),
}
impl Parent {
    // The read handle borrows a live original PackageResource. Null denotes
    // the already-issued System Resources retained by the caller's Context.
    unsafe fn from_handle(resource: *const c_void) -> Self {
        if resource.is_null() {
            Self::System(super::SYSTEM.lock().unwrap().as_ref()
                .expect("Display parent without its issued System Resources").clone())
        } else {
            Self::Package(unsafe { package_resources::resource_reference(resource) })
        }
    }

    fn configuration(&self) -> Configuration {
        match self {
            Self::System(value) => value.access.lock().unwrap().runtime.snapshot(),
            Self::Package(value) => value.configuration(),
        }
    }
    fn adjustments(&self) -> Arc<DisplayAdjustments> {
        match self {
            Self::System(value) => value.adjustments.clone(),
            Self::Package(value) => value.display_adjustments(),
        }
    }
}

/// A Display's retained original Resources. The owner selects its current
/// ResourcesImpl at each read, including after configuration or asset changes.
#[cfg(native_framework_libcore)]
pub struct DisplayResources(Parent);

#[cfg(native_framework_libcore)]
impl DisplayResources {
    pub(crate) fn retain(resources: &native_system_resources_client::Resources) -> Self {
        // This typed lease retains the exact Package allocation, or denotes the
        // singleton already issued by Resources.getSystem.
        Self(unsafe { Parent::from_handle(resources.borrowed_handle()) })
    }

    pub(crate) fn configuration(&self) -> Configuration {
        let mut value = self.0.configuration();
        if value.locale_list_is_null {
            value.locales = native_locale_list_client::LocaleList::empty();
        }
        value
    }

    pub(crate) fn adjustments(&self) -> Arc<DisplayAdjustments> {
        self.0.adjustments()
    }
}

#[cfg(not(native_framework_libcore))]
impl ResourcesParent for Parent {
    fn display_configuration(&self) -> Configuration { self.configuration() }
    fn display_adjustments(&self) -> Arc<DisplayAdjustments> { self.adjustments() }
}

#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn release(object: *const c_void) {
    drop(Box::from_raw(object.cast_mut().cast::<Arc<dyn ResourcesParent>>()));
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn configuration(object: *const c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const c_void), context: *mut c_void,
    _error: *mut c_char, _capacity: usize) -> bool {
    let configuration = (*object.cast::<Arc<dyn ResourcesParent>>()).display_configuration();
    // Snapshot under the original resource lock, then invoke the consumer outside it.
    receive(context, (&ConfigurationWire::borrow(&configuration) as *const ConfigurationWire).cast());
    true
}

/// Retains the actual Resources for Display; null denotes Resources.getSystem().
/// # Safety
/// A non-null handle borrows this same Resources owner's live PackageResource.
/// Returned Resources retains that original parent, including its code lifetime.
#[cfg(not(native_framework_libcore))]
pub unsafe fn reference_for_display(resource: *const c_void)
    -> Result<native_display_client::Resources, native_handler_runtime::CallbackFailure> {
    let parent = Parent::from_handle(resource);
    let is_system = matches!(&parent, Parent::System(_));
    let parent: Arc<dyn ResourcesParent> = Arc::new(parent);
    Ok(native_display_client::Resources::from_raw(ResourceReference {
        object: Box::into_raw(Box::new(parent)).cast(), release, configuration, is_system,
    }))
}
