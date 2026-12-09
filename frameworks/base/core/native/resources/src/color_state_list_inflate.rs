// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ColorStateList.createFromXml/inflate's original selector and item traversal.
use super::color_state_list_abi::NativeColorAttribute;
#[cfg(not(native_framework_libcore))]
use super::color_state_list_abi::NativeColorInflationSource;
#[cfg(native_framework_libcore)]
use native_color_state_list_client::ColorStateList as SdkColorStateList;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::{retain, ColorStateList};
use native_framework_resources::{
    typed_array, CompiledXmlAttribute, CompiledXmlEvent, CompiledXmlEventKind, PackageResourcesError,
};
#[cfg(not(native_framework_libcore))]
use native_framework_resources::XmlParserHandle;
#[cfg(native_framework_libcore)]
use native_framework_resources::{CompiledResourceXml, StyledResourceValue};
use std::ffi::c_void;
#[cfg(not(native_framework_libcore))]
use std::ffi::{c_char, CStr};
use std::sync::{Arc, Mutex};

// API-34 R.styleable.ColorStateListItem, in resource-ID order.
const ITEM_ATTRIBUTES: [u32; 3] = [0x010101a5, 0x0101031f, 0x01010647];

fn failure(message: impl Into<String>) -> PackageResourcesError {
    PackageResourcesError::Bridge(message.into())
}

fn parser_failure(message: String) -> PackageResourcesError {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    // Actual ColorStateList XmlPullParserException throw: capture at the producer,
    // before the ResourcesImpl catch, rather than reconstructing a bridge String.
    let trace = unsafe { native_stack_trace_capture() };
    let data = unsafe { leaf::native_throwable_leaf_create(
        native_throwable_text_abi::Description::utf8("org.xmlpull.v1.XmlPullParserException",
            Some(&message)).with_catch_membership(
                native_throwable_text_abi::CatchMembership::XmlPullParser), trace) };
    let result = ConstructorResult { reference: ThrowableReference { data,
        retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
        readout: BorrowedException { context: data, operations: LocalExceptionReadout { print_no_args: None,
            describe: Some(leaf::native_throwable_leaf_describe_utf8),
            print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
            unknown_host: false, dead_system: false, thread_death: false,
            runtime_exception: false, java_error: false,
        } } }, failure: std::ptr::null_mut() };
    PackageResourcesError::Original { failure: unsafe { native_throwable_sdk::constructor_failure(result) },
        not_found: false, is_exception: true }
}

#[cfg(not(native_framework_libcore))]
fn callback_error(error: &[c_char]) -> PackageResourcesError {
    // Every callback receives a zero-initialized error buffer with its exact writable capacity.
    let text = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
    failure(if text.is_empty() {
        "ColorStateList resource callback failed"
    } else {
        &text
    })
}

trait Selector {
    fn next_event(&mut self) -> Result<CompiledXmlEvent, PackageResourcesError>;
    fn attributes(&self) -> Result<Vec<CompiledXmlAttribute>, PackageResourcesError>;
    fn read_item(&mut self) -> Result<[NativeColorAttribute; 3], PackageResourcesError>;
    fn load_item_color(&mut self) -> Result<u32, PackageResourcesError>;
}

#[cfg(not(native_framework_libcore))]
struct ReferenceSelector<'a> {
    parser: &'a mut XmlParserHandle,
    source: &'a NativeColorInflationSource,
}

#[cfg(not(native_framework_libcore))]
impl Selector for ReferenceSelector<'_> {
    fn next_event(&mut self) -> Result<CompiledXmlEvent, PackageResourcesError> {
        self.parser.next_event()
    }

    fn attributes(&self) -> Result<Vec<CompiledXmlAttribute>, PackageResourcesError> {
        self.parser.attributes()
    }

    fn read_item(&mut self) -> Result<[NativeColorAttribute; 3], PackageResourcesError> {
        let mut values = [NativeColorAttribute::default(); 3];
        let mut error = [0 as c_char; 512];
        let source = self.source;
        // The reference source borrows both arrays for this synchronous callback.
        if unsafe {
            (source.read_attributes)(
                source.context,
                ITEM_ATTRIBUTES.as_ptr(),
                ITEM_ATTRIBUTES.len(),
                values.as_mut_ptr(),
                error.as_mut_ptr(),
                error.len(),
            )
        } {
            Ok(values)
        } else {
            Err(callback_error(&error))
        }
    }

    fn load_item_color(&mut self) -> Result<u32, PackageResourcesError> {
        let mut error = [0 as c_char; 512];
        let source = self.source;
        // Index zero is the color in the still-live original TypedArray scope.
        let handle = unsafe {
            (source.load_color)(source.context, 0, error.as_mut_ptr(), error.len())
        };
        if handle.is_null() {
            return Err(callback_error(&error));
        }
        // load_color transfers one handle allocated by this ColorStateList owner.
        let value = unsafe { Box::from_raw(handle.cast::<Arc<ColorStateList>>()) };
        Ok(value.default_color)
    }
}

