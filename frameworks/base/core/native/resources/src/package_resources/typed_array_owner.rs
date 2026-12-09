// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Resources.obtainTypedArray: the transient value remains in this shared Resources image.
//! Java array pooling is not retained; AssetManager, Resources and metrics references are.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::*;
use native_framework_resources::{resource_array::{self, RawArray}, typed_array, typed_value};
use std::sync::atomic::{AtomicBool, Ordering};
enum Metrics {
    System(Arc<super::super::SystemResources>),
    Package(Arc<PackageImpl>),
}
impl Metrics {
    fn read(&self) -> DisplayMetrics {
        match self {
            Self::System(value) => { let state = value.access.lock().unwrap();
                state.metrics.snapshot() },
            Self::Package(value) => {
                let access = value.access.lock().unwrap();
                access.configuration.metrics.snapshot()
            }
        }
    }
}
pub(crate) struct Array {
    _resources: Option<Arc<PackageResource>>,
    assets: ResourceAssets,
    metrics: Metrics,
    raw: RawArray,
    recycled: AtomicBool,
}
impl Array {
    pub(super) fn obtain(resources: &ResourceReader<'_>, id: u32) -> Result<Self, PackageResourcesError> {
        let original_impl_assets = resources.assets()?;
        let size = original_impl_assets.resource_array_size(id)?;
        if size < 0 { return Err(PackageResourcesError::NotFound(format!("Array resource ID #0x{id:x}"))); }
        // TypedArray.obtain resets assets and metrics from Resources before reading array
        // slots from the initially captured impl. These lookups may observe a replacement.
        let assets = resources.assets()?;
        let metrics = match resources.0 {
            Some(resources) => Metrics::Package(resources.color_implementation()),
            None => Metrics::System(ensure_system().map_err(super::super::original_resource_error)?),
        };
        let raw = resource_array::read(&original_impl_assets, id)?;
        let resource = resources.0.map(|value| unsafe {
            super::resource_reference(std::ptr::from_ref(value).cast())
        });
        Ok(Self { _resources: resource,
            assets, metrics, raw, recycled: AtomicBool::new(false) })
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn length(&self) -> Result<i32, PackageResourcesError> {
        self.scalar(0, 0, 0)
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn boolean(&self, index: i32, fallback: bool) -> Result<bool, PackageResourcesError> {
        self.scalar(1, index, i32::from(fallback)).map(|value| value != 0)
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn dimension(&self, index: i32, fallback: i32) -> Result<i32, PackageResourcesError> {
        self.scalar(2, index, fallback)
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn resource_id(&self, index: i32, fallback: i32) -> Result<i32, PackageResourcesError> {
        self.scalar(3, index, fallback)
    }

    pub(crate) fn string(&self, index: i32) -> Result<Option<String>, PackageResourcesError> {
        self.check_live()?;
        let row = self.row(index)?;
        if row[0] == 0 { return Ok(None); }
        self.coerced_string(row)
    }
    fn row(&self, index: i32) -> Result<&[u32; 7], PackageResourcesError> {
        // Java multiplies the supplied int before indexing its flat data array.
        let flat = index.wrapping_mul(7);
        self.raw.rows.get((flat / 7) as usize).filter(|_| flat >= 0).ok_or_else(|| original(
            native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("length={}; index={flat}", self.raw.rows.len() * 7).to_utf16_vec()))))
    }
    fn check_live(&self) -> Result<(), PackageResourcesError> {
        if self.recycled.load(Ordering::Relaxed) {
            return Err(original(native_throwable_sdk::runtime_exception_message(Some(
                &"Cannot make calls to a recycled instance!".to_utf16_vec()))));
        }
        Ok(())
    }
    fn coerced_string(&self, row: &[u32; 7]) -> Result<Option<String>, PackageResourcesError> {
        if row[0] == 3 { return resource_array::string(&self.assets, row).map(Some); }
        typed_value::coerce_to_string(row[0] as u8, row[1]).map_err(|cause| match cause {
            typed_value::CoercionError::InvalidComplexUnit { unit, unit_count } => original(
                native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={unit_count}; index={unit}").to_utf16_vec()))),
        })
    }
    fn scalar(&self, operation: i32, index: i32, fallback: i32) -> Result<i32, PackageResourcesError> {
        if operation == 0 { self.check_live()?; return Ok(self.raw.length); }
        if operation == 5 {
            // Selected owners call recycle once and then release their last object
            // reference. Release/Drop itself does not manufacture this Java call.
            self.check_live()?;
            self.recycled.store(true, Ordering::Relaxed);
            return Ok(0);
        }
        self.check_live()?;
        let row = self.row(index)?;
        let value = typed_array::AttributeValue { data_type: row[0], data: row[1], native_configurations: row[4] };
        match operation {
            1 => typed_array::get_boolean(value, fallback != 0).map(i32::from),
            2 => typed_array::get_dimension_pixel_size(value, fallback, |unit, value| {
                let metrics = self.metrics.read();
                Ok(super::super::typed_value::apply_dimension_value(unit, value, &metrics))
            }),
            3 => Ok(if row[0] != 0 && row[3] != 0 { row[3] as i32 } else { fallback }),
            4 => match row[0] {
                0 => Ok(fallback),
                0x10..=0x1f => Ok(row[1] as i32),
                _ => {
                    // getValueAt loads strings, but does not coerce non-strings.
                    // StrictMode runs before coerceToString, including a later
                    // invalid-unit exception. Preserve that already-recorded state.
                    let value = if row[0] == 3 { Some(resource_array::string(&self.assets, row)?) } else { None };
                    let detail = typed_value::describe(row[0], row[1],
                        if row[0] == 3 { value.as_deref() } else { None }, row[2] as i32, row[3]);
                    crate::native_strictmode_runtime::NativeStrictMode::note_resource_mismatch(detail)
                        .map_err(|error| original(error.into_callback_failure()))?;
                    let value = if row[0] == 3 { value } else { self.coerced_string(row)? };
                    let units = value.as_ref().map(|value| value.to_utf16_vec());
                    crate::native_xml_utils_value::convert_value_to_int_classified(units.as_deref(), fallback)
                        .map_err(original)
                }
            },
            6 => Ok(row[0] as i32),
            7 => Ok(if row[0] == 2 { row[1] as i32 } else { fallback }),
            8 => typed_array::get_color(value, fallback as u32, || {
                let selected = self.assets.resolve_resource(row[3], 0, true)?;
                let color = if let Some(resources) = self._resources.as_ref() {
                    super::super::complex_color_resources::load_color_state_list(
                        &super::super::resource_theme::ParentResources::Package(resources.clone()),
                        &selected, None)?
                } else {
                    ensure_system().map_err(super::super::original_resource_error)?.load_color(&selected)?
                };
                Ok(color.default_color())
            }).map(|color| color as i32),
            _ => unreachable!("paired TypedArray scalar operation"),
        }
    }
}
fn original(failure: native_handler_runtime::CallbackFailure) -> PackageResourcesError {
    // A public exception constructor may itself fail with an Error. Preserve its
    // actual readout rather than declaring every returned carrier an Exception.
    let is_exception = native_throwable_sdk::borrowed_readout(&failure).map_or(false, |readout|
        !readout.context.is_null() && !readout.operations.java_error
            && !readout.operations.thread_death && readout.operations.runtime_exception);
    PackageResourcesError::Original { failure, not_found: false, is_exception }
}
/// # Safety
/// Optional live Resources handle; all output/error storage is writable.
// API: M:android.content.res.Resources#obtainTypedArray(int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_obtain_typed_array(handle: *const c_void, id: u32,
    output: *mut *mut c_void, failure: *const ReadFailure) -> i32 {
    scalar_read(ResourceReader::from_handle(handle).typed_array(id)
        .map(|array| Box::into_raw(Box::new(array)).cast()), output, failure)
}
/// # Safety
/// Consumes the array exactly once. No array handle may be used afterwards.
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_release(array: *mut c_void) {
    drop(Box::from_raw(array.cast::<Array>()));
}
/// # Safety
/// Borrowed array and writable result/error buffers; selected index is a Java int.
// API: M:android.content.res.TypedArray#getInt(int,int), M:android.content.res.TypedArray#getType(int), M:android.content.res.TypedArray#getThemeAttributeId(int,int), M:android.content.res.TypedArray#getColor(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_scalar(array: *const c_void, operation: i32,
    index: i32, fallback: i32, output: *mut i32, failure: *const ReadFailure) -> i32 {
    scalar_read((*array.cast::<Array>()).scalar(operation, index, fallback), output, failure)
}
/// # Safety
/// Array and synchronous callback/error receivers remain live for the entire call.
// API: M:android.content.res.TypedArray#getString(int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_string(array: *const c_void, index: i32,
    receive: unsafe extern "C" fn(*mut c_void, bool, *const u8, usize), context: *mut c_void,
    failure: *const ReadFailure) -> i32 {
    let array = &*array.cast::<Array>();
    let result = array.string(index);
    let mut value = None;
    let status = scalar_read(result, &mut value, failure);
    if status == 0 { match value { Some(value) => receive(context, true, value.as_ptr(), value.len()),
        None => receive(context, false, std::ptr::null(), 0) } }
    status
}
