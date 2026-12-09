// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Resources.Theme and ThemeImpl in the same shared Resources image as their parent Resources.
#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_sdk;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ensure_system, package_resources, report_error, SystemResources};
use native_framework_resources::{CompiledResourceXml, PackageResourcesError, ResourceAssets,
    StyledResourceValue};
use parking_lot::ReentrantMutex;
use std::cell::RefCell;
use std::ffi::{c_char, c_void};
use std::ptr::NonNull;
use std::sync::{Arc, Weak};

extern "C" {
    fn native_resource_theme_create(manager: *mut c_void,
        set_to: *mut Option<NativeThemeSetTo>,
        diagnostic: *mut NativeThemeDiagnosticFacts,
        attribute_value: *mut Option<NativeThemeAttributeValue>) -> *mut c_void;
    fn native_resource_theme_destroy(theme: *mut c_void);
    fn native_resource_theme_changing_configurations(theme: *mut c_void) -> u32;
    fn native_resource_theme_apply(manager: *mut c_void, theme: *mut c_void, style: u32, force: bool);
    fn native_resource_theme_rebase(manager: *mut c_void, theme: *mut c_void,
        styles: *const u32, force: *const u8, count: usize);
    fn native_resource_theme_apply_style_null(theme: *mut c_void, def_style_attribute: u32,
        def_style_resource: u32, base_values: *const u32, base_value_count: usize,
        requested_attributes: *const u32, requested_attribute_count: usize,
        output_values: *mut StyledValue, error: *mut c_char, capacity: usize) -> bool;
    fn native_resource_theme_apply_style_xml(theme: *mut c_void, xml: *mut c_void,
        def_style_attribute: u32, def_style_resource: u32, requested_attributes: *const u32,
        requested_attribute_count: usize, output_values: *mut StyledValue, error: *mut c_char,
        capacity: usize) -> bool;
    fn native_resource_manager_get_string(manager: *const c_void, cookie: i32, index: u32,
        callback: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool, context: *mut c_void,
        error: *mut c_char, capacity: usize) -> bool;
}

/// One styled attribute row copied from AOSP AttributeResolution's STYLE_* columns.
#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(dead_code)]
pub struct StyledValue {
    data_type: u32,
    data: u32,
    cookie: u32,
    resource_id: u32,
    changing_configurations: u32,
    density: u32,
    source_resource_id: u32,
}

#[cfg(all(target_os = "android", native_framework_libcore))]
#[path = "xml_typed_array.rs"]
mod xml_typed_array;
#[cfg(all(target_os = "android", native_framework_libcore))]
pub(crate) use xml_typed_array::XmlTypedArray;

type NativeThemeSetTo = unsafe extern "C" fn(*mut c_void, *mut c_void,
    *mut c_void, *const c_void);
#[cfg(target_os = "android")]
#[repr(C)]
struct NativeThemeAttributeFields {
    data_type: u32,
    asset_cookie: i32,
    data: u32,
    resource_id: u32,
    changing_configurations: u32,
    density: u16,
}
type NativeThemeAttributeValue = unsafe extern "C" fn(*mut c_void, *mut c_void, u32, bool,
    *mut c_void) -> bool;

type NativeThemeNameReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool);
type NativeThemeName = unsafe extern "C" fn(*mut c_void, u32,
    NativeThemeNameReceiver, *mut c_void);
type NativeThemeStringQuery = unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool;
type NativeThemeWithManager = unsafe extern "C" fn(*mut c_void, *mut c_void,
    NativeThemeStringQuery) -> *mut c_void;
type NativeThemeAppendThemes = unsafe extern "C" fn(*mut c_void,
    NativeThemeNameReceiver, *mut c_void) -> *mut c_void;
type NativeThemeToString = unsafe extern "C" fn(*mut c_void,
    unsafe extern "C" fn(*mut c_void) -> u32, NativeThemeWithManager,
    NativeThemeAppendThemes, NativeThemeNameReceiver, *mut c_void,
    *mut u32, *mut *mut c_void) -> bool;

/// Resident facts used only by the original Theme/Object.toString implementation. Names
/// use the original nullable String units; no manager/theme layout crosses this boundary.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NativeThemeDiagnosticFacts {
    to_string: Option<NativeThemeToString>,
    name: Option<NativeThemeName>,
}
impl NativeThemeDiagnosticFacts {
    fn complete(&self) -> bool {
        self.to_string.is_some() && self.name.is_some()
    }
}

struct NativeTheme(NonNull<c_void>, NativeThemeSetTo, NativeThemeDiagnosticFacts,
    Option<NativeThemeAttributeValue>);
// Theme.mLock serializes every access; its retained AssetManager has its own original lock.
unsafe impl Send for NativeTheme {}
impl Drop for NativeTheme {
    fn drop(&mut self) { unsafe { native_resource_theme_destroy(self.0.as_ptr()) } }
}

struct ThemeState {
    // Destruction order matters: delete the native Theme before releasing its AssetManager.
    native: NativeTheme,
    assets: ResourceAssets,
    style_id: u32,
    key: Vec<(u32, bool)>,
    key_hash: i32,
}

#[derive(Clone)]
pub(crate) enum ParentResources {
    System(Arc<SystemResources>),
    Package(Arc<package_resources::PackageResource>),
}

// SAFETY: Both original Resources owners satisfy the bounds checked below.
// Their caches and child Themes can refer back to this same owner enum.
#[cfg(native_framework_libcore)]
unsafe impl Send for ParentResources {}
#[cfg(native_framework_libcore)]
unsafe impl Sync for ParentResources {}

#[cfg(native_framework_libcore)]
const _: fn(ParentResources) = |resources| {
    fn assert_shared<T: Send + Sync>(_: T) {}
    match resources {
        ParentResources::System(resources) => assert_shared(resources),
        ParentResources::Package(resources) => assert_shared(resources),
    }
};

impl ParentResources {
    pub(super) fn assets(&self) -> ResourceAssets {
        match self {
            Self::System(value) => value.assets.clone().into(),
            Self::Package(value) => value.assets(),
        }
    }
    fn references(&self) -> &ThemeReferences {
        match self {
            Self::System(value) => &value.themes,
            Self::Package(value) => &value.themes,
        }
    }
}

pub(crate) struct Theme {
    state: ReentrantMutex<RefCell<ThemeState>>,
    // Theme is an inner Resources object: retain its parent, which holds only weak Themes.
    parent: ParentResources,
}

impl Theme {
    // Same-platform borrow of this original Arc allocation. The private constructor and
    // existing SDK re-adoption establish its resident operations; no APP layout is read.
    pub(super) fn sdk_reference(&self) -> native_system_resources_client::Theme {
        let data = (self as *const Self).cast();
        unsafe {
            retain_theme_object(data);
            let object = native_application_abi::Reference::from_class_parts(
                data, retain_theme_object, release_theme_object, native_application_abi::ReferenceClass::RESOURCES_THEME);
            native_system_resources_client::Theme::from_reference(object).unwrap_or_else(|_| {
                unreachable!("Resources.Theme issues its own checked owner class")
            })
        }
    }
}

#[derive(Default)]
pub(super) struct ThemeReferences {
    values: ReentrantMutex<RefCell<Vec<Weak<Theme>>>>,
}
impl ThemeReferences {
    fn cleanup(values: &mut Vec<Weak<Theme>>) {
        // API 34 nextPowerOf2 uses RIGHT shift. Over Java ArrayList's size range its result
        // clamps to MIN_THEME_REFS_FLUSH_SIZE (32); do not silently repair that original bug.
        if values.len() > 32 { values.retain(|value| value.strong_count() != 0); }
    }
    pub(super) fn rebase(&self, assets: &ResourceAssets)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let monitor = self.values.lock();
        let references = {
            let mut values = monitor.borrow_mut();
            Self::cleanup(&mut values);
            values.clone()
        };
        for reference in references {
            if let Some(theme) = reference.upgrade() { theme.rebase(assets)?; }
        }
        Ok(())
    }
}

enum TypedArrayMetrics {
    System(Arc<SystemResources>),
    Package(Arc<package_resources::PackageImpl>),
}

#[derive(Default)]
#[cfg(target_os = "android")]
// The original reusable TypedValue also retains density/config/source fields for its
// other getters, whose public object projection is not expanded by getDrawable alone.
#[allow(dead_code)]
struct TypedArrayValue {
    data_type: u32,
    data: u32,
    asset_cookie: i32,
    resource_id: u32,
    changing_configurations: u32,
    density: u32,
    string: Option<String>,
    // Actual original CharSequence field. The String above is only the old
    // diagnostic/path projection, not the field's identity or span storage.
    text: Option<crate::native_spannable::TextRef>,
    source_resource_id: u32,
}

/// References captured by TypedArray.obtain, not another ResourcesImpl or metrics cache.
/// Keeping the original Impl is necessary when Resources later replaces mResourcesImpl.
pub(super) struct TypedArraySource {
    assets: ResourceAssets,
    // The original TypedArray.mXml receiver. This owns the same Parser object,
    // not an obtain-time string copy or another StringBlock/cache.
    #[cfg(target_os = "android")]
    xml: Option<native_application_abi::Reference>,
    metrics: TypedArrayMetrics,
    // TypedArray.mResources is the original Resources wrapper, distinct from the
    // obtain-time metrics/Assets. getDrawable observes its then-current ResourcesImpl.
    #[cfg(target_os = "android")]
    resources: ParentResources,
    // The array's original private mValue. A failed loadStringValueAt leaves its
    // preceding six assignments committed and does not overwrite string/source ID.
    #[cfg(target_os = "android")]
    value: std::sync::Mutex<TypedArrayValue>,
}
impl TypedArraySource {
    #[cfg(target_os = "android")]
    pub(super) fn with_xml(mut self, xml: native_application_abi::Reference) -> Self {
        self.xml = Some(xml);
        self
    }
    #[cfg(target_os = "android")]
    fn text(&self, cookie: i32, index: u32)
        -> Result<Option<crate::native_spannable::TextLease>, native_handler_runtime::CallbackFailure> {
        if cookie >= 0 { return super::rich_text::pool_text(&self.assets, cookie, index); }
        match &self.xml {
            Some(xml) => unsafe { super::resource_xml::pooled_text(xml.as_ptr(), index) },
            None => Ok(None),
        }
    }
    #[cfg(target_os = "android")]
    fn current_value(&self) -> StyledValue {
        let selected = self.value.lock().unwrap_or_else(|error| error.into_inner());
        StyledValue { data_type: selected.data_type, data: selected.data,
            cookie: if selected.asset_cookie < 0 { u32::MAX }
                else { selected.asset_cookie.wrapping_sub(1) as u32 },
            resource_id: selected.resource_id,
            changing_configurations: native_activity_info_config::to_native(selected.changing_configurations),
            density: selected.density, source_resource_id: selected.source_resource_id }
    }

