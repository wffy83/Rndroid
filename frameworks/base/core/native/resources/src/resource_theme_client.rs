// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless Resources.Theme references to the one shared Resources owner image.
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::{c_char, c_void, CStr};
#[cfg(target_os = "android")]
use std::ptr::NonNull;
use super::resource_xml_client::XmlResourceParser;

extern "C" {
    #[cfg(target_os = "android")]
    fn native_resources_typed_array_font(theme: *const c_void,
        source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        xml_string_failed: bool, attribute_index: i32, present: *mut bool,
        output: *mut native_application_abi::Reference,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    #[cfg(target_os = "android")]
    fn native_resources_styled_array_string(
        source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        xml_string_failed: bool, emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool),
        context: *mut c_void, failure: *const native_resources_read_abi::ReadFailure) -> i32;
    #[cfg(target_os = "android")]
    fn native_resources_typed_array_text(
        source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        xml_string_failed: bool, emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool),
        context: *mut c_void, failure: *const native_resources_read_abi::ReadFailure) -> i32;
    #[cfg(target_os = "android")]
    fn native_resources_typed_array_color_state_list(theme: *const c_void,
        source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        xml_string_failed: bool, attribute_index: i32, output: *mut *mut c_void,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    #[cfg(target_os = "android")]
    fn native_resources_typed_array_peek_value(
        source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        xml_string_failed: bool, present: *mut bool, data: *mut u32,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    #[cfg(target_os = "android")]
    fn native_resources_typed_array_drawable(theme: *const c_void,
        source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        xml_string_failed: bool,
        attribute_index: i32,
        api_present:*mut bool,api_output:*mut native_drawable_client::class_abi::DrawableValue,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    fn native_resources_new_theme(resources: *const c_void,
        output: *mut Theme) -> *mut c_void;
    fn native_resources_theme_set_to(theme: *const c_void, other: *const c_void) -> *mut c_void;
    fn native_resources_theme_changing_configurations(theme: *const c_void) -> u32;
    fn native_resources_theme_rebase_current(theme: *const c_void) -> *mut c_void;
    fn native_resources_theme_apply(theme: *const c_void, id: u32, force: bool) -> *mut c_void;
    fn native_resources_theme_obtain_styled_null(theme: *const c_void,
        attributes: *const u32, count: usize, def_style_attribute: u32, def_style_resource: u32,
        output: *mut StyledValue, source: *mut native_application_abi::Reference) -> *mut c_void;
    fn native_resources_theme_obtain_styled_xml(theme: *const c_void, xml: *const c_void,
        attributes: *const u32, count: usize, def_style_attribute: u32, def_style_resource: u32,
        output: *mut StyledValue, source: *mut native_application_abi::Reference) -> *mut c_void;
    #[cfg(not(target_os = "android"))]
    fn native_resources_theme_pooled_string(source: *const native_application_abi::Reference, cookie: i32, index: u32,
        receive: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool, context: *mut c_void,
        error: *mut c_char, capacity: usize) -> bool;
    fn native_resources_theme_dimension(source: *const native_application_abi::Reference, data: u32, output: *mut f32,
        error: *mut c_char, capacity: usize) -> bool;
    fn native_resources_typed_array_integer(source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        fallback: i32, output: *mut i32,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    fn native_resources_typed_array_strict_integer(theme: *const c_void,
        source: *const native_application_abi::Reference, value: *const StyledValue,
        index: i32, fallback: i32, output: *mut i32,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    fn native_resources_typed_array_boolean(source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        fallback: bool, output: *mut bool,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    fn native_resources_typed_array_float(source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        fallback: f32, output: *mut f32,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    fn native_resources_typed_array_color(theme: *const c_void,
        source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        attribute_index: i32, fallback: i32, output: *mut i32,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    fn native_resources_typed_array_dimension(theme: *const c_void,
        source: *const native_application_abi::Reference, value: *const StyledValue,
        index: i32, fallback: f32, output: *mut f32,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    fn native_resources_typed_array_dimension_pixel_offset(theme: *const c_void,
        source: *const native_application_abi::Reference, value: *const StyledValue,
        index: i32, fallback: i32, output: *mut i32,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    fn native_resources_typed_array_dimension_pixel_size(theme: *const c_void,
        source: *const native_application_abi::Reference, value: *const StyledValue,
        index: i32, fallback: i32, output: *mut i32,
        failure: *const native_resources_read_abi::ReadFailure) -> i32;
    #[cfg(target_os = "android")]
    fn native_resources_typed_array_layout_dimension(theme: *const c_void,
        source: *const native_application_abi::Reference, value: *const StyledValue,
        index: i32, name: *const u16, name_length: usize,
        position_context: *mut c_void,
        position: unsafe extern "C" fn(*mut c_void,
            unsafe extern "C" fn(*mut c_void, *const u16, usize, bool), *mut c_void) -> *mut c_void,
        output: *mut i32, failure: *const native_resources_read_abi::ReadFailure) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
#[allow(dead_code)]
pub(super) struct StyledValue {
    data_type: u32,
    data: u32,
    cookie: u32,
    resource_id: u32,
    changing_configurations: u32,
    density: u32,
    source_resource_id: u32,
}

/// One `Resources.Theme.obtainStyledAttributes(null, attrs, defStyleAttr, defStyleRes)` result.
/// The resolved values are snapshotted at obtain-time; recycle releases the retained Theme.
#[doc(hidden)]
pub struct TypedArrayData {
    theme: Option<Theme>,
    // The original obtain-time Assets/metrics references; no APP can read its owner layout.
    source: Option<native_application_abi::SharedReference>,
    values: Vec<StyledValue>,
    // TypedArray.mXml uses the same XmlBlock pool for a selected XML TYPE_STRING; capture its
    // value before caller's finally-close, retaining any read failure for getString's time.
    #[cfg(not(target_os = "android"))]
    xml_strings: Vec<Option<Result<String, String>>>,
    // Original mXml membership, distinct from an absent selected pool entry.
    #[cfg(not(target_os = "android"))]
    xml_present: bool,
}

/// Same original array, with its cursor's type confined to the field that uses it.
/// Data stays inline: no second object, allocation, retain or copied state.
pub struct ThemedTypedArray<Xml = XmlResourceParser> {
    data: TypedArrayData,
    // Original mXml object, not an obtain-time line number. The actual Layout SDK
    // lease retains this same cursor after close, so a reached position read sees
    // its original closed-document exception. Legacy unique cursors retain their
    // explicit unpaired projection diagnosis until this actual member is read.
    #[cfg(target_os = "android")]
    xml: Option<Result<Xml, native_handler_runtime::CallbackFailure>>,
    #[cfg(not(target_os = "android"))]
    xml_type: std::marker::PhantomData<Xml>,
}

/// Type fact of a TypedArray obtained with a null AttributeSet. No value of this
/// type exists: an XML-bearing array cannot be converted to this representation.
#[doc(hidden)]
pub enum NoXmlAttributes {}

/// The same original TypedArray, with its null mXml expressed in the Rust type.
/// Theme/source/rows/recycled state are neither copied nor independently owned.
pub type NullAttributeSetTypedArray = ThemedTypedArray<NoXmlAttributes>;

/// Same-cursor position read used only by TypedArray.getLayoutDimension's error path.
#[doc(hidden)]
pub trait TypedArrayXmlPosition {
    /// Original AttributeSet.getPositionDescription, including its same failure.
    fn position_description(&self)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure>;
}
impl TypedArrayXmlPosition for XmlResourceParser {
    fn position_description(&self)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        XmlResourceParser::position_description(self)
    }
}
impl TypedArrayXmlPosition for NoXmlAttributes {
    fn position_description(&self)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        match *self {}
    }
}

/// getFont's actual Resources failure, keeping its original throwable and the
/// catch fact supplied by the concrete Resources/constructor producer.
pub struct FontReadError {
    failure: native_handler_runtime::CallbackFailure,
    expected: bool,
}
impl FontReadError {
    fn other(failure: native_handler_runtime::CallbackFailure) -> Self {
        Self { failure, expected: false }
    }
    /// Only an original NotFound or the declared UOE constructor fact is caught
    /// by TextView.readTextAppearance. Unknown Native/String failures escape.
    pub fn is_expected(&self) -> bool { self.expected }
    /// Transfers the same owned throwable, with no message-based reconstruction.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure { self.failure }
}

impl TypedArrayData {
    /// Borrows this exact obtain-time source and selected STYLE7 row for the
    /// original same-Framework Resources owner. This creates no Text/Spanned,
    /// pool/cache or XML snapshot and exposes no other owner's Rust layout.
    #[doc(hidden)]
    pub fn original_text_value(&self, index: usize)
        -> Result<(&native_application_abi::Reference, [u32; 7]), native_handler_runtime::CallbackFailure> {
        let value = self.selected_value(index)?;
        Ok((self.source.as_ref().expect("live original TypedArray source").as_reference(), [value.data_type,
            value.data, value.cookie, value.resource_id, value.changing_configurations,
            value.density, value.source_resource_id]))
    }
    /// Original getFont's nullable result. A family-name string such as sans-serif
    /// returns null; a successful font object adopts its same Framework-issued
    /// Reference, never a native Typeface pointer or an APP owner allocation.
    #[cfg(target_os = "android")]
    pub fn get_font(&self, index: usize)
        -> Result<Option<native_typeface_client::Typeface>, FontReadError> {
        let theme = self.live_theme().map_err(FontReadError::other)?;
        let value = self.selected_value(index).map_err(FontReadError::other)?;
        // The shared Android source reads the original XmlBlock pool at this call.
        // Legacy UTF-8 projection arguments belong only to the host reader.
        let (pointer, length, present, failed) = (std::ptr::null(), 0, false, false);
        let mut output = std::mem::MaybeUninit::uninit();
        let mut output_present = false;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_font(theme.borrowed_handle(),
            self.source.as_ref().expect("live array retains original source").as_reference(), &value,
            pointer, length, present, failed, index as i32, &mut output_present,
            output.as_mut_ptr(), &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        let not_found = failure.as_ref().map_or(false, |failure| failure.not_found);
        finish_styled_read(status, output_present, failure).map(|present| present.then(|| unsafe {
            native_typeface_client::Typeface::from_owned_reference(output.assume_init())
        })).map_err(|failure| {
            // This is the declared original leaf's Parcel classification, not
            // a Binder transport result or its diagnostic class-name string.
            let unsupported = native_throwable_sdk::borrowed_readout(&failure)
                .and_then(|readout| unsafe { readout.root() })
                .and_then(|root| unsafe { root.description.as_ref() })
                .map_or(false, |description| description.parcel_exception_code() == Some(-7));
            FontReadError { failure, expected: not_found || unsupported }
        })
    }

    /// UTF-16 projection of the original getText. Original Framework controls
    /// use the rich same-object getter; this legacy SDK view copies only units.
    #[cfg(target_os = "android")]
    pub fn get_text_units(&self, index: usize)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        self.text_units(index, false)
    }

    /// Original getString, retaining typed errors and its non-string mValue prefix.
    #[cfg(target_os = "android")]
    pub fn get_string_classified(&self, index: usize)
        -> Result<Option<String>, native_handler_runtime::CallbackFailure> {
        self.text_units(index, true)?.map(|units| String::from_utf16(&units)
            .map_err(|_| native_handler_runtime::CallbackFailure::new(
                native_resources_read_abi::ResourceReadError { not_found: false, original: None,
                    message: "TypedArray string cannot cross the existing UTF-8 caller boundary".to_owned() })))
            .transpose()
    }

    /// Original getString UTF-16 value, preserving isolated surrogates rather
    /// than forcing the unrelated legacy UTF-8 caller representation.
    #[cfg(target_os = "android")]
    #[inline(never)]
    pub fn get_string_units_classified(&self, index: usize)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        self.text_units(index, true)
    }

    #[cfg(target_os = "android")]
    fn text_units(&self, index: usize, as_string: bool)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        // API: M:android.content.res.TypedArray#getText(int), M:android.content.res.TypedArray#getString(int)
        unsafe extern "C" fn receive(context: *mut c_void, value: *const u16,
            length: usize, present: bool) {
            let text = if !present { None } else if length == 0 { Some(Vec::new()) }
                else { Some(std::slice::from_raw_parts(value, length).to_vec()) };
            *context.cast::<Option<Option<Vec<u16>>>>() = Some(text);
        }
        let value = self.selected_value(index)?;
        // The shared Android source reads the original XmlBlock pool at this call.
        // Legacy UTF-8 projection arguments belong only to the host reader.
        let (pointer, length, present, failed) = (std::ptr::null(), 0, false, false);
        let mut output: Option<Option<Vec<u16>>> = None;
        let mut failure = None;
        let operation = if as_string { native_resources_styled_array_string }
            else { native_resources_typed_array_text };
        let status = unsafe { operation(self.source.as_ref().expect("live array retains original source").as_reference(),
            &value, pointer, length, present, failed, receive,
            (&mut output as *mut Option<Option<Vec<u16>>>).cast(),
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, output, failure)?.ok_or_else(||
            native_handler_runtime::CallbackFailure::new(native_resources_read_abi::ResourceReadError {
                not_found: false, original: None,
                message: "paired TypedArray text producer omitted its nullable result".to_owned(),
            }))
    }

    /// Original getColorStateList, not getColor wrapped in a new solid list. The
    /// receiver retains the real selector/cache result and same mValue write prefix.
    #[cfg(target_os = "android")]
    #[inline(never)]
    pub fn get_color_state_list(&self, index: usize)
        -> Result<Option<native_color_state_list_client::ColorStateList>,
            native_handler_runtime::CallbackFailure> {
        let theme = self.live_theme()?;
        let value = self.selected_value(index)?;
        // The shared Android source reads the original XmlBlock pool at this call.
        // Legacy UTF-8 projection arguments belong only to the host reader.
        let (pointer, length, present, failed) = (std::ptr::null(), 0, false, false);
        let mut output = std::ptr::null_mut();
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_color_state_list(theme.borrowed_handle(),
            self.source.as_ref().expect("live array retains original source").as_reference(), &value,
            pointer, length, present, failed, index as i32, &mut output,
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, output, failure).map(|output| NonNull::new(output)
            .map(|handle| unsafe { native_color_state_list_client::ColorStateList::from_native_handle(handle) }))
    }

    /// Execute original peekValue, including mValue's writes and string-load failure
    /// prefix. This selected caller observes only nullness, not a copied value object.
    #[cfg(target_os = "android")]
    pub fn peek_value_is_some(&self, index: usize)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.peek_value_data(index).map(|value| value.is_some())
    }

    /// Original peekValue followed by TypedValue.getComplexUnit. A null return
    /// remains null so the actual caller performs its original dereference/NPE.
    #[cfg(target_os = "android")]
    pub fn peek_value_complex_unit(&self, index: usize)
        -> Result<Option<i32>, native_handler_runtime::CallbackFailure> {
        self.peek_value_data(index).map(|value| value.map(|data| (data & 0xf) as i32))
    }

    #[cfg(target_os = "android")]
    fn peek_value_data(&self, index: usize)
        -> Result<Option<u32>, native_handler_runtime::CallbackFailure> {
        self.peek_value_kind_and_data(index).map(|value| value.map(|(_, data)| data))
    }

    /// Original peekValue's same mValue writes/string-loading failure prefix,
    /// followed by Description's two primitive reads. No substitute TypedValue
    /// or resource resolution is introduced for Animation's size descriptions.
    #[cfg(target_os = "android")]
    pub fn peek_value_kind_and_data(&self, index: usize)
        -> Result<Option<(u32, u32)>, native_handler_runtime::CallbackFailure> {
        let value = self.selected_value(index)?;
        // The shared Android source reads the original XmlBlock pool at this call.
        // Legacy UTF-8 projection arguments belong only to the host reader.
        let (pointer, length, present, failed) = (std::ptr::null(), 0, false, false);
        let mut output = false;
        let mut data = 0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_peek_value(
            self.source.as_ref().expect("live array retains original source").as_reference(), &value,
            pointer, length, present, failed, &mut output, &mut data,
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, output, failure)
            .map(|present| present.then_some((value.data_type, data)))
    }

    /// Original getInteger, distinct from getInt's coercion/resource-mismatch path.
    /// Null and integer rows return directly; wrong types retain the original Theme
    /// diagnostic and TYPE_ATTRIBUTE's same mValue write prefix.
    pub fn get_integer(&self, index: usize, fallback: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let theme = self.live_theme()?;
        let value = self.selected_value(index)?;
        let mut output = 0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_strict_integer(theme.borrowed_handle(),
            self.source.as_ref().expect("live array retains original source").as_reference(), &value,
            index as i32, fallback, &mut output,
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, output, failure)
    }
    /// TypedArray.getType reads the selected STYLE type after the original recycled
    /// check; it does not coerce a Boolean into an enum or load a resource/string.
    pub fn get_type(&self, index: usize) -> Result<u32, native_handler_runtime::CallbackFailure> {
        self.selected_value(index).map(|value| value.data_type)
    }

    /// Borrows the same live Theme, obtain-time source and selected STYLE row.
    #[cfg(target_os = "android")]
    #[doc(hidden)]
    pub fn original_drawable_value(&self, index: usize)
        -> Result<(&Theme, &native_application_abi::Reference, [u32; 7]), native_handler_runtime::CallbackFailure> {
        let theme = self.live_theme()?;
        let (source, value) = self.original_text_value(index)?;
        Ok((theme, source, value))
    }

    /// Returns the Drawable lease issued by the original getDrawable call.
    #[cfg(target_os = "android")]
    pub fn drawable_value(&self, index: usize)
        -> Result<Option<native_drawable_client::class_abi::DrawableValue>, native_handler_runtime::CallbackFailure> {
        let theme = self.live_theme()?;
        let value = self.selected_value(index)?;
        // The shared owner reads the original XmlBlock pool after assigning mValue.
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_drawable(theme.borrowed_handle(),
            self.source.as_ref().expect("live array retains original source").as_reference(),
            &value, std::ptr::null(), 0, false, false, index as i32,
            &mut present, output.as_mut_ptr(),
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, (), failure)?;
        Ok(present.then(|| unsafe { output.assume_init() }))
    }

    /// Returns the original getDrawable result through its typed Drawable SDK.
    #[cfg(target_os = "android")]
    pub fn drawable(&self, index: usize)
        -> Result<Option<native_drawable_client::Drawable>, native_handler_runtime::CallbackFailure> {
        Ok(self.drawable_value(index)?.map(native_drawable_client::Drawable::from_value))
    }

    fn live_theme(&self) -> Result<&Theme, native_handler_runtime::CallbackFailure> {
        self.theme.as_ref().ok_or_else(|| native_throwable_sdk::runtime_exception_message(Some(
            &"Cannot make calls to a recycled instance!".to_utf16_vec())))
    }

    fn selected_value(&self, index: usize)
        -> Result<StyledValue, native_handler_runtime::CallbackFailure> {
        self.live_theme()?;
        self.values.get(index).copied().ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            native_resources_read_abi::ResourceReadError { not_found: false,
                message: format!("TypedArray's original array-index exception is unpaired: {index}"),
                original: None }))
    }

    /// Original selected mIndices membership, including explicit @empty. ApplyStyle and
    /// ResolveAttrs append in increasing index order using exactly this STYLE predicate.
    pub fn get_index_count(&self) -> Result<usize, native_handler_runtime::CallbackFailure> {
        self.live_theme()?;
        Ok(self.values.iter().filter(|value| value.data_type != 0 || value.data == 1).count())
    }

    /// getIndex within the original getIndexCount loop, not a re-resolved attribute ID.
    /// Unrepresented reads beyond that selected prefix remain an owned Native limitation;
    /// no synthetic Android bounds exception or zero from an imagined pooled tail is used.
    pub fn get_index(&self, at: usize) -> Result<usize, native_handler_runtime::CallbackFailure> {
        self.live_theme()?;
        self.values.iter().enumerate().filter(|(_, value)| value.data_type != 0 || value.data == 1)
            .nth(at).map(|(index, _)| index).ok_or_else(|| native_handler_runtime::CallbackFailure::new(
                native_resources_read_abi::ResourceReadError { not_found: false,
                    message: format!("TypedArray.getIndex pooled-tail read is unpaired: {at}"),
                    original: None }))
    }

    /// TypedArray.getDimension with the original typed failure and Theme diagnostic.
    /// This narrow caller does not pass the old Bridge String error through a new wrapper.
    pub fn get_dimension_classified(&self, index: usize, fallback: f32)
        -> Result<f32, native_handler_runtime::CallbackFailure> {
        let theme = self.live_theme()?;
        let value = self.selected_value(index)?;
        let mut output = 0.0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_dimension(theme.borrowed_handle(),
            self.source.as_ref().expect("live array retains original source").as_reference(),
            &value, index as i32, fallback, &mut output,
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, output, failure)
    }

    /// TypedArray.getDimensionPixelOffset over this exact selected STYLE row.
    pub fn get_dimension_pixel_offset(&self, index: usize, fallback: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let theme = self.live_theme()?;
        let value = self.selected_value(index)?;
        let mut output = 0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_dimension_pixel_offset(theme.borrowed_handle(),
            self.source.as_ref().expect("live array retains original source").as_reference(),
            &value, index as i32, fallback, &mut output,
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, output, failure)
    }

    /// TypedArray.getDimensionPixelSize with original rounding, including tiny negatives.
    #[inline(never)]
    pub fn get_dimension_pixel_size(&self, index: usize, fallback: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let theme = self.live_theme()?;
        let value = self.selected_value(index)?;
        let mut output = 0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_dimension_pixel_size(theme.borrowed_handle(),
            self.source.as_ref().expect("live array retains original source").as_reference(),
            &value, index as i32, fallback, &mut output,
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, output, failure)
    }
    /// Original TypedArray.getInt(int,int) including real coercion, StrictMode and typed failure.
    #[inline(never)]
    pub fn get_int(&self, index: usize, fallback: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.live_theme()?;
        let value = self.selected_value(index)?;
        let string = self.selected_xml_string(index, value)?;
        let (pointer, length, present) = string.map_or((std::ptr::null(), 0, false),
            |text| (text.as_ptr(), text.len(), true));
        let mut output = 0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_integer(
            self.source.as_ref().expect("live array retains original source").as_reference(), &value,
            pointer, length, present, fallback, &mut output,
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, output, failure)
    }

    /// Original TypedArray.getBoolean(int,boolean) including real coercion, StrictMode and typed failure.
    #[inline(never)]
    pub fn get_boolean_classified(&self, index: usize, fallback: bool)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.live_theme()?;
        let value = self.selected_value(index)?;
        let string = self.selected_xml_string(index, value)?;
        let (pointer, length, present) = string.map_or((std::ptr::null(), 0, false),
            |text| (text.as_ptr(), text.len(), true));
        let mut output = false;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_boolean(
            self.source.as_ref().expect("live array retains original source").as_reference(), &value,
            pointer, length, present, fallback, &mut output,
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, output, failure)
    }

    /// Original TypedArray.getFloat(int,float) including real coercion, StrictMode and typed failure.
    #[inline(never)]
    pub fn get_float_classified(&self, index: usize, fallback: f32)
        -> Result<f32, native_handler_runtime::CallbackFailure> {
        self.live_theme()?;
        let value = self.selected_value(index)?;
        let string = self.selected_xml_string(index, value)?;
        let (pointer, length, present) = string.map_or((std::ptr::null(), 0, false),
            |text| (text.as_ptr(), text.len(), true));
        let mut output = 0.0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_float(
            self.source.as_ref().expect("live array retains original source").as_reference(), &value,
            pointer, length, present, fallback, &mut output,
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, output, failure)
    }

    fn selected_xml_string(&self, index: usize, value: StyledValue)
        -> Result<Option<&str>, native_handler_runtime::CallbackFailure> {
        // Android's actual TypedArraySource retains mXml and resolves its
        // StringBlock at the original getter point, after the owner prefix.
        // Only the host metadata reader uses its pre-existing UTF-8 projection.
        #[cfg(target_os = "android")]
        { let _ = (index, value); Ok(None) }
        #[cfg(not(target_os = "android"))]
        {
        if value.data_type != 3 || value.cookie != u32::MAX { return Ok(None); }
        self.xml_strings.get(index).and_then(Option::as_ref)
            .ok_or_else(|| native_handler_runtime::CallbackFailure::new(
                native_resources_read_abi::ResourceReadError { not_found: false,
                    message: "selected XML string has no parser pool value".to_owned(),
                    original: None }))?.as_ref().map(|text| Some(text.as_str()))
            .map_err(|message| native_handler_runtime::CallbackFailure::new(
                native_resources_read_abi::ResourceReadError { not_found: false,
                    message: message.clone(), original: None }))
        }
    }

    /// Original getColor on this still-live TypedArray's exact selected row. A complex
    /// color remains in the ResourcesImpl/ColorStateList owners; no ID is re-resolved here.
    #[inline(never)]
    pub fn get_color(&self, index: usize, fallback: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let theme = self.theme.as_ref().ok_or_else(|| {
            native_throwable_sdk::runtime_exception_message(Some(
                &"Cannot make calls to a recycled instance!".to_utf16_vec()))
        })?;
        let value = self.values.get(index).copied().ok_or_else(||
            native_handler_runtime::CallbackFailure::new(
                native_resources_read_abi::ResourceReadError { not_found: false,
                    message: format!("TypedArray's original array-index exception is unpaired: {index}"),
                    original: None }))?;
        #[cfg(target_os = "android")]
        let xml_string: Option<&String> = None;
        #[cfg(not(target_os = "android"))]
        let xml_string = if value.data_type == 3 && value.cookie == u32::MAX {
            Some(self.xml_strings.get(index).and_then(Option::as_ref)
                .ok_or_else(|| native_handler_runtime::CallbackFailure::new(
                    native_resources_read_abi::ResourceReadError { not_found: false,
                        message: "selected XML string has no parser pool value".to_owned(),
                        original: None }))?.as_ref()
                .map_err(|message| native_handler_runtime::CallbackFailure::new(
                    native_resources_read_abi::ResourceReadError { not_found: false,
                        message: message.clone(), original: None }))?)
        } else { None };
        let (pointer, length, present) = xml_string.map_or((std::ptr::null(), 0, false),
            |value| (value.as_ptr(), value.len(), true));
        let mut output = 0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_color(theme.borrowed_handle(),
            self.source.as_ref().expect("live array retains original source").as_reference(),
            &value, pointer, length, present, index as i32, fallback, &mut output,
            &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        if status == 0 { return Ok(output); }
        let mut failure = failure.expect("Resources owner supplied its original read failure");
        match failure.original.take() {
            Some(original) => Err(native_binder_failure_sdk::status_to_callback_failure(
                binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original))),
            None => Err(native_handler_runtime::CallbackFailure::new(failure)),
        }
    }

    fn value(&self, index: usize) -> Result<StyledValue, String> {
        if self.theme.is_none() { return Err("Cannot make calls to a recycled instance!".into()); }
        self.values.get(index).copied().ok_or_else(|| format!("TypedArray index {index} is out of bounds"))
    }

    /// TypedArray.getBoolean on a themed value, including XmlUtils string coercion.
    pub fn get_boolean(&self, index: usize, fallback: bool) -> Result<bool, String> {
        let value = self.value(index)?;
        match value.data_type {
            0 => Ok(fallback),
            0x10..=0x1f => Ok(value.data != 0),
            _ => Ok(self.get_string(index)?.as_deref().filter(|text| !text.is_empty())
                .map_or(fallback, |text| matches!(text, "1" | "true" | "TRUE"))),
        }
    }

    /// TypedArray.getDimension with the originating ResourcesImpl metrics.
    pub fn get_dimension(&self, index: usize, fallback: f32) -> Result<f32, String> {
        let value = self.value(index)?;
        match value.data_type {
            0 => Ok(fallback),
            5 => {
                let mut output = 0.0;
                let mut error = [0 as c_char; 512];
                if unsafe { native_resources_theme_dimension(
                    self.source.as_ref().expect("live array retains original source").as_reference(), value.data,
                    &mut output, error.as_mut_ptr(), error.len()) } { Ok(output) }
                else { Err(unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned()) }
            }
            kind => Err(format!("Can't convert value at index {index} to dimension: type=0x{kind:x}")),
        }
    }

    /// TypedArray.getFloat's reached null/float/integer numeric branches.
    pub fn get_float(&self, index: usize, fallback: f32) -> Result<f32, String> {
        let value = self.value(index)?;
        match value.data_type {
            0 => Ok(fallback),
            4 => Ok(f32::from_bits(value.data)),
            0x10..=0x1f => Ok(value.data as i32 as f32),
            kind => Err(format!("TypedArray.getFloat coercion for type 0x{kind:x} is not implemented")),
        }
    }

    /// TypedArray.getResourceId: only a non-null value with a resolved resource ID wins.
    pub fn get_resource_id(&self, index: usize, fallback: i32) -> Result<i32, String> {
        let value = self.value(index)?;
        if value.data_type != 0 && value.resource_id != 0 {
            Ok(value.resource_id as i32)
        } else {
            Ok(fallback)
        }
    }

    /// Same resolved resource ID, preserving the original recycled/index failure.
    pub fn get_resource_id_classified(&self, index: usize, fallback: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let value = self.selected_value(index)?;
        Ok(if value.data_type != 0 && value.resource_id != 0 {
            value.resource_id as i32
        } else { fallback })
    }

    /// TypedArray.getChangingConfigurations over every non-null selected row.
    pub fn get_changing_configurations(&self) -> Result<u32, String> {
        if self.theme.is_none() {
            return Err("Cannot make calls to a recycled instance!".to_owned());
        }
        Ok(self.configuration_mask())
    }

    pub fn get_changing_configurations_classified(&self)
        -> Result<u32, native_handler_runtime::CallbackFailure> {
        self.live_theme()?;
        Ok(self.configuration_mask())
    }

    fn configuration_mask(&self) -> u32 {
        self.values.iter().filter(|value| value.data_type != 0)
            .fold(0, |mask, value| mask |
                native_activity_info_config::from_native(value.changing_configurations))
    }

    /// TypedArray.hasValue, including its false result for both undefined and explicit empty.
    pub fn has_value(&self, index: usize) -> Result<bool, String> {
        Ok(self.value(index)?.data_type != 0)
    }

    /// Same hasValue row and recycle check, preserving its original Throwable.
    pub fn has_value_classified(&self, index: usize)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        Ok(self.selected_value(index)?.data_type != 0)
    }

    /// TypedArray.getString with the selected AssetManager or this XML parser's original pool.
    pub fn get_string(&self, index: usize) -> Result<Option<String>, String> {
        #[cfg(target_os = "android")]
        { self.get_string_classified(index).map_err(|cause| cause.to_string()) }
        #[cfg(not(target_os = "android"))]
        {
        let value = self.value(index)?;
        match value.data_type {
            0 => Ok(None),
            3 if value.cookie == u32::MAX => self.xml_strings.get(index)
                .and_then(Option::as_ref)
                .ok_or_else(|| "selected XML string has no parser pool value".to_owned())?
                .clone().map(Some),
            3 => self.pooled_string(value.cookie as i32, value.data).map(Some),
            kind => native_framework_resources::typed_value::coerce_to_string(kind as u8, value.data)
                .map_err(|error| format!("TypedArray.getString coercion: {error:?}")),
        }
        }
    }

    #[cfg(not(target_os = "android"))]
    fn pooled_string(&self, cookie: i32, index: u32) -> Result<String, String> {
        unsafe extern "C" fn receive(context: *mut c_void, value: *const c_char) -> bool {
            if value.is_null() { return false; }
            *context.cast::<Option<String>>() = Some(CStr::from_ptr(value).to_string_lossy().into_owned());
            true
        }
        let mut value = None;
        let mut error = [0 as c_char; 512];
        if unsafe { native_resources_theme_pooled_string(
            self.source.as_ref().expect("live array retains original source").as_reference(), cookie, index,
            receive, (&mut value as *mut Option<String>).cast(), error.as_mut_ptr(),
            error.len()) } {
            value.ok_or_else(|| "TypedArray pooled string callback missing".to_owned())
        } else { Err(unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned()) }
    }

    // The same original double-recycle error, emitted once in the common owner.
    #[inline(never)]
    fn check_recyclable(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        if self.theme.is_none() {
            let data = self.values.iter().flat_map(|value| [value.data_type as i32,
                value.data as i32,
                // CopyStyledValues stores an ApkAssetsCookie, whereas the
                // original TypedArray.mData diagnostic uses its Java cookie.
                if value.cookie == u32::MAX { -1 } else { value.cookie.wrapping_add(1) as i32 },
                value.resource_id as i32,
                value.changing_configurations as i32, value.density as i32,
                value.source_resource_id as i32]).collect::<Vec<_>>();
            let message = format!("{data:?} recycled twice!").to_utf16_vec();
            return Err(native_throwable_sdk::runtime_exception_message(Some(&message)));
        }
        Ok(())
    }

}

impl<Xml> std::ops::Deref for ThemedTypedArray<Xml> {
    type Target = TypedArrayData;
    #[inline]
    fn deref(&self) -> &Self::Target { &self.data }
}

impl<Xml: TypedArrayXmlPosition> ThemedTypedArray<Xml> {
    /// Original getLayoutDimension(int,String). Integer and dimension reads do not
    /// evaluate the XML position; the missing/wrong value path reads the same mXml
    /// at call time before evaluating Theme.toString and throwing the real UOE.
    #[cfg(target_os = "android")]
    pub fn get_layout_dimension(&self, index: usize, name: Option<&[u16]>)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        let theme = self.live_theme()?;
        let value = self.selected_value(index)?;
        // API: M:android.content.res.TypedArray#getLayoutDimension(int,String)
        unsafe extern "C" fn position<Xml: TypedArrayXmlPosition>(context: *mut c_void,
            emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool),
            output: *mut c_void) -> *mut c_void {
            let array = &*context.cast::<ThemedTypedArray<Xml>>();
            let value = match &array.xml {
                None => Ok(Some("<internal>".to_utf16_vec())),
                Some(Ok(parser)) => parser.position_description(),
                Some(Err(error)) => Err(error.clone()),
            };
            match value {
                Ok(value) => {
                    emit(output, value.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
                        value.as_ref().map_or(0, Vec::len), value.is_some());
                    std::ptr::null_mut()
                }
                Err(error) => error.into_owned_handle(),
            }
        }
        let mut output = 0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_layout_dimension(theme.borrowed_handle(),
            self.source.as_ref().expect("live array retains original source").as_reference(), &value,
            index as i32, name.map_or(std::ptr::null(), |name| name.as_ptr()),
            name.map_or(0, <[u16]>::len), (self as *const Self).cast_mut().cast(),
            position::<Xml>, &mut output, &native_resources_read_abi::ReadFailure::receiver(&mut failure)) };
        finish_styled_read(status, output, failure)
    }
    /// Original explicit TypedArray.recycle; a second recycle is an error.
    pub fn recycle(&mut self) -> Result<(), String> {
        if self.theme.is_none() { return Err("TypedArray recycled twice!".to_owned()); }
        self.retire_recycled_members();
        Ok(())
    }

    /// Original recycle with an owned RuntimeException, not the old String-only
    /// boundary. mData remains available for the original toString diagnostic;
    /// the selected SDK array represents its actual seven-column data prefix.
    pub fn recycle_classified(&mut self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.data.check_recyclable()?;
        self.retire_recycled_members();
        Ok(())
    }

    fn retire_recycled_members(&mut self) {
        // The original recycled state is set before retiring any members. Keep
        // the extracted Theme lease local until mXml has been cleared, then
        // release Theme followed by the obtain-time Assets/source.
        let theme = self.data.theme.take();
        #[cfg(target_os = "android")]
        self.xml.take();
        drop(theme);
        self.data.source.take();
        #[cfg(not(target_os = "android"))]
        self.data.xml_strings.clear();
    }
}

