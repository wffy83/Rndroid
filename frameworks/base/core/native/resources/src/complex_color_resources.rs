// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! ResourcesImpl's shared complex-color factories and per-instance themed cache.
//! Theme resolution stays on its original Resources.Theme; ColorStateList owns color policy.
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::{
    package_resources::PackageImpl,
    resource_theme::{ParentResources, Theme},
    SystemResources,
};
#[cfg(native_framework_libcore)]
use crate::native_color_state_list::inflate_complex;
#[cfg(not(native_framework_libcore))]
use native_color_state_list_client::ColorStateListLoader;
use native_color_state_list_client::{ColorStateList, WeakColorStateList};
use native_framework_resources::{
    CompiledResourceXml, PackageResourcesError, ResolvedResourceValue, StyledResourceValue,
};
use std::collections::BTreeMap;
use std::sync::{atomic::Ordering, Mutex};

// Original ResourcesImpl.sPreloadedComplexColors. Both package and system instances use this
// single resident map; no Resources/Theme/APP client receives a second preloaded authority.
static PRELOADED: Mutex<BTreeMap<i64, ColorStateList>> = Mutex::new(BTreeMap::new());

enum ResourcesImpl<'a> {
    System(&'a SystemResources),
    Package(&'a PackageImpl),
}

/// Resources.loadColorStateList reads the current implementation once for each invocation,
/// including a recursive TypedArray.getColor. The Theme remains the same retained object.
pub(super) fn load_color_state_list(
    parent: &ParentResources,
    value: &ResolvedResourceValue,
    theme: Option<&Theme>,
) -> Result<ColorStateList, PackageResourcesError> {
    match parent {
        ParentResources::System(resources) => load_system(resources, value, theme),
        ParentResources::Package(resources) => {
            let implementation = resources.color_implementation();
            ResourcesImpl::Package(&implementation).load(value, theme)
        }
    }
}

pub(super) fn load_system(
    resources: &SystemResources,
    value: &ResolvedResourceValue,
    theme: Option<&Theme>,
) -> Result<ColorStateList, PackageResourcesError> {
    ResourcesImpl::System(resources).load(value, theme)
}

/// Resources.getColor retains the one mResourcesImpl read for getValue and loading.
/// This is the same cache/loader, not another Resources or color factory.
pub(super) fn load_package(
    implementation: &PackageImpl,
    value: &ResolvedResourceValue,
    theme: Option<&Theme>,
) -> Result<ColorStateList, PackageResourcesError> {
    ResourcesImpl::Package(implementation).load(value, theme)
}

pub(super) fn factory_instance(
    factory: ColorStateList,
    theme: Option<&Theme>,
) -> Result<ColorStateList, PackageResourcesError> {
    let Some(theme) = theme.filter(|_| factory.can_apply_theme()) else { return Ok(factory) };
    #[cfg(target_os = "android")]
    {
        // This owner projection is available only inside the same Framework platform build.
        // Client crates continue using the original C API and never fold the color owner.
        let handle = std::ptr::NonNull::new(factory.into_native_handle()).expect("color handle");
        let _source = unsafe { ColorStateList::from_native_handle(handle) };
        let themed = unsafe {
            crate::native_color_state_list::obtain_for_theme_borrowed(
                handle.as_ptr(),
                |values, attributes| theme.resolve_attributes(values, attributes),
                |value| {
                    load_color_state_list(theme.parent(), &value.as_resolved_value(), Some(theme))
                        .map(|color| color.default_color())
                },
            )?
        };
        // The source guard releases its independent handle on every success/error prefix.
        Ok(unsafe {
            ColorStateList::from_native_handle(
                std::ptr::NonNull::new(themed).expect("themed color handle"),
            )
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = theme;
        Err(PackageResourcesError::Bridge(
            "Host ColorStateList obtainForTheme owner projection is not attached".to_owned(),
        ))
    }
}

impl ResourcesImpl<'_> {
    fn cache(
        &self,
    ) -> &native_framework_resources::themed_resource_cache::ThemedResourceCache<
        Vec<(u32, bool)>,
        WeakColorStateList,
    > {
        match self {
            Self::System(value) => &value.color_cache,
            Self::Package(value) => &value.color_cache,
        }
    }
    fn preloading(&self) -> bool {
        match self {
            Self::System(value) => value.preloading.load(Ordering::Relaxed),
            Self::Package(_) => false,
        }
    }
    fn load(
        &self,
        value: &ResolvedResourceValue,
        theme: Option<&Theme>,
    ) -> Result<ColorStateList, PackageResourcesError> {
        let key = value.cache_key();
        let changes = native_activity_info_config::from_native(value.changing_configurations());
        let preloaded = || {
            PRELOADED
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&key)
                .cloned()
        };
        // Inline colors do not receive ComplexColor's base configuration mask or Theme work.
        if (0x1c..=0x1f).contains(&value.data_type()) {
            if let Some(color) = preloaded() {
                return Ok(color);
            }
            let color = ColorStateList::value_of(value.data());
            if let Self::System(resources) = self {
                if self.preloading()
                    && resources.verify_preload_config(
                        changes,
                        0,
                        value.resolved_resource_id(),
                        "color",
                    )
                {
                    PRELOADED
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .insert(key, color.clone());
                }
            }
            return Ok(color);
        }
        let lookup_key = theme.map(Theme::key);
        if let Some(color) = self
            .cache()
            .get(key, lookup_key.as_ref(), WeakColorStateList::upgrade)
        {
            return factory_instance(color, theme);
        }
        let generation = self.cache().generation();
        let color = if let Some(color) = preloaded() {
            factory_instance(color, theme)?
        } else {
            // Opening uses the exact selected cookie/string/id retained in the TypedValue,
            // not another resolution by resource ID or a substituted system source.
            let file = value.string_value().ok_or_else(|| {
                let message: Vec<u16> = format!("Can't convert to ComplexColor: type=0x{}",
                    value.data_type()).to_utf16_vec();
                PackageResourcesError::Original {
                    failure: native_throwable_sdk::unsupported_operation_message(Some(&message)),
                    not_found: false,
                    is_exception: true,
                }
            })?;
            let trace = super::system_drawable_resources::ResourceTrace::begin(file)
                .map_err(PackageResourcesError::Bridge)?;
            if !file.ends_with(".xml") {
                drop(trace);
                return Err(PackageResourcesError::NotFound(format!(
                    "File {} from drawable resource ID #0x{:x}: .xml extension required",
                    file,
                    value.requested_resource_id()
                )));
            }
            let result = (|| {
                let mut xml = value.open_compiled_xml()?;
                let loader = Loader { resources: self, theme };
                #[cfg(native_framework_libcore)]
                {
                    inflate_complex(&mut xml, |xml, attributes| loader.styled_attributes(xml, attributes),
                        |value| loader.load_color_state_list(value))
                }
                #[cfg(all(target_os = "android", not(native_framework_libcore)))]
                {
                    let mut loader = loader;
                    ColorStateList::inflate_with_owner(&mut xml, &mut loader, |parser, source| unsafe {
                        crate::native_color_state_list::inflate_complex_from_borrowed_source(parser, source)
                    })
                }
                #[cfg(not(target_os = "android"))]
                { ColorStateList::inflate(&mut xml, None, &mut { loader }).map(Some) }
            })();
            // Original ComplexColor catch ends the trace before constructing its cause.
            drop(trace);
            #[cfg(target_os = "android")]
            let result = result.map_err(|error| super::system_drawable_resources::complex_failure(
                format!("File {file} from ComplexColor resource ID #0x{:x}", value.requested_resource_id()), error));
            result?.ok_or_else(|| PackageResourcesError::NotFound(format!(
                "Can't find ColorStateList from drawable resource ID #0x{:x}", value.requested_resource_id())))?
        };
        color.set_base_changing_configurations(changes);
        if let Self::System(resources) = self {
            if self.preloading() {
                if resources.verify_preload_config(
                    color.changing_configurations(),
                    0,
                    value.resolved_resource_id(),
                    "color",
                ) {
                    PRELOADED
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .insert(key, color.clone());
                }
                return Ok(color);
            }
        }
        // Original cache.put is protected by this ResourcesImpl.mAccessLock and uses a fresh
        // ThemeKey at insertion. A concurrent configuration update invalidates generation.
        let put_key = theme.map(Theme::key);
        match self {
            Self::System(resources) => {
                let _access = resources.access.lock().unwrap();
                self.cache()
                    .put(key, put_key.as_ref(), generation, true, || {
                        color.downgrade()
                    });
            }
            Self::Package(resources) => {
                let _access = resources.access.lock().unwrap();
                self.cache()
                    .put(key, put_key.as_ref(), generation, true, || {
                        color.downgrade()
                    });
            }
        }
        Ok(color)
    }
}

struct Loader<'a, 'b> {
    resources: &'a ResourcesImpl<'b>,
    theme: Option<&'a Theme>,
}
impl Loader<'_, '_> {
    fn styled_attributes(
        &self,
        xml: &mut CompiledResourceXml,
        attributes: &[u32],
    ) -> Result<Vec<StyledResourceValue>, PackageResourcesError> {
        match self.theme {
            Some(theme) => theme.xml_attributes(xml, attributes),
            None => xml.unthemed_attributes(attributes),
        }
    }
    fn load_color_state_list(
        &self,
        value: &StyledResourceValue,
    ) -> Result<ColorStateList, PackageResourcesError> {
        match self.theme {
            Some(theme) => {
                load_color_state_list(theme.parent(), &value.as_resolved_value(), Some(theme))
            }
            None => self.resources.load(&value.as_resolved_value(), None),
        }
    }
}

#[cfg(not(native_framework_libcore))]
impl ColorStateListLoader for Loader<'_, '_> {
    fn styled_attributes(
        &mut self,
        xml: &mut CompiledResourceXml,
        attributes: &[u32],
    ) -> Result<Vec<StyledResourceValue>, PackageResourcesError> {
        Loader::styled_attributes(self, xml, attributes)
    }

    fn load_color_state_list(
        &mut self,
        value: &StyledResourceValue,
    ) -> Result<ColorStateList, PackageResourcesError> {
        Loader::load_color_state_list(self, value)
    }
}