    #[cfg(target_os = "android")]
    fn load_reusable_value(&self, value: StyledValue, _xml_string: *const u8,
        _xml_string_length: usize, _xml_string_present: bool, _xml_string_failed: bool)
        -> Result<Option<Option<String>>, PackageResourcesError> {
        if value.data_type == 0 { return Ok(None); }
        {
            let mut selected = self.value.lock().unwrap_or_else(|error| error.into_inner());
            selected.data_type = value.data_type;
            selected.data = value.data;
            selected.asset_cookie = if value.cookie == u32::MAX { -1 }
                else { (value.cookie as i32).wrapping_add(1) };
            selected.resource_id = value.resource_id;
            selected.changing_configurations =
                native_activity_info_config::from_native(value.changing_configurations);
            selected.density = value.density;
        }
        let text = if value.data_type == 3 {
            self.text(value.cookie as i32, value.data).map_err(super::original_resource_error)?
        } else { None };
        let old = {
            let mut selected = self.value.lock().unwrap_or_else(|error| error.into_inner());
            let previous = std::mem::replace(&mut selected.text,
                text.as_ref().map(crate::native_spannable::TextLease::resident));
            selected.source_resource_id = value.source_resource_id;
            previous
        };
        drop(old);
        let string = text.as_ref().map(|text| text.text().to_utf16()
            .map(|units| String::from_utf16_lossy(&units))
            .map_err(|cause| super::original_resource_error(cause))).transpose()?;
        self.value.lock().unwrap_or_else(|error| error.into_inner()).string = string.clone();
        Ok(Some(string))
    }

    pub(super) fn capture(resources: &ParentResources) -> Self {
        // Original obtain resets mAssets first, then mMetrics in a separate Resources read.
        let assets = resources.assets();
        let metrics = match resources {
            ParentResources::System(resources) => TypedArrayMetrics::System(resources.clone()),
            ParentResources::Package(resources) =>
                TypedArrayMetrics::Package(resources.color_implementation()),
        };
        Self { assets, metrics,
            #[cfg(target_os = "android")]
            xml: None,
            #[cfg(target_os = "android")]
            resources: resources.clone(),
            #[cfg(target_os = "android")]
            value: std::sync::Mutex::new(TypedArrayValue::default()) }
    }

    fn dimension(&self, data: u32) -> Result<f32, PackageResourcesError> {
        let metrics = match &self.metrics {
            TypedArrayMetrics::System(resources) => {
                let access = resources.access.lock().unwrap();
                access.metrics.snapshot()
            }
            TypedArrayMetrics::Package(implementation) => {
                let access = implementation.access.lock().unwrap();
                access.configuration.metrics.snapshot()
            }
        };
        // The snapshot retains the same converter; conversion is outside mAccessLock.
        Ok(super::typed_value::apply_dimension_value(data & 0xf,
            native_framework_resources::typed_value::complex_to_float(data), &metrics))
    }

    fn string_option(&self, cookie: i32, index: u32) -> Result<Option<String>, PackageResourcesError> {
        #[cfg(target_os = "android")]
        {
            self.text(cookie, index).and_then(|text| text.map(|text|
                text.text().to_utf16().map(|units| String::from_utf16_lossy(&units))).transpose())
                .map_err(super::original_resource_error)
        }
        #[cfg(not(target_os = "android"))]
        { self.string(cookie, index).map(Some) }
    }

    #[cfg(not(target_os = "android"))]
    fn string(&self, cookie: i32, index: u32) -> Result<String, PackageResourcesError> {
        // API: M:android.content.res.TypedArray#getInt(int,int)
        unsafe extern "C" fn receive(context: *mut c_void, value: *const c_char) -> bool {
            if value.is_null() { return false; }
            *context.cast::<Option<String>>() = Some(
                std::ffi::CStr::from_ptr(value).to_string_lossy().into_owned());
            true
        }
        let mut result = None;
        self.pooled_string(cookie, index, receive, (&mut result as *mut Option<String>).cast())?;
        result.ok_or_else(|| PackageResourcesError::Bridge(
            "TypedArray pooled string producer omitted its result".to_owned()))
    }

    fn pooled_string(&self, cookie: i32, index: u32,
        callback: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool,
        context: *mut c_void) -> Result<(), PackageResourcesError> {
        #[cfg(target_os = "android")]
        {
            let string = self.string_option(cookie, index)?.ok_or_else(|| super::original_resource_error(
                native_throwable_sdk::null_pointer_failure()))?;
            // Only the old String-only C receiver uses this existing UTF-8/NUL
            // projection. The real rich/getString UTF-16 paths do not pass it.
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(string.len().saturating_add(1)).map_err(|_| super::original_resource_error(
                native_throwable_sdk::out_of_memory_failure()))?;
            bytes.extend_from_slice(string.as_bytes());
            bytes.push(0);
            if unsafe { callback(context, bytes.as_ptr().cast()) } { Ok(()) }
            else { Err(PackageResourcesError::Bridge("TypedArray pooled string callback rejected value".to_owned())) }
        }
        #[cfg(not(target_os = "android"))]
        {
        unsafe { self.assets.with_live_asset_manager(|manager| {
            let mut error = [0 as c_char; 512];
            if native_resource_manager_get_string(manager, cookie, index, callback,
                context, error.as_mut_ptr(), error.len()) {
                Ok(())
            } else { Err(PackageResourcesError::Bridge(
                std::ffi::CStr::from_ptr(error.as_ptr()).to_string_lossy().into_owned())) }
        }) }
        }
    }
}

// Original obtainStyledAttributes returns a TypedArray which retains these exact original
// Assets/metrics references. The SDK only transports this lease; it never reads Arc layout.
// API: M:android.content.res.Resources.Theme#obtainStyledAttributes(android.util.AttributeSet,int[],int,int)
unsafe extern "C" fn retain_typed_array_source(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<TypedArraySource>());
}
// API: M:android.content.res.Resources.Theme#obtainStyledAttributes(android.util.AttributeSet,int[],int,int)
unsafe extern "C" fn release_typed_array_source(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<TypedArraySource>()));
}
pub(super) fn typed_array_source_reference(source: TypedArraySource) -> native_application_abi::Reference {
    unsafe { native_application_abi::Reference::from_raw_parts( Arc::into_raw(Arc::new(source)).cast(),
        retain_typed_array_source, release_typed_array_source ) }
}

impl Theme {
    fn styled_dimension(&self, source: &TypedArraySource, value: StyledValue,
        index: i32, fallback: f32) -> Result<f32, ThemeColorFailure> {
        match value.data_type {
            0 => Ok(fallback),
            5 => source.dimension(value.data).map_err(ThemeColorFailure::Resource),
            kind => {
                let mut message = if kind == 2 {
                    format!("Failed to resolve attribute at index {index}: {}",
                        typed_value_string(value)).to_utf16_vec()
                } else {
                    format!("Can't convert value at index {index} to dimension: type=0x{kind:x}")
                        .to_utf16_vec()
                };
                append(&mut message, ", theme=");
                message.extend(self.to_string_units()?);
                Err(ThemeColorFailure::Original(
                    native_throwable_sdk::unsupported_operation_message(Some(&message))))
            }
        }
    }

    fn scalar_string(source: Option<&TypedArraySource>, value: StyledValue,
        xml_string: Option<&str>) -> Result<Option<String>, ThemeColorFailure> {
        match source {
            Some(source) => {
                #[cfg(target_os = "android")]
                { source.load_reusable_value(value, std::ptr::null(), 0, false, false)
                    .map(|value| value.flatten()).map_err(ThemeColorFailure::Resource) }
                #[cfg(not(target_os = "android"))]
                { if value.data_type != 3 { Ok(None) } else if value.cookie != u32::MAX {
                    source.string_option(value.cookie as i32, value.data).map_err(ThemeColorFailure::Resource)
                } else { Ok(xml_string.map(str::to_owned)) } }
            },
            // Unthemed retrieveAttributes already loaded this true selected row's text;
            // null source does not manufacture a Theme, cookie or string-pool lookup.
            _ => Ok(if value.data_type == 3 { xml_string.map(str::to_owned) } else { None }),
        }
    }

    fn scalar_value(source: Option<&TypedArraySource>, value: StyledValue) -> StyledValue {
        #[cfg(target_os = "android")]
        { source.map_or(value, TypedArraySource::current_value) }
        #[cfg(not(target_os = "android"))]
        { let _ = source; value }
    }

    fn coerce_scalar(value: StyledValue, string: Option<&str>)
        -> Result<Option<String>, ThemeColorFailure> {
        if value.data_type == 3 { return Ok(string.map(str::to_owned)); }
        native_framework_resources::typed_value::coerce_to_string(value.data_type as u8, value.data)
            .map_err(|failure| ThemeColorFailure::Original(native_handler_runtime::CallbackFailure::new(failure)))
    }

    fn note_scalar_mismatch(value: StyledValue, string: Option<&str>) -> Result<(), ThemeColorFailure> {
        let cookie = if value.cookie == u32::MAX { -1 } else { value.cookie.wrapping_add(1) as i32 };
        let tag = native_framework_resources::typed_value::describe(
            value.data_type, value.data, string, cookie, value.resource_id);
        crate::native_strictmode_runtime::NativeStrictMode::note_resource_mismatch(tag)
            .map_err(|failure| ThemeColorFailure::Original(failure.into_callback_failure()))
    }

    fn integer(source: Option<&TypedArraySource>, value: StyledValue, xml_string: Option<&str>,
        fallback: i32) -> Result<i32, ThemeColorFailure> {
        match value.data_type {
            0 => Ok(fallback),
            0x10..=0x1f => Ok(value.data as i32),
            _ => {
                let string = Self::scalar_string(source, value, xml_string)?;
                let value = Self::scalar_value(source, value);
                Self::note_scalar_mismatch(value, string.as_deref())?;
                let coerced = Self::coerce_scalar(value, string.as_deref())?;
                let units = coerced.as_ref().map(|text| text.to_utf16_vec());
                crate::native_xml_utils_value::convert_value_to_int_classified(units.as_deref(), fallback)
                    .map_err(ThemeColorFailure::Original)
            }
        }
    }

    fn boolean(source: Option<&TypedArraySource>, value: StyledValue, xml_string: Option<&str>,
        fallback: bool) -> Result<bool, ThemeColorFailure> {
        match value.data_type {
            0 => Ok(fallback),
            0x10..=0x1f => Ok(value.data != 0),
            _ => {
                let string = Self::scalar_string(source, value, xml_string)?;
                let value = Self::scalar_value(source, value);
                Self::note_scalar_mismatch(value, string.as_deref())?;
                let coerced = Self::coerce_scalar(value, string.as_deref())?;
                Ok(coerced.as_deref().filter(|text| !text.is_empty()).map_or(fallback,
                    |text| matches!(text, "1" | "true" | "TRUE")))
            }
        }
    }