fn finish_styled_read<T>(status: i32, output: T,
    failure: Option<native_resources_read_abi::ResourceReadError>)
    -> Result<T, native_handler_runtime::CallbackFailure> {
    if status == 0 { return Ok(output); }
    let mut failure = failure.expect("Resources owner supplied its original read failure");
    match failure.original.take() {
        Some(original) => Err(native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original))),
        None => Err(native_handler_runtime::CallbackFailure::new(failure)),
    }
}

/// A retained Resources.Theme. Its synchronized Framework owner holds the
/// original Theme and may retain or release it on any thread.
#[repr(transparent)]
#[derive(Clone)]
pub struct Theme(native_application_abi::SharedReference);

impl std::fmt::Debug for Theme {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.debug_struct("Theme").field("pointer", &self.borrowed_handle()).finish()
    }
}

impl Theme {
    /// Admits a lease issued by the original Resources.Theme owner.
    pub fn from_reference(object: native_application_abi::Reference)
        -> Result<Self, native_application_abi::Reference> {
        if !object.has_class(native_application_abi::ReferenceClass::RESOURCES_THEME) {
            return Err(object);
        }
        // The class's owning Arc permits concurrent retention and final release.
        Ok(Self(unsafe { native_application_abi::SharedReference::from_owned(object) }))
    }

