// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ColorStateList resource callbacks; all parser policy executes in the ColorStateList DSO.
use super::color_state_list_abi::{NativeColorAttribute, NativeColorInflationSource};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(not(native_framework_libcore))]
use super::ColorStateList;
#[cfg(native_framework_libcore)]
use native_color_state_list_client::ColorStateList;
use native_framework_resources::{
    CompiledResourceXml, PackageResourcesError, StyledResourceValue, SystemContextThemeGeneration,
};
use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;

#[cfg(all(not(native_framework_libcore), not(target_os = "android")))]
extern "C" {
    fn native_color_state_list_inflate(
        parser: *mut c_void,
        source: *const NativeColorInflationSource,
        error: *mut c_char,
        capacity: usize,
    ) -> *mut c_void;
}

/// ResourcesImpl supplies recursive complex-color loading, retaining its own cache authority.
pub trait ColorStateListLoader {
    /// Original Resources.obtainAttributes at the current XML item. The default preserves
    /// the old null-Theme path; a retained Resources.Theme supplies its own exact source.
    fn styled_attributes(
        &mut self,
        xml: &mut CompiledResourceXml,
        attributes: &[u32],
    ) -> Result<Vec<StyledResourceValue>, PackageResourcesError> {
        xml.unthemed_attributes(attributes)
    }

    /// Loads the exact styled value, including its asset cookie and selected resource ID.
    fn load_color_state_list(
        &mut self,
        value: &StyledResourceValue,
    ) -> Result<ColorStateList, PackageResourcesError>;
}

struct Inflation<'a> {
    xml: &'a mut CompiledResourceXml,
    theme: Option<&'a SystemContextThemeGeneration>,
    loader: &'a mut dyn ColorStateListLoader,
    attributes: Vec<StyledResourceValue>,
    failure: Option<PackageResourcesError>,
}

unsafe fn call<T>(
    error: *mut c_char,
    capacity: usize,
    run: impl FnOnce() -> Result<T, PackageResourcesError>,
) -> Option<T> {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|_| {
        Err(PackageResourcesError::Bridge(
            "ColorStateList resource callback panicked".to_owned(),
        ))
    });
    match result {
        Ok(value) => Some(value),
        Err(cause) => {
            if !error.is_null() && capacity > 0 {
                let message = cause.to_string();
                let count = message.len().min(capacity - 1);
                std::ptr::copy_nonoverlapping(message.as_ptr(), error.cast::<u8>(), count);
                *error.add(count) = 0;
            }
            None
        }
    }
}

unsafe extern "C" fn read_attributes(
    context: *mut c_void,
    attributes: *const u32,
    count: usize,
    output: *mut NativeColorAttribute,
    error: *mut c_char,
    capacity: usize,
) -> bool {
    call(error, capacity, || {
        let call = &mut *context.cast::<Inflation<'_>>();
        let ids = if count == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(attributes, count)
        };
        let values = match match call.theme {
            Some(theme) => call.xml.styled_attributes(theme, ids, 0, 0),
            None => call.loader.styled_attributes(call.xml, ids),
        } {
            Ok(values) => values,
            Err(cause) => {
                let message = cause.to_string();
                if call.failure.is_none() {
                    call.failure = Some(cause);
                }
                return Err(PackageResourcesError::Bridge(message));
            }
        };
        if values.len() != count {
            return Err(PackageResourcesError::Bridge(
                "ColorStateList attribute count mismatch".to_owned(),
            ));
        }
        for (index, value) in values.iter().enumerate() {
            output.add(index).write(NativeColorAttribute {
                data_type: u32::from(value.data_type()),
                data: value.data(),
                native_configurations: value.changing_configurations(),
            });
        }
        // Keep the exact selected values in their original Resources scope across getColor.
        call.attributes = values;
        Ok(())
    })
    .is_some()
}