    fn floating(source: Option<&TypedArraySource>, value: StyledValue, xml_string: Option<&str>,
        fallback: f32) -> Result<f32, ThemeColorFailure> {
        match value.data_type {
            0 => Ok(fallback),
            4 => Ok(f32::from_bits(value.data)),
            0x10..=0x1f => Ok(value.data as i32 as f32),
            kind => {
                let string = Self::scalar_string(source, value, xml_string)?;
                let value = Self::scalar_value(source, value);
                // getFloat differs from getInt: coercion precedes the StrictMode note,
                // and null coercion throws the original bad-type RuntimeException.
                let coerced = Self::coerce_scalar(value, string.as_deref())?;
                let coerced = match coerced {
                    Some(value) => value,
                    None => return Err(ThemeColorFailure::Original(
                        native_throwable_sdk::runtime_exception_message(Some(
                            &format!("getFloat of bad type: 0x{kind:x}").to_utf16_vec())))),
                };
                Self::note_scalar_mismatch(value, string.as_deref())?;
                native_float_sdk::parse(&coerced).map_err(|failure| ThemeColorFailure::Original(
                    native_throwable_sdk::number_format_message(Some(
                        &failure.0.to_utf16_vec()))))
            }
        }
    }

    fn color(&self, source: &TypedArraySource, value: StyledValue, xml_string: Option<&str>, attribute_index: i32, fallback: i32)
        -> Result<i32, ThemeColorFailure> {
        match value.data_type {
            0 => Ok(fallback),
            0x10..=0x1f => Ok(value.data as i32),
            3 => {
                let string = Self::scalar_string(Some(source), value, xml_string)?;
                let value = Self::scalar_value(Some(source), value);
                let selected = self.styled_value(value, 0, string).as_resolved_value();
                super::complex_color_resources::load_color_state_list(
                    self.parent(), &selected, Some(self)).map(|color| color.default_color() as i32)
                    .map_err(ThemeColorFailure::Resource)
            }
            kind => {
                // The original String concatenation evaluates Theme.toString before the
                // UnsupportedOperationException constructor. A name/parent read failure
                // therefore escapes here without constructing a replacement UOE.
                let mut message = if kind == 2 {
                    format!("Failed to resolve attribute at index {attribute_index}: {}",
                        typed_value_string(value)).to_utf16_vec()
                } else {
                    format!("Can't convert value at index {attribute_index} to color: type=0x{kind:x}")
                        .to_utf16_vec()
                };
                append(&mut message, ", theme=");
                message.extend(self.to_string_units()?);
                Err(ThemeColorFailure::Original(
                    native_throwable_sdk::unsupported_operation_message(Some(&message))))
            }
        }
    }

    fn diagnostic(&self) -> NativeThemeDiagnosticFacts {
        self.state.lock().borrow().native.2
    }