    /// Validates the issuer at a foreign callback entry before reading the Theme.
    pub fn has_original_owner(&self) -> bool {
        self.0.as_reference().has_class(native_application_abi::ReferenceClass::RESOURCES_THEME)
    }

    /// Retains the same Theme object for the original image or SDK receiver.
    pub fn as_reference(&self) -> native_application_abi::Reference {
        self.0.as_reference().clone()
    }

    pub(super) fn into_reference(self) -> native_application_abi::Reference {
        self.0.into_reference()
    }

    /// Synchronous SDK borrow of this exact Theme object. APP code may retain it only through
    /// the Theme SDK's existing owner operations; this is not its C++ AssetManager Theme.
    pub fn borrowed_handle(&self) -> *const c_void { self.0.as_ptr() }

    /// Original Theme.setTo; retains both same-owner Themes and copies their contents under
    /// the original locks. A null source remains the real NPE rather than an unsafe premise.
    pub fn set_to(&self, source: Option<&Self>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let source = source.map_or(std::ptr::null(), Self::borrowed_handle);
        let failure = unsafe { native_resources_theme_set_to(self.borrowed_handle(), source) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original Theme.getChangingConfigurations after Native AssetManager flag conversion.
    pub fn changing_configurations(&self) -> u32 {
        unsafe { native_resources_theme_changing_configurations(self.borrowed_handle()) }
    }

    /// Original Theme.rebase on its same Resources/Assets owner.
    pub fn rebase(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { native_resources_theme_rebase_current(self.borrowed_handle()) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    pub(super) unsafe fn new(resources: *const c_void) -> Result<Self, native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_resources_new_theme(resources, output.as_mut_ptr()) };
        if !failure.is_null() {
            return Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) });
        }
        Ok(unsafe { output.assume_init() })
    }

    /// Creates an initially empty Theme on the original Resources.getSystem() object.
    pub fn for_system() -> Result<Self, native_handler_runtime::CallbackFailure> { unsafe { Self::new(std::ptr::null()) } }

    /// Applies a style under the original Theme and AssetManager locks. Invalid styles do not
    /// throw; genuine owner access failures remain errors rather than silently skipped work.
    pub fn apply_style(&self, id: u32, force: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { native_resources_theme_apply(self.borrowed_handle(), id, force) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }


    /// Obtains themed values for a null AttributeSet on this same Theme identity.
    pub fn obtain_styled_attributes_null(&self, attributes: &[u32], def_style_attribute: u32,
        def_style_resource: u32) -> Result<ThemedTypedArray, String> {
        self.obtain_styled_attributes_null_classified(attributes, def_style_attribute,
            def_style_resource).map_err(|failure| failure.to_string())
    }

    /// Same Theme/obtain-time source and selected values. The original owner
    /// failure is transferred intact before it can enter a String-only caller.
    pub fn obtain_styled_attributes_null_classified(&self, attributes: &[u32],
        def_style_attribute: u32, def_style_resource: u32)
        -> Result<ThemedTypedArray, native_handler_runtime::CallbackFailure> {
        self.obtain_null_array(attributes, def_style_attribute, def_style_resource)
    }

    /// Same null-AttributeSet obtain, preserving its absent mXml in the type.
    /// This calls the original producer once; it does not detach a parser from
    /// an XML result, rebuild an array, or alter its source/theme/recycle lifetime.
    pub fn obtain_null_attribute_set_classified(&self, attributes: &[u32],
        def_style_attribute: u32, def_style_resource: u32)
        -> Result<NullAttributeSetTypedArray, native_handler_runtime::CallbackFailure> {
        self.obtain_null_array(attributes, def_style_attribute, def_style_resource)
    }

    fn obtain_null_array<Xml>(&self, attributes: &[u32],
        def_style_attribute: u32, def_style_resource: u32)
        -> Result<ThemedTypedArray<Xml>, native_handler_runtime::CallbackFailure> {
        Ok(ThemedTypedArray {
            data: self.obtain_null_data(attributes, def_style_attribute, def_style_resource)?,
            #[cfg(target_os = "android")]
            xml: None,
            #[cfg(not(target_os = "android"))]
            xml_type: std::marker::PhantomData,
        })
    }

    #[inline(never)]
    fn obtain_null_data(&self, attributes: &[u32],
        def_style_attribute: u32, def_style_resource: u32)
        -> Result<TypedArrayData, native_handler_runtime::CallbackFailure> {
        let mut values = vec![StyledValue::default(); attributes.len()];
        let mut source = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_resources_theme_obtain_styled_null(self.borrowed_handle(),
            attributes.as_ptr(), attributes.len(), def_style_attribute, def_style_resource,
            values.as_mut_ptr(), source.as_mut_ptr()) };
        if failure.is_null() {
            #[cfg(not(target_os = "android"))]
            let xml_strings = vec![None; values.len()];
            Ok(TypedArrayData {
                theme: Some(self.clone()), source: Some(unsafe { native_application_abi::SharedReference::from_owned(source.assume_init()) }), values,
                #[cfg(not(target_os = "android"))]
                xml_strings,
                #[cfg(not(target_os = "android"))]
                xml_present: false,
            })
        } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }

    /// Resolves the current System XmlBlock.Parser START_TAG through this retained Theme.
    pub fn obtain_styled_attributes_xml(&self, parser: &mut XmlResourceParser,
        attributes: &[u32], def_style_attribute: u32,
        def_style_resource: u32) -> Result<ThemedTypedArray, String> {
        self.obtain_styled_attributes_xml_classified(parser, attributes,
            def_style_attribute, def_style_resource).map_err(|failure| failure.to_string())
    }

    /// Same parser, current Theme, selected array and obtain-time source; the
    /// exact Throwable/opaque error survives to the original constructor catch.
    pub fn obtain_styled_attributes_xml_classified(&self, parser: &mut XmlResourceParser,
        attributes: &[u32], def_style_attribute: u32, def_style_resource: u32)
        -> Result<ThemedTypedArray, native_handler_runtime::CallbackFailure> {
        let mut values = Vec::new();
        values.try_reserve_exact(attributes.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize(attributes.len(), StyledValue::default());
        let mut source = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_resources_theme_obtain_styled_xml(self.borrowed_handle(),
            parser.owner_handle(), attributes.as_ptr(), attributes.len(),
            def_style_attribute, def_style_resource, values.as_mut_ptr(), source.as_mut_ptr()) };
        if !failure.is_null() {
            return Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) });
        }
        let source = unsafe { native_application_abi::SharedReference::from_owned(source.assume_init()) };
        #[cfg(not(target_os = "android"))]
        let xml_strings = {
        let mut xml_strings = Vec::new();
        xml_strings.try_reserve_exact(values.len()).map_err(|_| {
            native_throwable_sdk::out_of_memory_failure()
        })?;
        for value in &values {
            if value.data_type == 3 && value.cookie == u32::MAX {
                xml_strings.push(Some(parser.pooled_string(value.data)));
            } else { xml_strings.push(None); }
        }
        xml_strings
        };
        Ok(ThemedTypedArray { data: TypedArrayData {
                theme: Some(self.clone()), source: Some(source), values,
                #[cfg(not(target_os = "android"))]
                xml_strings,
                #[cfg(not(target_os = "android"))]
                xml_present: true,
            },
            #[cfg(target_os = "android")]
            xml: Some(parser.clone_sdk()),
            #[cfg(not(target_os = "android"))]
            xml_type: std::marker::PhantomData })
    }

}