#[cfg(native_framework_libcore)]
struct ResourceSelector<'a, Read, Load> {
    parser: &'a mut CompiledResourceXml,
    read: Read,
    load: Load,
    values: Vec<StyledResourceValue>,
}

#[cfg(native_framework_libcore)]
impl<Read, Load> Selector for ResourceSelector<'_, Read, Load>
where
    Read: FnMut(&mut CompiledResourceXml, &[u32])
        -> Result<Vec<StyledResourceValue>, PackageResourcesError>,
    Load: FnMut(&StyledResourceValue) -> Result<SdkColorStateList, PackageResourcesError>,
{
    fn next_event(&mut self) -> Result<CompiledXmlEvent, PackageResourcesError> {
        self.parser.next_event()
    }

    fn attributes(&self) -> Result<Vec<CompiledXmlAttribute>, PackageResourcesError> {
        self.parser.attributes()
    }

    fn read_item(&mut self) -> Result<[NativeColorAttribute; 3], PackageResourcesError> {
        let values = resource_callback(|| (self.read)(self.parser, &ITEM_ATTRIBUTES))?;
        let [color, alpha, lightness] = values.as_slice() else {
            return Err(failure("ColorStateList attribute count mismatch"));
        };
        let fields = [color, alpha, lightness].map(|value| NativeColorAttribute {
            data_type: u32::from(value.data_type()),
            data: value.data(),
            native_configurations: value.changing_configurations(),
        });
        self.values = values;
        Ok(fields)
    }

    fn load_item_color(&mut self) -> Result<u32, PackageResourcesError> {
        // Preserve the selected cookie and source for the recursive TypedArray read.
        resource_callback(|| (self.load)(&self.values[0])).map(|color| color.default_color())
    }
}

#[cfg(native_framework_libcore)]
fn resource_callback<T>(
    call: impl FnOnce() -> Result<T, PackageResourcesError>,
) -> Result<T, PackageResourcesError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(call))
        .unwrap_or_else(|_| Err(failure("ColorStateList resource callback panicked")))
}

/// ResourcesImpl supplies the selected values and the same live XML cursor.
#[cfg(native_framework_libcore)]
pub(crate) fn inflate_complex(
    parser: &mut CompiledResourceXml,
    read: impl FnMut(&mut CompiledResourceXml, &[u32])
        -> Result<Vec<StyledResourceValue>, PackageResourcesError>,
    load: impl FnMut(&StyledResourceValue) -> Result<SdkColorStateList, PackageResourcesError>,
) -> Result<Option<SdkColorStateList>, PackageResourcesError> {
    let mut source = ResourceSelector { parser, read, load, values: Vec::new() };
    let result = inflate(&mut source, true)?;
    Ok(result.map(|value| {
        let handle = std::ptr::NonNull::new(retain(Arc::new(value)))
            .expect("the ColorStateList owner provides a retention handle");
        // The created retention belongs to the SDK result.
        unsafe { SdkColorStateList::from_native_handle(handle) }
    }))
}

pub(super) fn modulate(
    base_color: u32,
    alpha: f32,
    l_star: f32,
) -> u32 {
    let valid_l_star = (0.0..=100.0).contains(&l_star);
    if alpha == 1.0 && !valid_l_star {
        return base_color;
    }
    let alpha = (((base_color >> 24) as f32 * alpha + 0.5_f32) as i32).clamp(0, 255) as u32;
    let base_color = if valid_l_star {
        let cam = crate::native_internal_graphics_color_utils::color_to_cam(base_color as i32);
        crate::native_internal_graphics_color_utils::cam_to_color(cam.hue(), cam.chroma(), l_star) as u32
    } else { base_color };
    (base_color & 0x00ff_ffff) | (alpha << 24)
}