    fn resource_name_units(&self, id: u32, operation: NativeThemeName)
        -> Result<Vec<u16>, PackageResourcesError> {
        // API: M:android.content.res.Resources#getResourceName(int)
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16,
            length: usize, present: bool) {
            let value = if !present { None }
                else if length == 0 { Some(Vec::new()) }
                else { Some(std::slice::from_raw_parts(text, length).to_vec()) };
            *context.cast::<Option<Option<Vec<u16>>>>() = Some(value);
        }
        let assets = self.parent.assets();
        let mut result: Option<Option<Vec<u16>>> = None;
        unsafe { assets.with_theme_diagnostic_manager(|manager| {
            operation(manager, id, receive, (&mut result as *mut Option<Option<Vec<u16>>>).cast());
            Ok(())
        })?; }
        match result {
            Some(Some(text)) => Ok(text),
            // This is the producer's actual null from GetResourceName, not a Bridge string
            // classified by the consumer. ResourcesImpl wraps that null with its true NFE.
            Some(None) => Err(PackageResourcesError::NotFound(format!(
                "Unable to find resource ID #0x{id:x}"))),
            None => Err(PackageResourcesError::Bridge(
                "Theme name producer omitted its nullable result".to_owned())),
        }
    }

    /// The original getTheme array, evaluated only after the inheritance-map queries.
    /// Its monitor stays held across the live reverse ThemeKey and all name reads.
    fn themes_units(&self) -> Result<Vec<u16>, PackageResourcesError> {
        let monitor = self.state.lock();
        let (key, name_operation) = {
            let state = monitor.borrow();
            (state.key.clone(), state.native.2.name.unwrap())
        };
        let mut output = vec![b'[' as u16];
        for (index, &(id, force)) in key.iter().rev().enumerate() {
            if index != 0 { append(&mut output, ", "); }
            let name = match self.resource_name_units(id, name_operation) {
                Ok(name) => name,
                // Original fallback is hex of the *output array index*, not the ID.
                Err(error @ PackageResourcesError::NotFound(_)) => {
                    // getResourceName's actual null constructs the original NFE before
                    // getTheme catches it. Preserve its capture/release even though only
                    // the original output-array index survives this particular catch.
                    let _caught = resource_callback_failure(error);
                    format!("{:x}", index * 2).to_utf16_vec()
                }
                Err(error) => return Err(error),
            };
            output.extend(name);
            append(&mut output, if force { ", forced" } else { ", not forced" });
        }
        output.push(b']' as u16);
        Ok(output)
    }

    /// Complete Resources.Theme override. Private parent/name traversal remains inside
    /// the one original API implementation; Rust callbacks only supply the original
    /// Theme/AssetManager monitors and getTheme at their actual evaluation points.
    fn to_string_units(&self) -> Result<Vec<u16>, ThemeColorFailure> {
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn applied_style(context: *mut c_void) -> u32 {
            (*context.cast::<Theme>()).state.lock().borrow().style_id
        }
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn with_manager(context: *mut c_void, query_context: *mut c_void,
            query: NativeThemeStringQuery) -> *mut c_void {
            let assets = (*context.cast::<Theme>()).parent.assets();
            match assets.with_theme_diagnostic_manager(|manager| {
                query(query_context, manager);
                Ok(())
            }) {
                Ok(()) => std::ptr::null_mut(),
                Err(error) => resource_callback_failure(error).into_owned_handle(),
            }
        }
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn append_themes(context: *mut c_void,
            emit: NativeThemeNameReceiver, output: *mut c_void) -> *mut c_void {
            match (*context.cast::<Theme>()).themes_units() {
                Ok(units) => {
                    emit(output, units.as_ptr(), units.len(), true);
                    std::ptr::null_mut()
                }
                Err(error) => resource_callback_failure(error).into_owned_handle(),
            }
        }
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(context: *mut c_void, text: *const u16,
            length: usize, present: bool) {
            *context.cast::<Option<Vec<u16>>>() = if !present { None }
                else if length == 0 { Some(Vec::new()) }
                else { Some(std::slice::from_raw_parts(text, length).to_vec()) };
        }
        let operation = self.diagnostic().to_string.unwrap();
        let mut output = None;
        let mut missing_id = 0;
        let mut failure = std::ptr::null_mut();
        let success = unsafe { operation((self as *const Self).cast_mut().cast(),
            applied_style, with_manager, append_themes, receive,
            (&mut output as *mut Option<Vec<u16>>).cast(), &mut missing_id, &mut failure) };
        if !failure.is_null() {
            return Err(ThemeColorFailure::Original(unsafe {
                native_handler_runtime::CallbackFailure::from_owned_handle(failure)
            }));
        }
        if !success {
            return Err(ThemeColorFailure::Original(resource_callback_failure(
                PackageResourcesError::NotFound(format!(
                    "Unable to find resource ID #0x{missing_id:x}")))));
        }
        output.ok_or_else(|| ThemeColorFailure::Resource(PackageResourcesError::Bridge(
            "Theme.toString producer omitted its result".to_owned())))
    }

    /// Original immutable ThemeKey snapshot for this ResourcesImpl cache lookup. It is
    /// not a Theme identity or a replacement cache owned by a consumer.
    pub(super) fn key(&self) -> Vec<(u32, bool)> {
        self.state.lock().borrow().key.clone()
    }

    pub(super) fn parent(&self) -> &ParentResources { &self.parent }

    /// Exact selected TypedArray row, bound to this very Theme's retained AssetManager.
    pub(super) fn styled_value(&self, value: StyledValue, attribute: u32,
        string: Option<String>) -> StyledResourceValue {
        let assets = self.state.lock().borrow().assets.clone();
        assets.styled_value(attribute, [value.data_type, value.data, value.cookie,
            value.resource_id, value.changing_configurations, value.density,
            value.source_resource_id], string)
    }

    /// ColorStateList's original themed obtainAttributes on its current item. The same
    /// Theme/AssetManager resolves the XML cursor; package and system XML use this single
    /// operation. No SystemContextThemeGeneration or null Theme stands in for it.
    pub(super) fn xml_attributes(&self, xml: &mut CompiledResourceXml, ids: &[u32])
        -> Result<Vec<StyledResourceValue>, PackageResourcesError> {
        let raw_attributes = xml.attributes()?;
        let mut values = vec![StyledValue::default(); ids.len()];
        unsafe { xml.with_native_parser(|parser, _| {
            let monitor = self.state.lock();
            let (assets, native) = {
                let state = monitor.borrow();
                (state.assets.clone(), state.native.0.as_ptr())
            };
            assets.with_live_asset_manager(|_| {
                let mut error = [0 as c_char; 512];
                if native_resource_theme_apply_style_xml(native, parser, 0, 0,
                    ids.as_ptr(), ids.len(), values.as_mut_ptr(),
                    error.as_mut_ptr(), error.len()) { Ok(()) }
                else { Err(PackageResourcesError::Bridge(
                    std::ffi::CStr::from_ptr(error.as_ptr()).to_string_lossy().into_owned())) }
            })
        })?; }
        // TypedArray string loading is a subsequent AssetManager operation, not a read
        // while its non-reentrant native borrow remains held across another owner.
        values.into_iter().zip(ids.iter().copied()).map(|(value, attribute)| {
            let string = if value.data_type != 3 { None }
                else if value.cookie as i32 >= 0 {
                    Some(self.string(value.cookie as i32, value.data)?)
                } else { raw_attributes.iter().find(|raw| raw.name_resource_id == attribute)
                    .and_then(|raw| raw.string_value.clone()) };
            Ok(self.styled_value(value, attribute, string))
        }).collect()
    }

    /// Original ThemeImpl.resolveAttributes used by ColorStateList.obtainForTheme. Both
    /// slices are original TYPE_ATTRIBUTE IDs; the mature resolver, not an ApplyStyle
    /// lookup of different IDs, supplies the actual seven selected columns.
    pub(crate) fn resolve_attributes(&self, values: &[u32], attrs: &[u32])
        -> Result<Vec<StyledResourceValue>, PackageResourcesError> {
        if values.len() != attrs.len() {
            return Err(PackageResourcesError::InvalidFacts(
                "Base attribute values must the same length as attrs".to_owned()));
        }
        let mut output = vec![StyledValue::default(); attrs.len()];
        {
            let monitor = self.state.lock();
            let (assets, native) = {
                let state = monitor.borrow();
                (state.assets.clone(), state.native.0.as_ptr())
            };
            unsafe { assets.with_live_asset_manager(|_| {
                let mut error = [0 as c_char; 512];
                if native_resource_theme_apply_style_null(native, 0, 0,
                    values.as_ptr(), values.len(), attrs.as_ptr(), attrs.len(),
                    output.as_mut_ptr(), error.as_mut_ptr(), error.len()) { Ok(()) }
                else { Err(PackageResourcesError::Bridge(
                    std::ffi::CStr::from_ptr(error.as_ptr()).to_string_lossy().into_owned())) }
            })?; }
        }
        output.into_iter().zip(attrs.iter().copied()).map(|(value, attribute)| {
            let string = if value.data_type == 3 {
                Some(self.string(value.cookie as i32, value.data)?)
            } else { None };
            Ok(self.styled_value(value, attribute, string))
        }).collect()
    }

    fn string(&self, cookie: i32, index: u32) -> Result<String, PackageResourcesError> {
        struct StringResult(Option<String>);
        unsafe extern "C" fn receive(context: *mut c_void, text: *const c_char) -> bool {
            if text.is_null() { return false; }
            match std::ffi::CStr::from_ptr(text).to_str() {
                Ok(text) => { (*context.cast::<StringResult>()).0 = Some(text.to_owned()); true }
                Err(_) => false,
            }
        }
        let assets = self.state.lock().borrow().assets.clone();
        unsafe { assets.with_live_asset_manager(|manager| {
            let mut result = StringResult(None);
            let mut error = [0 as c_char; 512];
            if !native_resource_manager_get_string(manager, cookie, index, receive,
                (&mut result as *mut StringResult).cast(), error.as_mut_ptr(), error.len()) {
                return Err(PackageResourcesError::Bridge(
                    std::ffi::CStr::from_ptr(error.as_ptr()).to_string_lossy().into_owned()));
            }
            result.0.ok_or_else(|| PackageResourcesError::Bridge(
                "selected Theme string callback omitted its value".to_owned()))
        }) }
    }

    #[cfg(target_os = "android")]
    unsafe fn resolve_attribute(&self, attribute: u32,
        output: &native_framework_resources::AssetManagerValue, resolve_refs: bool)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        // Resources.Theme.mLock encloses the complete ThemeImpl/AssetManager call.
        // No RefCell or native-pointer loan spans the StringBlock operation below.
        let monitor = self.state.lock();
        let (assets, native, operation) = {
            let state = monitor.borrow();
            (state.assets.clone(), state.native.0.as_ptr(),
                state.native.3.expect("Theme constructor supplies its same-owner value operation"))
        };
        assets.with_asset_monitor(|| -> Result<bool, native_handler_runtime::CallbackFailure> {
            let mut value = std::mem::MaybeUninit::<NativeThemeAttributeFields>::uninit();
            let found = assets.with_live_asset_manager(|manager| Ok(operation(manager, native,
                attribute, resolve_refs, value.as_mut_ptr().cast())))
                .map_err(package_resources::resource_failure)?;
            if !found { return Ok(false); }
            let value = value.assume_init();
            let previous = output.with_fields(|fields| {
                fields.data_type = value.data_type as i32;
                fields.asset_cookie = value.asset_cookie;
                fields.data = value.data as i32;
                let previous = fields.string.take();
                fields.resource_id = value.resource_id as i32;
                fields.changing_configurations = value.changing_configurations as i32;
                fields.density = i32::from(value.density);
                previous
            });
            drop(previous);
            if value.asset_cookie <= 0 { return Ok(false); }
            let string_index = output.with_fields(|fields| {
                fields.changing_configurations = native_activity_info_config::from_native(
                    fields.changing_configurations as u32) as i32;
                if fields.data_type == 3 { Some(fields.data as u32) } else { None }
            });
            if let Some(index) = string_index {
                let text = super::rich_text::pool_text(&assets, value.asset_cookie.wrapping_sub(1), index)?;
                // This persistent TypedValue field has no View-field admission.
                // Keep the same full lease, including related texts/span sources,
                // until replacement or destruction completes its final release.
                let replacement = text.as_ref().map(|text| Arc::new(text.clone())
                    as Arc<dyn std::any::Any + Send + Sync>);
                let previous = output.with_fields(|fields|
                    std::mem::replace(&mut fields.string, replacement));
                drop(previous);
                // This tests the actual assignment result even after a reentrant pool read.
                if text.is_none() { return Ok(false); }
            }
            Ok(true)
        }).map_err(package_resources::resource_failure)?
    }

    fn changing_configurations(&self) -> u32 {
        let monitor = self.state.lock();
        let native = monitor.borrow().native.0.as_ptr();
        native_activity_info_config::from_native(unsafe {
            native_resource_theme_changing_configurations(native)
        })
    }

    fn rebase_current(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.rebase(&self.parent.assets())
    }
    fn create(parent: ParentResources) -> Result<Arc<Self>, native_handler_runtime::CallbackFailure> {
        let assets = parent.assets();
        let native = unsafe { assets.with_live_asset_manager(|manager| {
            let mut set_to = None;
            let mut diagnostic = NativeThemeDiagnosticFacts::default();
            let mut attribute_value = None;
            let native = NonNull::new(native_resource_theme_create(manager, &mut set_to,
                &mut diagnostic, &mut attribute_value))
                .ok_or_else(|| PackageResourcesError::Bridge("AssetManager.newTheme returned null".to_owned()))?;
            match set_to {
                Some(set_to) => {
                    let native = NativeTheme(native, set_to, diagnostic, attribute_value);
                    if native.2.complete() && native.3.is_some() { Ok(native) }
                    else {
                        drop(native);
                        Err(PackageResourcesError::Bridge("Theme constructor omitted its same-version operations".to_owned()))
                    }
                },
                _ => {
                    native_resource_theme_destroy(native.as_ptr());
                    Err(PackageResourcesError::Bridge("Theme constructor omitted its same-version operations".to_owned()))
                }
            }
        }) }.map_err(package_resources::resource_failure)?;
        let theme = Arc::new(Self { parent, state: ReentrantMutex::new(RefCell::new(ThemeState {
            native, assets, style_id: 0, key: Vec::new(), key_hash: 0,
        })) });
        {
            let monitor = theme.parent.references().values.lock();
            let mut values = monitor.borrow_mut();
            ThemeReferences::cleanup(&mut values);
            values.push(Arc::downgrade(&theme));
        }
        Ok(theme)
    }

    fn apply(&self, id: u32, force: bool) -> Result<(), native_handler_runtime::CallbackFailure> {
        let monitor = self.state.lock();
        let (assets, native) = {
            let state = monitor.borrow();
            (state.assets.clone(), state.native.0.as_ptr())
        };
        unsafe { assets.with_live_asset_manager(|manager| {
            native_resource_theme_apply(manager, native, id, force);
            Ok(())
        }) }.map_err(package_resources::resource_failure)?;
        let mut state = monitor.borrow_mut();
        // Native ApplyStyle intentionally ignores an invalid/missing style. Java still updates
        // mThemeResId and appends the ThemeKey, including style zero and duplicate applications.
        state.style_id = id;
        if let Some(index) = state.key.iter().position(|value| *value == (id, force)) {
            state.key.remove(index);
            state.key.push((id, force));
            // Original moveToLast does not recompute mHashCode.
        } else {
            state.key.push((id, force));
            state.key_hash = 31i32.wrapping_mul(31i32.wrapping_mul(state.key_hash)
                .wrapping_add(id as i32)).wrapping_add(i32::from(force));
        }
        Ok(())
    }

    fn set_to(&self, source: Option<&Self>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        // Resources.Theme.setTo takes destination mLock before dereferencing other.mLock.
        let destination_monitor = self.state.lock();
        let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source_monitor = source.state.lock();
        let (destination_assets, destination_native, copy) = {
            let state = destination_monitor.borrow();
            (state.assets.clone(), state.native.0.as_ptr(), state.native.1)
        };
        let (source_assets, source_native) = {
            let state = source_monitor.borrow();
            (state.assets.clone(), state.native.0.as_ptr())
        };
        unsafe {
            destination_assets.with_theme_copy_managers(&source_assets,
                |destination_manager, source_manager| {
                    copy(destination_manager, destination_native, source_manager, source_native);
                    Ok(())
                })
        }.map_err(native_handler_runtime::CallbackFailure::new)?;
        // ThemeImpl updates the resource ID after NativeThemeCopy, then deep-copies ThemeKey.
        // Release each RefCell borrow before mutating, including a same-Theme copy. Both
        // reentrant Java-equivalent Theme monitors stay held through the complete operation.
        let style_id = source_monitor.borrow().style_id;
        destination_monitor.borrow_mut().style_id = style_id;
        let (key, key_hash) = {
            let state = source_monitor.borrow();
            let mut key = Vec::new();
            key.try_reserve_exact(state.key.len())
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            key.extend_from_slice(&state.key);
            (key, state.key_hash)
        };
        let mut destination = destination_monitor.borrow_mut();
        destination.key = key;
        destination.key_hash = key_hash;
        Ok(())
    }

    fn obtain_styled_null(&self, attributes: &[u32], def_style_attribute: u32,
        def_style_resource: u32, output: &mut [StyledValue])
        -> Result<TypedArraySource, native_handler_runtime::CallbackFailure> {
        let monitor = self.state.lock();
        let source = TypedArraySource::capture(self.parent());
        let (assets, native) = {
            let state = monitor.borrow();
            (state.assets.clone(), state.native.0.as_ptr())
        };
        unsafe { assets.with_live_asset_manager(|_| {
            let mut error = [0 as c_char; 512];
            if native_resource_theme_apply_style_null(native, def_style_attribute,
                def_style_resource, std::ptr::null(), 0,
                attributes.as_ptr(), attributes.len(), output.as_mut_ptr(),
                error.as_mut_ptr(), error.len()) { Ok(()) }
            else { Err(PackageResourcesError::Bridge(
                std::ffi::CStr::from_ptr(error.as_ptr()).to_string_lossy().into_owned())) }
        }) }.map(|()| source).map_err(|cause| match cause {
            PackageResourcesError::Original { failure, .. } => failure,
            cause => native_handler_runtime::CallbackFailure::new(cause),
        })
    }

    fn obtain_styled_xml(&self, parser: *mut c_void, attributes: &[u32],
        def_style_attribute: u32, def_style_resource: u32,
        output: &mut [StyledValue]) -> Result<TypedArraySource, PackageResourcesError> {
        let monitor = self.state.lock();
        let source = TypedArraySource::capture(self.parent());
        let (assets, native) = {
            let state = monitor.borrow();
            (state.assets.clone(), state.native.0.as_ptr())
        };
        unsafe { assets.with_live_asset_manager(|_| {
            let mut error = [0 as c_char; 512];
            if native_resource_theme_apply_style_xml(native, parser, def_style_attribute,
                def_style_resource, attributes.as_ptr(), attributes.len(), output.as_mut_ptr(),
                error.as_mut_ptr(), error.len()) { Ok(()) }
            else { Err(PackageResourcesError::Bridge(
                std::ffi::CStr::from_ptr(error.as_ptr()).to_string_lossy().into_owned())) }
        }) }.map(|()| source)
    }

    fn rebase(&self, assets: &ResourceAssets) -> Result<(), native_handler_runtime::CallbackFailure> {
        let monitor = self.state.lock();
        let (native, styles, forces) = {
            let state = monitor.borrow();
            (state.native.0.as_ptr(), state.key.iter().map(|v| v.0).collect::<Vec<_>>(),
                state.key.iter().map(|v| u8::from(v.1)).collect::<Vec<_>>())
        };
        // Keep both owners alive until native Rebase has finished; only the new manager's
        // lock is held while calling it, as in AssetManager.rebaseTheme/NativeThemeRebase.
        unsafe { assets.with_live_asset_manager(|manager| {
            native_resource_theme_rebase(manager, native, styles.as_ptr(), forces.as_ptr(), styles.len());
            Ok(())
        }) }.map_err(package_resources::resource_failure)?;
        monitor.borrow_mut().assets = assets.clone();
        Ok(())
    }
}