unsafe extern "C" fn load_color(
    context: *mut c_void,
    index: usize,
    error: *mut c_char,
    capacity: usize,
) -> *mut c_void {
    call(error, capacity, || {
        let call = &mut *context.cast::<Inflation<'_>>();
        let value = call.attributes.get(index).ok_or_else(|| {
            PackageResourcesError::Bridge("ColorStateList attribute index out of bounds".to_owned())
        })?;
        match call.loader.load_color_state_list(value) {
            Ok(color) => Ok(color.into_native_handle()),
            Err(cause) => {
                let message = cause.to_string();
                if call.failure.is_none() {
                    call.failure = Some(cause);
                }
                Err(PackageResourcesError::Bridge(message))
            }
        }
    })
    .unwrap_or(std::ptr::null_mut())
}

#[cfg(not(native_framework_libcore))]
impl ColorStateList {
    /// Inflates through the original owner, using this ResourcesImpl's attribute/load callbacks.
    /// The XML cursor must still be before its root; this call does not close the caller's XML.
    #[cfg(not(target_os = "android"))]
    pub fn inflate(
        xml: &mut CompiledResourceXml,
        theme: Option<&SystemContextThemeGeneration>,
        loader: &mut dyn ColorStateListLoader,
    ) -> Result<Self, PackageResourcesError> {
        inflate_using(xml, theme, loader, false, |parser, source, error| unsafe {
            Ok(native_color_state_list_inflate(parser, source,
                error.as_mut_ptr(), error.len()))
        }).map(|value| value.expect("nonnull original ColorStateList API result"))
    }

    /// Same-platform ResourcesImpl invokes the original ColorStateList owner directly so
    /// actual parser errors are not reconstructed from the legacy bounded C diagnostic.
    /// Source remains the original synchronous C record, not an APP Rust object layout.
    pub fn inflate_with_owner(
        xml: &mut CompiledResourceXml,
        loader: &mut dyn ColorStateListLoader,
        owner: impl FnOnce(*mut c_void, *const c_void)
            -> Result<Option<*mut c_void>, PackageResourcesError>,
    ) -> Result<Option<Self>, PackageResourcesError> {
        inflate_with_owner(xml, loader, owner)
    }

}

/// Inflate using the parser and styled-values owned by this ResourcesImpl.
pub(crate) fn inflate_with_owner(
    xml: &mut CompiledResourceXml,
    loader: &mut dyn ColorStateListLoader,
    owner: impl FnOnce(*mut c_void, *const c_void)
        -> Result<Option<*mut c_void>, PackageResourcesError>,
) -> Result<Option<ColorStateList>, PackageResourcesError> {
    inflate_using(xml, None, loader, true,
        |parser, source, _| owner(parser, source.cast())
            .map(|value| value.unwrap_or(std::ptr::null_mut())))
}

fn inflate_using(
    xml: &mut CompiledResourceXml,
    theme: Option<&SystemContextThemeGeneration>,
    loader: &mut dyn ColorStateListLoader,
    nullable: bool,
    owner: impl FnOnce(*mut c_void, *const NativeColorInflationSource, &mut [c_char])
        -> Result<*mut c_void, PackageResourcesError>,
) -> Result<Option<ColorStateList>, PackageResourcesError> {
    // SAFETY: Native inflation borrows the cursor only for this call. Attribute callbacks
    // access the same cursor synchronously while the native traversal is suspended.
    unsafe {
        xml.with_native_parser(|parser, xml| {
            let mut context = Inflation {
                xml,
                theme,
                loader,
                attributes: Vec::new(),
                failure: None,
            };
            let source = NativeColorInflationSource {
                context: (&mut context as *mut Inflation<'_>).cast(),
                read_attributes,
                load_color,
            };
            let mut error = [0 as c_char; 512];
            let handle = owner(parser, &source, &mut error).map_err(|error| {
                context.failure.take().unwrap_or(error)
            })?;
            let Some(handle) = NonNull::new(handle) else {
                if let Some(cause) = context.failure.take() {
                    return Err(cause);
                }
                if nullable { return Ok(None) }
                return Err(PackageResourcesError::Bridge(
                    CStr::from_ptr(error.as_ptr())
                        .to_string_lossy()
                        .into_owned(),
                ));
            };
            // Adopt before the outer source-currentness check, so a stale result releases it.
            Ok(Some(ColorStateList::from_native_handle(handle)))
        })
    }
}