fn inflate(
    parser: &mut impl Selector,
    complex: bool,
) -> Result<Option<ColorStateList>, PackageResourcesError> {
    loop {
        let event = parser.next_event()?;
        match event.kind {
            CompiledXmlEventKind::StartTag => {
                if event.name.as_deref() != Some("selector") {
                    if complex {
                        return if event.name.as_deref() == Some("gradient") {
                            Err(failure("GradientColor inflation is not attached to this ResourcesImpl projection"))
                        } else { Ok(None) };
                    }
                    return Err(parser_failure(format!(
                        "Binary XML file line #{}: invalid color state list tag {}",
                        event.line_number, event.name.as_deref().unwrap_or("")
                    )));
                }
                break;
            }
            CompiledXmlEventKind::EndDocument => {
                return Err(parser_failure("No start tag found".to_owned()))
            }
            _ => {}
        }
    }
    let mut depth = 1;
    let mut states = Vec::new();
    let mut colors = Vec::new();
    let mut theme_attrs = Vec::new();
    let mut changing_configurations = 0;
    loop {
        let event = parser.next_event()?;
        match event.kind {
            CompiledXmlEventKind::EndDocument => break,
            CompiledXmlEventKind::EndTag => {
                if depth == 1 {
                    break;
                }
                depth -= 1;
                continue;
            }
            CompiledXmlEventKind::StartTag => depth += 1,
            _ => continue,
        }
        if depth != 2 || event.name.as_deref() != Some("item") {
            continue;
        }

        let mut values = parser.read_item()?;
        let unresolved = typed_array::extract_theme_attrs(&mut values);
        let base_color = typed_array::get_color(values[0], 0xffff_00ff, || parser.load_item_color())?;
        let alpha = typed_array::get_float(values[1], 1.0)?;
        let l_star = typed_array::get_float(values[2], -1.0)?;
        changing_configurations |= typed_array::changing_configurations(&values);
        let mut spec = Vec::new();
        for attribute in parser.attributes()? {
            if ITEM_ATTRIBUTES.contains(&attribute.name_resource_id) {
                continue;
            }
            let id = attribute.name_resource_id as i32;
            spec.push(if attribute.boolean_value(false) {
                id
            } else {
                id.wrapping_neg()
            });
        }
        colors.push(modulate(base_color, alpha, l_star));
        states.push(Some(spec));
        theme_attrs.push(unresolved);
    }
    let mut result = ColorStateList::new(states.into(), colors);
    result.changing_configurations = changing_configurations;
    if theme_attrs.iter().any(Option::is_some) {
        result.theme_attrs = Some(
            theme_attrs
                .into_iter()
                .map(|row| row.map(|row| Arc::new(Mutex::new(row))))
                .collect(),
        );
    }
    Ok(Some(result))
}

/// Original same-platform selector inflation, preserving its real XmlPullParserException
/// value before ResourcesImpl's catch adds a NotFoundException with that same cause.
/// # Safety
/// Parser and the existing NativeColorInflationSource are borrowed synchronously. Source
/// pointer must have that existing layout, and every returned handle is independently owned.
#[cfg(not(native_framework_libcore))]
pub unsafe fn inflate_from_borrowed_source(parser: *mut c_void, source: *const c_void)
    -> Result<*mut c_void, PackageResourcesError> {
    let source = source.cast::<NativeColorInflationSource>().as_ref()
        .ok_or_else(|| failure("ColorStateList source is null"))?;
    XmlParserHandle::with_borrowed(parser, |parser|
        inflate(&mut ReferenceSelector { parser, source }, false))
        .map(|value| retain(Arc::new(value.expect("ColorStateList's own selector constructor"))))
}

/// ResourcesImpl's original root dispatch. An unknown tag has the original nullable result;
/// the unported GradientColor branch remains explicit, not a synthesized selector failure.
/// # Safety
/// Same synchronous parser/source and independent owned-handle contract as above.
#[cfg(not(native_framework_libcore))]
pub unsafe fn inflate_complex_from_borrowed_source(parser: *mut c_void, source: *const c_void)
    -> Result<Option<*mut c_void>, PackageResourcesError> {
    let source = source.cast::<NativeColorInflationSource>().as_ref()
        .ok_or_else(|| failure("ColorStateList source is null"))?;
    XmlParserHandle::with_borrowed(parser, |parser|
        inflate(&mut ReferenceSelector { parser, source }, true))
        .map(|value| value.map(|value| retain(Arc::new(value))))
}

/// Inflates a fresh ColorStateList, retaining unresolved attributes for later original theme use.
///
/// # Safety
/// Parser must be live and positioned before its root. Source callbacks/context are synchronous,
/// retain no borrowed arguments, and may recurse into ResourcesImpl but not this parser cursor.
/// Error must span capacity writable bytes. The returned reference must be released once.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_color_state_list_inflate(
    parser: *mut c_void,
    source: *const NativeColorInflationSource,
    error: *mut c_char,
    capacity: usize,
) -> *mut c_void {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        inflate_from_borrowed_source(parser, source.cast())
    }))
    .unwrap_or_else(|_| Err(failure("ColorStateList inflation panicked")));
    match result {
        Ok(value) => value,
        Err(cause) => {
            if !error.is_null() && capacity > 0 {
                let message = cause.to_string();
                let count = message.len().min(capacity - 1);
                std::ptr::copy_nonoverlapping(message.as_ptr(), error.cast::<u8>(), count);
                *error.add(count) = 0;
            }
            std::ptr::null_mut()
        }
    }
}