#[cfg(native_framework_libcore)]
pub(crate) fn styled_drawable<Xml: native_system_resources_client::TypedArrayXmlPosition>(
    array: &native_system_resources_client::ThemedTypedArray<Xml>,
    index: usize,
) -> Result<Option<crate::native_graphics_drawable::DrawableInstanceHandle>, native_handler_runtime::CallbackFailure> {
    let (theme, source, row) = array.original_drawable_value(index)?;
    let value = StyledValue { data_type: row[0], data: row[1], cookie: row[2],
        resource_id: row[3], changing_configurations: row[4], density: row[5],
        source_resource_id: row[6] };
    // The live TypedArray retains its original Theme and its obtain-time source.
    let result = unsafe { typed_array_drawable(theme.borrowed_handle().cast::<Theme>().as_ref(),
        &*source.as_ptr().cast::<TypedArraySource>(), value, std::ptr::null(), 0, false, false, index as i32) };
    result.map_err(|error| match error {
        ThemeColorFailure::Resource(error) => {
            let mut failure = package_resources::resource_read_error(error);
            match failure.original.take() {
                Some(original) => native_binder_failure_sdk::status_to_callback_failure(
                    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
                None => native_handler_runtime::CallbackFailure::new(failure),
            }
        }
        ThemeColorFailure::Original(error) => error,
    })
}

#[cfg(target_os = "android")]
unsafe fn typed_array_drawable(
    theme: Option<&Theme>, source: &TypedArraySource, value: StyledValue,
    xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
    xml_string_failed: bool, attribute_index: i32,
) -> Result<Option<DrawableInstanceHandle>, ThemeColorFailure> {
    let Some(string) = source.load_reusable_value(value, xml_string,
        xml_string_length, xml_string_present, xml_string_failed)? else { return Ok(None); };
    let value = source.current_value();
    if value.data_type == 2 {
        let text = {
            let selected = source.value.lock().unwrap_or_else(|error| error.into_inner());
            native_framework_resources::typed_value::describe(selected.data_type,
                selected.data, selected.string.as_deref(), selected.asset_cookie,
                selected.resource_id)
        };
        let mut message = format!("Failed to resolve attribute at index {attribute_index}: {text}, theme=")
            .to_utf16_vec();
        match theme {
            Some(theme) => message.extend(theme.to_string_units()?),
            None => message.extend("null".encode_utf16()),
        }
        return Err(ThemeColorFailure::Original(
            native_throwable_sdk::unsupported_operation_message(Some(&message))));
    }
    let selected = source.assets.styled_value(0, [value.data_type, value.data,
        value.cookie, value.resource_id, value.changing_configurations, value.density,
        value.source_resource_id], string).as_resolved_value();
    super::system_drawable_resources::load_selected(&source.resources, &selected,
        theme, 0).map_err(|mut failure| {
            match failure.original.take() {
                Some(original) => ThemeColorFailure::Original(
                    native_binder_failure_sdk::status_to_callback_failure(
                        binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
                            .with_local_exception(original))),
                None => ThemeColorFailure::Original(
                    native_handler_runtime::CallbackFailure::new(failure)),
            }
        })
}

/// Original TypedArray.getDrawable(int) for APP SDK consumers.
/// # Safety
/// Theme and source retain their original objects through the synchronous call.
/// Success initializes presence and writes the canonical Drawable lease when present.
// API: M:android.content.res.TypedArray#getDrawable(int)
#[no_mangle]
#[cfg(target_os = "android")]
pub unsafe extern "C" fn native_resources_typed_array_drawable(theme: *const c_void,
    source: *const native_application_abi::Reference, value: *const StyledValue,
    xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
    xml_string_failed: bool, attribute_index: i32,
    api_present: *mut bool, api_output: *mut native_drawable_client::class_abi::DrawableValue,
    failure: *const native_resources_read_abi::ReadFailure,
) -> i32 {
    let result = typed_array_drawable(theme.cast::<Theme>().as_ref(),
        &*(*source).as_ptr().cast::<TypedArraySource>(), *value, xml_string, xml_string_length,
        xml_string_present, xml_string_failed, attribute_index);
    match result {
        Ok(drawable) => {
            api_present.write(drawable.is_some());
            if let Some(drawable) = drawable {
                api_output.write(native_drawable_client::class_abi::DrawableValue::from_owner(
                    crate::native_graphics_drawable::sdk::reference_from_instance(&drawable)));
            }
            0
        }
        Err(ThemeColorFailure::Resource(error)) => package_resources::read_failure(error, &*failure),
        Err(ThemeColorFailure::Original(error)) => {
            let message = error.to_string();
            let original = native_binder_failure_sdk::callback_failure_local_exception(error);
            ((*failure).report)((*failure).context, 2, message.as_ptr(), message.len(), &original);
            2
        }
    }
}

#[cfg(target_os = "android")]
pub(super) fn coerced_text(data_type: u32, data: u32)
    -> Result<Option<crate::native_spannable::TextLease>, native_handler_runtime::CallbackFailure> {
    let string = native_framework_resources::typed_value::coerce_to_string(data_type as u8,
        data).map_err(|error| match error {
            native_framework_resources::typed_value::CoercionError::InvalidComplexUnit { unit, unit_count } =>
                native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={unit_count}; index={unit}").to_utf16_vec())),
        })?;
    Ok(string.map(|text| crate::native_spannable::PlainText::from_owned(text.to_utf16_vec()).rooted()))
}

/// Original TypedArray.getText's SAME CharSequence, not a UTF-16 flattening of
/// StringBlock spans. Only original same-Framework controls consume this Rust
/// return; the old C string receiver remains an explicitly String-only SDK view.
/// # Safety
/// Actual constructor/owner holds the same Context/component/image over every
/// Application/Resources virtual lookup performed by original applyStyles.
#[cfg(target_os = "android")]
pub unsafe fn styled_text<Xml: native_system_resources_client::TypedArrayXmlPosition>(
    array: &native_system_resources_client::ThemedTypedArray<Xml>, index: usize)
    -> Result<Option<crate::native_spannable::TextLease>, native_handler_runtime::CallbackFailure> {
    let (reference, row) = array.original_text_value(index)?;
    let value = StyledValue { data_type: row[0], data: row[1], cookie: row[2],
        resource_id: row[3], changing_configurations: row[4], density: row[5],
        source_resource_id: row[6] };
    let source = unsafe { &*reference.as_ptr().cast::<TypedArraySource>() };
    if value.data_type == 0 { return Ok(None); }
    if value.data_type == 3 { return source.text(value.cookie as i32, value.data); }
    source.load_reusable_value(value, std::ptr::null(), 0, false, false)
        .map_err(package_resources::resource_failure)?;
    let value = source.current_value();
    coerced_text(value.data_type, value.data)
}

/// TypedArray.getTextArray reads its reusable value then the same mResources.
#[cfg(all(native_framework_libcore, target_os = "android"))]
pub(crate) fn styled_text_array<Xml: native_system_resources_client::TypedArrayXmlPosition>(
    array: &native_system_resources_client::ThemedTypedArray<Xml>, index: usize,
) -> Result<Option<Vec<Option<crate::native_spannable::TextRef>>>, native_handler_runtime::CallbackFailure> {
    let (reference, row) = array.original_text_value(index)?;
    if row[0] == 0 { return Ok(None); }
    let source = unsafe { &*reference.as_ptr().cast::<TypedArraySource>() };
    let value = StyledValue { data_type: row[0], data: row[1], cookie: row[2], resource_id: row[3],
        changing_configurations: row[4], density: row[5], source_resource_id: row[6] };
    source.load_reusable_value(value, std::ptr::null(), 0, false, false)
        .map_err(package_resources::resource_failure)?;
    super::text_array_from_assets(&source.resources.assets(), source.current_value().resource_id).map(Some)
}

/// Original TypedArray.getValue/getValueAt into the caller's SAME mutable value.
/// Numeric assignments precede loadStringValueAt; string/source ID commit only
/// after it returns. No destination field guard crosses StringBlock or callbacks.
/// # Safety
/// Same original Context/component/source holds as styled_text; output is its
/// original distinct TypedValue, with replaced text retired outside its mutex.
#[cfg(target_os = "android")]
pub unsafe fn styled_value<Xml: native_system_resources_client::TypedArrayXmlPosition>(
    array: &native_system_resources_client::ThemedTypedArray<Xml>, index: usize,
    output: &std::sync::Mutex<crate::native_typed_value_owner::TypedValue>)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    let (reference, row) = array.original_text_value(index)?;
    if row[0] == 0 { return Ok(false); }
    {
        let mut value = output.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        value.data_type = row[0] as i32;
        value.data = row[1] as i32;
        value.asset_cookie = if row[2] == u32::MAX { -1 } else { row[2].wrapping_add(1) as i32 };
        value.resource_id = row[3] as i32;
        value.changing_configurations = native_activity_info_config::from_native(row[4]) as i32;
        value.density = row[5] as i32;
    }
    let source = &*reference.as_ptr().cast::<TypedArraySource>();
    let text = if row[0] == 3 { source.text(row[2] as i32, row[1])? } else { None };
    let old = {
        let mut value = output.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = std::mem::replace(&mut value.string, text.map(|text| text.resident()));
        value.source_resource_id = row[6] as i32;
        old
    };
    drop(old);
    Ok(true)
}

#[cfg(target_os = "android")]
fn typed_array_text(source: &TypedArraySource, value: StyledValue,
    as_string: bool) -> Result<Option<Vec<u16>>, ThemeColorFailure> {
    if value.data_type == 0 { return Ok(None); }
    if value.data_type == 3 {
        // getText returns loadStringValueAt directly. getString dereferences
        // that result's toString before returning; neither writes mValue here.
        let text = source.text(value.cookie as i32, value.data).map_err(ThemeColorFailure::Original)?;
        if as_string && text.is_none() {
            return Err(ThemeColorFailure::Original(native_throwable_sdk::null_pointer_failure()));
        }
        return text.map(|text| text.text().to_utf16().map_err(|cause|
            ThemeColorFailure::Original(cause))).transpose();
    }
    // The non-string coercion follows getValueAt on the same original mValue.
    source.load_reusable_value(value, std::ptr::null(), 0, false, false)?;
    let value = source.current_value();
    coerced_text(value.data_type, value.data).map_err(ThemeColorFailure::Original)?.map(|text|
        text.text().to_utf16().map_err(|cause| ThemeColorFailure::Original(cause))).transpose()
}

#[cfg(target_os = "android")]
unsafe fn typed_array_text_result(result: Result<Option<Vec<u16>>, ThemeColorFailure>,
    emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool), context: *mut c_void,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    match result {
        Ok(text) => {
            match text { Some(units) => emit(context, units.as_ptr(), units.len(), true),
                None => emit(context, std::ptr::null(), 0, false) }
            0
        }
        Err(ThemeColorFailure::Resource(error)) => package_resources::read_failure(error, &*failure),
        Err(ThemeColorFailure::Original(error)) => {
            let message = error.to_string();
            let original = native_binder_failure_sdk::callback_failure_local_exception(error);
            ((*failure).report)((*failure).context, 2, message.as_ptr(), message.len(), &original);
            2
        }
    }
}

/// TypedArray.getString's original null/string/coercion branches on its same source.
/// # Safety
/// Source and STYLE7/optional XML bytes are live synchronized borrows, and the
/// receiver and failure sink survive the synchronous callback without retaining text.
// API: M:android.content.res.TypedArray#getString(int)
#[no_mangle]
#[cfg(target_os = "android")]
pub unsafe extern "C" fn native_resources_styled_array_string(
    source: *const native_application_abi::Reference, value: *const StyledValue,
    _xml_string: *const u8, _xml_string_length: usize, _xml_string_present: bool,
    _xml_string_failed: bool, emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool),
    context: *mut c_void, failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    typed_array_text_result(typed_array_text(&*(*source).as_ptr().cast(), *value, true), emit, context, failure)
}

/// TypedArray.getText selected plain-string result. The old resource pool boundary
/// does not yet preserve styled spans; this does not claim all CharSequence values.
/// # Safety
/// Same retained source, STYLE7/string borrows and synchronous text/failure receiver.
// API: M:android.content.res.TypedArray#getText(int)
#[no_mangle]
#[cfg(target_os = "android")]
pub unsafe extern "C" fn native_resources_typed_array_text(
    source: *const native_application_abi::Reference, value: *const StyledValue,
    _xml_string: *const u8, _xml_string_length: usize, _xml_string_present: bool,
    _xml_string_failed: bool, emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool),
    context: *mut c_void, failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    typed_array_text_result(typed_array_text(&*(*source).as_ptr().cast(), *value, false), emit, context, failure)
}

/// Execute peekValue on the original reusable mValue. Selected callers observe
/// nullness and its data for getComplexUnit; no copied TypedValue identity is exposed.
/// # Safety
/// source retains this owner's TypedArraySource, value is one same-version STYLE7 row,
/// and optional string bytes, output and failure remain valid for the synchronous call.
// API: M:android.content.res.TypedArray#peekValue(int)
#[no_mangle]
#[cfg(target_os = "android")]
pub unsafe extern "C" fn native_resources_typed_array_peek_value(
    source: *const native_application_abi::Reference, value: *const StyledValue,
    xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
    xml_string_failed: bool, present: *mut bool, data: *mut u32,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    let source = &*(*source).as_ptr().cast::<TypedArraySource>();
    match source.load_reusable_value(*value, xml_string, xml_string_length,
        xml_string_present, xml_string_failed) {
        Ok(value) => {
            present.write(value.is_some());
            if value.is_some() {
                data.write(source.value.lock().unwrap_or_else(|error| error.into_inner()).data);
            }
            0
        }
        Err(error) => package_resources::read_failure(error, &*failure),
    }
}

/// Original getColorStateList uses this array's same mValue, Resources wrapper,
/// and Theme. TYPE_NULL leaves mValue unchanged and returns a successful null.
/// # Safety
/// source and theme are their live owner-issued leases, value spans STYLE7, and
/// optional XML bytes, output and failure survive this synchronous API call.
// API: M:android.content.res.TypedArray#getColorStateList(int)
#[no_mangle]
#[cfg(target_os = "android")]
pub unsafe extern "C" fn native_resources_typed_array_color_state_list(theme: *const c_void,
    source: *const native_application_abi::Reference, value: *const StyledValue,
    xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
    xml_string_failed: bool, attribute_index: i32, output: *mut *mut c_void,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    let result = (|| -> Result<_, ThemeColorFailure> {
        let value = *value;
        let source = &*(*source).as_ptr().cast::<TypedArraySource>();
        let Some(string) = source.load_reusable_value(value, xml_string,
            xml_string_length, xml_string_present, xml_string_failed)? else { return Ok(None); };
        let value = source.current_value();
        if value.data_type == 2 {
            let text = {
                let selected = source.value.lock().unwrap_or_else(|error| error.into_inner());
                native_framework_resources::typed_value::describe(selected.data_type,
                    selected.data, selected.string.as_deref(), selected.asset_cookie,
                    selected.resource_id)
            };
            let mut message = format!("Failed to resolve attribute at index {attribute_index}: {text}, theme=")
                .to_utf16_vec();
            if theme.is_null() { message.extend("null".encode_utf16()); }
            else { message.extend((*theme.cast::<Theme>()).to_string_units()?); }
            return Err(ThemeColorFailure::Original(
                native_throwable_sdk::unsupported_operation_message(Some(&message))));
        }
        let selected = source.assets.styled_value(0, [value.data_type, value.data,
            value.cookie, value.resource_id, value.changing_configurations, value.density,
            value.source_resource_id], string).as_resolved_value();
        super::complex_color_resources::load_color_state_list(&source.resources, &selected,
            theme.cast::<Theme>().as_ref()).map(Some).map_err(Into::into)
    })();
    match result {
        Ok(value) => {
            output.write(value.map_or(std::ptr::null_mut(), |value| value.into_native_handle()));
            0
        }
        Err(ThemeColorFailure::Resource(error)) => package_resources::read_failure(error, &*failure),
        Err(ThemeColorFailure::Original(error)) => {
            let message = error.to_string();
            let original = native_binder_failure_sdk::callback_failure_local_exception(error);
            ((*failure).report)((*failure).context, 2, message.as_ptr(), message.len(), &original);
            2
        }
    }
}

/// Original getFont's selected value and ResourcesImpl.loadFont prefix. A resolved
/// family name such as sans-serif is a legal null font, not NotFound; the subsequent
/// TextView family-name lookup belongs to Typeface's one shared system-font map.
/// # Safety
/// theme/source are live owner-issued objects and STYLE7, XML string, output and
/// failure are synchronous borrows. Only successful calls initialize output.
// API: M:android.content.res.TypedArray#getFont(int)
#[no_mangle]
#[cfg(target_os = "android")]
pub unsafe extern "C" fn native_resources_typed_array_font(theme: *const c_void,
    source: *const native_application_abi::Reference, value: *const StyledValue,
    xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
    xml_string_failed: bool, attribute_index: i32, present: *mut bool,
    _output: *mut native_application_abi::Reference,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    let result = (|| -> Result<_, ThemeColorFailure> {
        let value = *value;
        let source = &*(*source).as_ptr().cast::<TypedArraySource>();
        let Some(string) = source.load_reusable_value(value, xml_string,
            xml_string_length, xml_string_present, xml_string_failed)? else { return Ok(()); };
        let value = source.current_value();
        if value.data_type == 2 {
            let text = {
                let selected = source.value.lock().unwrap_or_else(|error| error.into_inner());
                native_framework_resources::typed_value::describe(selected.data_type,
                    selected.data, selected.string.as_deref(), selected.asset_cookie,
                    selected.resource_id)
            };
            let mut message = format!("Failed to resolve attribute at index {attribute_index}: {text}, theme=")
                .to_utf16_vec();
            if theme.is_null() { message.extend("null".encode_utf16()); }
            else { message.extend((*theme.cast::<Theme>()).to_string_units()?); }
            return Err(ThemeColorFailure::Original(
                native_throwable_sdk::unsupported_operation_message(Some(&message))));
        }
        let Some(file) = string else {
            // This original name lookup precedes TypedValue.toString. Its own
            // NotFound failure wins; no guessed name or fallback ID replaces it.
            let name = source.resources.assets().resource_name(value.resource_id)?;
            let selected = source.value.lock().unwrap_or_else(|error| error.into_inner());
            let text = native_framework_resources::typed_value::describe(selected.data_type,
                selected.data, selected.string.as_deref(), selected.asset_cookie,
                selected.resource_id);
            return Err(PackageResourcesError::NotFound(format!(
                "Resource \"{name}\" ({:x}) is not a Font: {text}", value.resource_id)).into());
        };
        if !file.starts_with("res/") { return Ok(()); }
        // The selected Settings fontFamily is not a font-file path. Preserve
        // the genuinely unpaired conditional loader rather than turn a real
        // res/font value into the legal non-resource null branch above.
        Err(PackageResourcesError::Bridge(
            "ResourcesImpl.loadFont res/ cache/XML/Typeface.Builder is not paired".to_owned()).into())
    })();
    match result {
        Ok(()) => { present.write(false); 0 }
        Err(ThemeColorFailure::Resource(error)) => package_resources::read_failure(error, &*failure),
        Err(ThemeColorFailure::Original(error)) => {
            let message = error.to_string();
            let original = native_binder_failure_sdk::callback_failure_local_exception(error);
            ((*failure).report)((*failure).context, 2, message.as_ptr(), message.len(), &original);
            2
        }
    }
}

/// Original TypedArray.getColor over its selected STYLE row and originating Theme/Resources.
/// The SDK checks its own recycled field before borrowing this row. A failed read does not
/// initialize output, and the existing Resources error sink retains the original exception.
/// # Safety
/// theme is this owner's live retained Theme. value spans one same-version selected STYLE
/// row; optional XML string bytes and failure/output remain valid for this synchronous call.
// API: M:android.content.res.TypedArray#getColor(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_color(theme: *const c_void,
    source: *const native_application_abi::Reference, value: *const StyledValue, xml_string: *const u8, xml_string_length: usize,
    xml_string_present: bool, attribute_index: i32, fallback: i32, output: *mut i32,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    let result = (|| {
        let string = if !xml_string_present { None }
            else if xml_string_length == 0 { Some("") }
            else { Some(std::str::from_utf8(std::slice::from_raw_parts(
                xml_string, xml_string_length)).map_err(|_| PackageResourcesError::InvalidFacts(
                    "original XML string is not representable by the existing UTF-8 resource boundary".to_owned()))?) };
        (*theme.cast::<Theme>()).color(&*(*source).as_ptr().cast::<TypedArraySource>(), *value, string, attribute_index, fallback)
    })();
    match result {
        Ok(value) => { output.write(value); 0 }
        Err(ThemeColorFailure::Resource(error)) => package_resources::read_failure(error, &*failure),
        Err(ThemeColorFailure::Original(error)) => {
            let message = error.to_string();
            let original = native_binder_failure_sdk::callback_failure_local_exception(error);
            ((*failure).report)((*failure).context, 2, message.as_ptr(), message.len(), &original);
            2
        }
    }
}

/// Original TypedArray.getInt(int,int) over its exact selected row, retained Assets and Theme.
/// # Safety
/// All inputs are same-version, live synchronous borrows; success alone writes output.
/// The original failure receiver retains a thrown object before this operation releases it.
// API: M:android.content.res.TypedArray#getInt(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_integer(
    source: *const native_application_abi::Reference, value: *const StyledValue,
    xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
    fallback: i32, output: *mut i32,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    let result = (|| {
        let string = selected_xml_string(xml_string, xml_string_length, xml_string_present)?;
        let source = source.as_ref().map(|source| &*source.as_ptr().cast::<TypedArraySource>());
        Theme::integer(source, *value, string, fallback)
    })();
    styled_read_result(result, output, failure)
}

/// Original non-coercing TypedArray.getInteger with its actual retained Theme diagnostic.
/// # Safety
/// All inputs are live same-version original array/Theme/source borrows; success alone
/// initializes output. The error receiver retains the true original exception synchronously.
// API: M:android.content.res.TypedArray#getInteger(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_strict_integer(theme: *const c_void,
    source: *const native_application_abi::Reference, value: *const StyledValue,
    index: i32, fallback: i32, output: *mut i32,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    let result = (|| {
        let value = *value;
        match value.data_type {
            0 => return Ok(fallback),
            0x10..=0x1f => return Ok(value.data as i32),
            _ => {}
        }
        let mut message = if value.data_type == 2 {
            let source = &*(*source).as_ptr().cast::<TypedArraySource>();
            let old_text = {
                let mut selected = source.value.lock().unwrap_or_else(|error| error.into_inner());
                selected.data_type = value.data_type;
                selected.data = value.data;
                selected.asset_cookie = if value.cookie == u32::MAX { -1 }
                    else { value.cookie.wrapping_add(1) as i32 };
                selected.resource_id = value.resource_id;
                selected.changing_configurations =
                    native_activity_info_config::from_native(value.changing_configurations);
                selected.density = value.density;
                selected.string = None;
                selected.source_resource_id = value.source_resource_id;
                selected.text.take()
            };
            drop(old_text);
            format!("Failed to resolve attribute at index {index}: {}, theme=",
                typed_value_string(value)).to_utf16_vec()
        } else {
            format!("Can't convert value at index {index} to integer: type=0x{:x}, theme=",
                value.data_type).to_utf16_vec()
        };
        if theme.is_null() { message.extend("null".encode_utf16()); }
        else { message.extend((*theme.cast::<Theme>()).to_string_units()?); }
        Err(ThemeColorFailure::Original(native_throwable_sdk::unsupported_operation_message(Some(&message))))
    })();
    styled_read_result(result, output, failure)
}

/// Original TypedArray.getBoolean(int,boolean) over its exact selected row, retained Assets and Theme.
/// # Safety
/// All inputs are same-version, live synchronous borrows; success alone writes output.
/// The original failure receiver retains a thrown object before this operation releases it.
// API: M:android.content.res.TypedArray#getBoolean(int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_boolean(
    source: *const native_application_abi::Reference, value: *const StyledValue,
    xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
    fallback: bool, output: *mut bool,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    let result = (|| {
        let string = selected_xml_string(xml_string, xml_string_length, xml_string_present)?;
        let source = source.as_ref().map(|source| &*source.as_ptr().cast::<TypedArraySource>());
        Theme::boolean(source, *value, string, fallback)
    })();
    styled_read_result(result, output, failure)
}

/// Original TypedArray.getFloat(int,float) over its exact selected row, retained Assets and Theme.
/// # Safety
/// All inputs are same-version, live synchronous borrows; success alone writes output.
/// The original failure receiver retains a thrown object before this operation releases it.
// API: M:android.content.res.TypedArray#getFloat(int,float)
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_float(
    source: *const native_application_abi::Reference, value: *const StyledValue,
    xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
    fallback: f32, output: *mut f32,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    let result = (|| {
        let string = selected_xml_string(xml_string, xml_string_length, xml_string_present)?;
        let source = source.as_ref().map(|source| &*source.as_ptr().cast::<TypedArraySource>());
        Theme::floating(source, *value, string, fallback)
    })();
    styled_read_result(result, output, failure)
}

unsafe fn selected_xml_string<'a>(string: *const u8, length: usize, present: bool)
    -> Result<Option<&'a str>, PackageResourcesError> {
    if !present { return Ok(None); }
    if length == 0 { return Ok(Some("")); }
    std::str::from_utf8(std::slice::from_raw_parts(string, length)).map(Some)
        .map_err(|_| PackageResourcesError::InvalidFacts(
            "selected XML string is not representable by the existing UTF-8 resource boundary".to_owned()))
}

enum ThemeColorFailure {
    Resource(PackageResourcesError),
    Original(native_handler_runtime::CallbackFailure),
}

unsafe fn styled_read_result<T>(result: Result<T, ThemeColorFailure>, output: *mut T,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    match result {
        Ok(value) => { output.write(value); 0 }
        Err(ThemeColorFailure::Resource(error)) => package_resources::read_failure(error, &*failure),
        Err(ThemeColorFailure::Original(error)) => {
            let message = error.to_string();
            let original = native_binder_failure_sdk::callback_failure_local_exception(error);
            ((*failure).report)((*failure).context, 2, message.as_ptr(), message.len(), &original);
            2
        }
    }
}

/// TypedArray.getDimension on the original selected row and retained parent metrics.
/// # Safety
/// All pointers name live same-version objects/storage for this synchronous call; the
/// failure receiver borrows the original exception and success alone initializes output.
// API: M:android.content.res.TypedArray#getDimension(int,float)
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_dimension(theme: *const c_void,
    source: *const native_application_abi::Reference, value: *const StyledValue,
    index: i32, fallback: f32, output: *mut f32,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    styled_read_result((*theme.cast::<Theme>()).styled_dimension(&*(*source).as_ptr().cast::<TypedArraySource>(), *value, index, fallback),
        output, failure)
}

/// TypedArray.getDimensionPixelOffset truncates only its non-null dimension branch.
/// # Safety
/// Same retained Theme/STYLE row and synchronous output/error contract as getDimension.
// API: M:android.content.res.TypedArray#getDimensionPixelOffset(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_dimension_pixel_offset(theme: *const c_void,
    source: *const native_application_abi::Reference, value: *const StyledValue,
    index: i32, fallback: i32, output: *mut i32,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    let result = if (*value).data_type == 0 { Ok(fallback) }
        else { (*theme.cast::<Theme>()).styled_dimension(&*(*source).as_ptr().cast::<TypedArraySource>(), *value, index, 0.0).map(|pixels| pixels as i32) };
    styled_read_result(result, output, failure)
}

/// TypedArray.getDimensionPixelSize uses the original rounding and nonzero-pixel rule.
/// # Safety
/// Same retained Theme/STYLE row and synchronous output/error contract as getDimension.
// API: M:android.content.res.TypedArray#getDimensionPixelSize(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_dimension_pixel_size(theme: *const c_void,
    source: *const native_application_abi::Reference, value: *const StyledValue,
    index: i32, fallback: i32, output: *mut i32,
    failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    let result = if (*value).data_type == 0 { Ok(fallback) }
        else { (*theme.cast::<Theme>()).styled_dimension(&*(*source).as_ptr().cast::<TypedArraySource>(), *value, index, 0.0).map(|pixels|
            native_framework_resources::typed_value::complex_to_dimension_pixel_size((*value).data, pixels)) };
    styled_read_result(result, output, failure)
}
impl From<PackageResourcesError> for ThemeColorFailure {
    fn from(error: PackageResourcesError) -> Self { Self::Resource(error) }
}

/// Original TypedArray.getLayoutDimension(int,String) over its exact obtain-time
/// value/metrics and live mXml object. Its position callback is read only on the
/// original non-integer/non-dimension/non-attribute branch, never pre-evaluated.
/// # Safety
/// The same-version Theme, source, value and name are live synchronous borrows.
/// position_context and its callback remain valid on this stack; neither escapes.
/// Success alone initializes output; a reported original exception is retained by
/// the failure receiver before this call releases its one local reference.
// API: M:android.content.res.TypedArray#getLayoutDimension(int,String)
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_array_layout_dimension(
    theme: *const c_void, source: *const native_application_abi::Reference,
    value: *const StyledValue, index: i32, name: *const u16, name_length: usize,
    position_context: *mut c_void,
    position: unsafe extern "C" fn(*mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize, bool), *mut c_void) -> *mut c_void,
    output: *mut i32, failure: *const native_resources_read_abi::ReadFailure) -> i32 {
    let result = (|| -> Result<i32, ThemeColorFailure> {
        let value = *value;
        if (0x10..=0x1f).contains(&value.data_type) { return Ok(value.data as i32); }
        let source = &*(*source).as_ptr().cast::<TypedArraySource>();
        if value.data_type == 5 {
            let pixels = source.dimension(value.data)?;
            return Ok(native_framework_resources::typed_value::complex_to_dimension_pixel_size(
                value.data, pixels));
        }
        let mut message = if value.data_type == 2 {
            // getValueAt writes the original shared mValue prefix. TYPE_ATTRIBUTE
            // never loads a string; sourceResourceId is committed at its final point.
            let old_text = {
                let mut selected = source.value.lock().unwrap_or_else(|error| error.into_inner());
                selected.data_type = value.data_type;
                selected.data = value.data;
                selected.asset_cookie = if value.cookie == u32::MAX { -1 }
                    else { value.cookie.wrapping_add(1) as i32 };
                selected.resource_id = value.resource_id;
                selected.changing_configurations =
                    native_activity_info_config::from_native(value.changing_configurations);
                selected.density = value.density;
                selected.string = None;
                selected.source_resource_id = value.source_resource_id;
                selected.text.take()
            };
            drop(old_text);
            format!("Failed to resolve attribute at index {index}: {}, theme=",
                typed_value_string(value)).to_utf16_vec()
        } else {
            // API: M:android.content.res.TypedArray#getLayoutDimension(int,String)
            unsafe extern "C" fn emit(output: *mut c_void, text: *const u16,
                length: usize, present: bool) {
                let value = &mut *output.cast::<Option<Option<Vec<u16>>>>();
                *value = Some(if !present { None } else if length == 0 { Some(Vec::new()) }
                    else { Some(std::slice::from_raw_parts(text, length).to_vec()) });
            }
            let mut description: Option<Option<Vec<u16>>> = None;
            let thrown = position(position_context, emit,
                (&mut description as *mut Option<Option<Vec<u16>>>).cast());
            if !thrown.is_null() {
                return Err(ThemeColorFailure::Original(
                    native_handler_runtime::CallbackFailure::from_owned_handle(thrown)));
            }
            let description = description.ok_or_else(|| PackageResourcesError::InvalidFacts(
                "TypedArray position callback omitted its actual result".to_owned()))?;
            let mut message = description.unwrap_or_else(|| "null".to_utf16_vec());
            message.extend(": You must supply a ".encode_utf16());
            if name.is_null() { message.extend("null".encode_utf16()); }
            else if name_length != 0 { message.extend_from_slice(std::slice::from_raw_parts(name, name_length)); }
            message.extend(" attribute., theme=".encode_utf16());
            message
        };
        if theme.is_null() { message.extend("null".encode_utf16()); }
        else { message.extend((*theme.cast::<Theme>()).to_string_units()?); }
        Err(ThemeColorFailure::Original(native_throwable_sdk::unsupported_operation_message(Some(&message))))
    })();
    styled_read_result(result, output, failure)
}

fn resource_callback_failure(error: PackageResourcesError)
    -> native_handler_runtime::CallbackFailure {
    let mut error = package_resources::resource_read_error(error);
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => native_handler_runtime::CallbackFailure::new(error),
    }
}

fn append(output: &mut Vec<u16>, text: &str) { output.extend(text.encode_utf16()); }

/// TypedValue.toString for the non-string TYPE_ATTRIBUTE branch of getColor. The native
/// STYLE cookie is converted back to its original TypedArray Java cookie before formatting.
fn typed_value_string(value: StyledValue) -> String {
    let mut output = format!("TypedValue{{t=0x{:x}/d=0x{:x}", value.data_type, value.data);
    let cookie = if value.cookie == u32::MAX { -1 } else { value.cookie.wrapping_add(1) as i32 };
    if cookie != 0 { output.push_str(&format!(" a={cookie}")); }
    if value.resource_id != 0 { output.push_str(&format!(" r=0x{:x}", value.resource_id)); }
    output.push('}');
    output
}

/// Original public Resources.Theme.setTo on the same retained destination and source Themes.
/// Null source produces the real original NPE; null return completes the original void method.
/// A failure transfers one owned original Runtime lease. CPP SetTo's ignored expected result
/// is not translated into an exception or success/failure protocol.
/// # Safety
/// theme is a live reference from this owner, and other is either such a live reference or
/// null. Both owner images and borrowed references remain live throughout this call.
// API: M:android.content.res.Resources.Theme#setTo(android.content.res.Resources.Theme)
#[no_mangle]
pub unsafe extern "C" fn native_resources_theme_set_to(theme: *const c_void,
    other: *const c_void) -> *mut c_void {
    match (*theme.cast::<Theme>()).set_to(other.cast::<Theme>().as_ref()) {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Creates a Theme on a borrowed Resources reference; null denotes the original system Resources.
/// # Safety
/// The package reference is live for the call. Output is writable uninitialized
/// storage. Success transfers the original Theme lease. Failure leaves output untouched.
// API: M:android.content.res.Resources#newTheme()
#[no_mangle]
pub unsafe extern "C" fn native_resources_new_theme(resource: *const c_void,
    output: *mut native_system_resources_client::Theme) -> *mut c_void {
    let result = (|| {
        let parent = if resource.is_null() {
            ParentResources::System(ensure_system()?)
        } else {
            ParentResources::Package(unsafe { package_resources::resource_reference(resource) })
        };
        Theme::create(parent)
    })();
    match result {
        Ok(theme) => {
            unsafe { output.write(theme.sdk_reference()) };
            std::ptr::null_mut()
        }
        Err(cause) => cause.into_owned_handle(),
    }
}

// Same public newTheme object's source operations are resident in the original Framework
// owner. APP client wrappers never become source objects or expose their Arc layout.
// API: M:android.content.res.Resources#newTheme()
unsafe extern "C" fn retain_theme_object(theme: *const c_void) {
    Arc::increment_strong_count(theme.cast::<Theme>());
}

/// Original Theme.resolveAttribute on the same canonical Theme and caller-owned
/// TypedValue fields. False does not replace the caller's layout ID; true may
/// carry resourceId zero. StringBlock identity and errors remain in their owner.
/// # Safety
/// The SDK Theme pair is a live original Framework result; retain the complete
/// Context/component/image on its original calling owner through pool callbacks
/// and failure release. No output field loan may span this call.
#[cfg(target_os = "android")]
pub unsafe fn resolve_theme_attribute(theme: &native_system_resources_client::Theme,
    attribute: u32, output: &native_framework_resources::AssetManagerValue, resolve_refs: bool)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    // The SDK Theme owns a checked lease to this exact original Theme.
    unsafe { &*theme.borrowed_handle().cast::<Theme>() }.resolve_attribute(attribute, output, resolve_refs)
}

/// # Safety
/// Releases exactly one transferred Theme reference from native_resources_new_theme.
// API: M:android.content.res.Resources#newTheme()
unsafe extern "C" fn release_theme_object(theme: *const c_void) {
    drop(Arc::from_raw(theme.cast::<Theme>()));
}

/// # Safety
/// The Theme reference remains live for the synchronous original native query.
#[no_mangle]
pub unsafe extern "C" fn native_resources_theme_changing_configurations(theme: *const c_void)
    -> u32 {
    (*theme.cast::<Theme>()).changing_configurations()
}

/// # Safety
/// The Theme reference remains live; failure transfers one original owned callback failure.
#[no_mangle]
pub unsafe extern "C" fn native_resources_theme_rebase_current(theme: *const c_void) -> *mut c_void {
    (*theme.cast::<Theme>()).rebase_current().err()
        .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// # Safety
/// The Theme reference remains live. A non-null result transfers the same owned CF.
#[no_mangle]
pub unsafe extern "C" fn native_resources_theme_apply(theme: *const c_void, id: u32, force: bool)
    -> *mut c_void {
    (*theme.cast::<Theme>()).apply(id, force).err()
        .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Resolves a null AttributeSet through the same retained Theme and owning AssetManager.
/// # Safety
/// The Theme, input attributes, output array and source slot remain live for the call.
/// A non-null result transfers the original owned failure to the caller.
// API: M:android.content.res.Resources.Theme#obtainStyledAttributes(android.util.AttributeSet,int[],int,int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_theme_obtain_styled_null(theme: *const c_void,
    attributes: *const u32, count: usize, def_style_attribute: u32, def_style_resource: u32,
    output: *mut StyledValue, source: *mut native_application_abi::Reference) -> *mut c_void {
    if theme.is_null() || (count != 0 && (attributes.is_null() || output.is_null())) {
        return native_handler_runtime::CallbackFailure::new(PackageResourcesError::Bridge(
            "invalid themed attribute arguments".to_owned())).into_owned_handle();
    }
    let attributes = if count == 0 { &[] } else { std::slice::from_raw_parts(attributes, count) };
    let output = if count == 0 { &mut [] } else { std::slice::from_raw_parts_mut(output, count) };
    match (*theme.cast::<Theme>()).obtain_styled_null(attributes, def_style_attribute,
        def_style_resource, output) {
        Ok(retained) => { source.write(typed_array_source_reference(retained)); std::ptr::null_mut() },
        Err(cause) => cause.into_owned_handle(),
    }
}

/// Resolves a current System XML START_TAG through this exact Context Theme and AssetManager.
/// # Safety
/// Both retained owner handles and all input/output buffers remain live and exclusive for the
/// synchronous call; the XML cursor is not advanced or retained. Only success
/// initializes source. A non-null result owns the original failure and its root.
// API: M:android.content.res.Resources.Theme#obtainStyledAttributes(android.util.AttributeSet,int[],int,int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_theme_obtain_styled_xml(theme: *const c_void,
    xml: *const c_void, attributes: *const u32, count: usize, def_style_attribute: u32,
    def_style_resource: u32, output: *mut StyledValue,
    source: *mut native_application_abi::Reference) -> *mut c_void {
    if theme.is_null() || (count != 0 && (attributes.is_null() || output.is_null())) {
        return native_handler_runtime::CallbackFailure::new(PackageResourcesError::Bridge(
            "invalid themed XML attribute arguments".to_owned())).into_owned_handle();
    }
    let attributes = if count == 0 { &[] } else { std::slice::from_raw_parts(attributes, count) };
    let output = if count == 0 { &mut [] } else { std::slice::from_raw_parts_mut(output, count) };
    match (*theme.cast::<Theme>()).styled_xml_source(xml, attributes, def_style_attribute, def_style_resource, output) {
        Ok(retained) => {
            #[cfg(target_os = "android")]
            let retained = retained.with_xml(super::resource_xml::borrow_parser_reference(xml));
            source.write(typed_array_source_reference(retained));
            std::ptr::null_mut()
        },
        Err(cause) => cause.into_owned_handle(),
    }
}

impl Theme {
    // The XML cursor remains borrowed for AttributeResolution without advancing it.
    unsafe fn styled_xml_source(&self, xml: *const c_void, attributes: &[u32],
        def_style_attribute: u32, def_style_resource: u32, output: &mut [StyledValue])
        -> Result<TypedArraySource, native_handler_runtime::CallbackFailure> {
        super::resource_xml::with_current_native_parser_classified(xml, |parser| {
            self.obtain_styled_xml(parser, attributes, def_style_attribute, def_style_resource, output)
        })
    }
}

/// Retrieves a selected TypedArray TYPE_STRING through its obtain-time AssetManager.
/// # Safety
/// source is the live original TypedArray lease, and the callback copies the borrowed
/// pooled string synchronously. The existing String error boundary is unchanged.
#[no_mangle]
pub unsafe extern "C" fn native_resources_theme_pooled_string(source: *const native_application_abi::Reference,
    cookie: i32, index: u32,
    callback: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool, context: *mut c_void,
    error: *mut c_char, capacity: usize) -> bool {
    if source.is_null() {
        report_error(error, capacity, "null TypedArray source for pooled string");
        return false;
    }
    match (*(*source).as_ptr().cast::<TypedArraySource>()).pooled_string(cookie, index, callback, context) {
        Ok(()) => true,
        Err(cause) => { report_error(error, capacity, &cause.to_string()); false }
    }
}
/// Converts an already-selected TYPE_DIMENSION with its originating ResourcesImpl metrics.
/// # Safety
/// The obtain-time source and writable output/error storage remain live for this call.
#[no_mangle]
pub unsafe extern "C" fn native_resources_theme_dimension(source: *const native_application_abi::Reference, data: u32,
    output: *mut f32, error: *mut c_char, capacity: usize) -> bool {
    if source.is_null() || output.is_null() {
        report_error(error, capacity, "invalid themed dimension arguments");
        return false;
    }
    match (*(*source).as_ptr().cast::<TypedArraySource>()).dimension(data) {
        Ok(value) => { *output = value; true }
        Err(cause) => { report_error(error, capacity, &cause.to_string()); false }
    }
}
