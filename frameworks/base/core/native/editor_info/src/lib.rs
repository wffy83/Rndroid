// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/EditorInfo.java
// Copyright (C) 2008 The Android Open Source Project

//! Original EditorInfo object, created before View.onCreateInputConnection.
//! Non-editors retain their null/default fields and AutofillId behavior.
//! Plain editors also carry their real selection and surrounding text.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

pub(crate) mod surrounding_text;
pub(crate) mod extracted_text;
use surrounding_text::SurroundingText;

/// Same EditorInfo allocation supplied to the View and retained in the input binding.
pub struct EditorInfo {
    /// Original mutable EditorInfo fields, protected only for their Native storage accesses.
    pub fields: Mutex<Fields>,
}
/// Original EditorInfo values; references remain aliases of their original object owners.
#[derive(Clone)]
pub struct Fields {
    /// Original InputType bit mask; zero is the non-editor constructor value.
    pub input_type: i32,
    /// Original public IME action/options bit mask.
    pub ime_options: i32,
    /// Nullable private IME options, preserving their exact UTF-16 units.
    pub private_ime_options: Option<Vec<u16>>,
    /// Original platform-private IME options bit mask.
    pub internal_ime_options: i32,
    /// Nullable plain action label; spanned producers remain explicitly unpaired.
    pub action_label: Option<Vec<u16>>,
    /// Original application action identifier.
    pub action_id: i32,
    /// Original initial selection start, initialized to -1.
    pub initial_sel_start: i32,
    /// Original initial selection end, initialized to -1.
    pub initial_sel_end: i32,
    /// Original initial capitalization mode.
    pub initial_caps_mode: i32,
    /// Original initiating input-tool type.
    pub initial_tool_type: i32,
    /// Nullable plain hint text, with its original UTF-16 units.
    pub hint_text: Option<Vec<u16>>,
    /// Nullable plain editor label.
    pub label: Option<Vec<u16>>,
    /// Original nullable operation-package name, not a package-manager lookup.
    pub package_name: Option<Vec<u16>>,
    /// Same nullable AutofillId allocation populated by the actual View.
    pub autofill_id: Option<Arc<crate::native_autofill_id::AutofillId>>,
    /// Original editor View identifier.
    pub field_id: i32,
    /// Original nullable editor-field name.
    pub field_name: Option<Vec<u16>>,
    /// Same nullable extras object; its positive Bundle copy/Parcel is not yet paired.
    pub extras: Option<native_application_abi::SharedReference>,
    /// Original supported handwriting-gesture type bit mask.
    pub supported_handwriting_gesture_types: i32,
    /// Original supported handwriting-preview type bit mask.
    pub supported_handwriting_gesture_preview_types: i32,
    initial_surrounding_text: Option<Arc<SurroundingText>>,
    /// Same nullable hint LocaleList object, distinct from an empty list.
    pub hint_locales: Option<native_locale_list_client::LocaleList>,
    /// Nullable original MIME-type array, including nullable elements.
    pub content_mime_types: Option<Vec<Option<Vec<u16>>>>,
    /// Original nullable target UserHandle projection; null writes USER_NULL.
    pub target_input_method_user: Option<i32>,
}
fn unpaired(body: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, body))
}
impl EditorInfo {
    /// Original EditorInfo.kindofEquals for the currently issued plain values.
    /// Null and same-object guards precede every field read; mInitialToolType is
    /// intentionally NOT part of the original comparison. No Parcel copy is used.
    /// Distinct positive extras still require their original Bundle owner.
    pub fn kindof_equals(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let Some(other) = other else { return Ok(false); };
        if std::ptr::eq(self, other) { return Ok(true); }
        if !self.equal_field(other, |f| f.input_type)
            || !self.equal_field(other, |f| f.ime_options)
            || !self.equal_field(other, |f| f.internal_ime_options)
            || !self.equal_field(other, |f| f.action_id)
            || !self.equal_field(other, |f| f.initial_sel_start)
            || !self.equal_field(other, |f| f.initial_sel_end)
            || !self.equal_field(other, |f| f.initial_caps_mode)
            || !self.equal_field(other, |f| f.field_id)
            || !self.equal_field(other, |f| f.supported_handwriting_gesture_types)
            || !self.equal_field(other, |f| f.supported_handwriting_gesture_preview_types) {
            return Ok(false);
        }
        let left_id = self.field_value(|f| f.autofill_id.clone());
        let right_id = other.field_value(|f| f.autofill_id.clone());
        let same_id = match (left_id, right_id) {
            (None, None) => true,
            (Some(left), Some(right)) => left.equals(Some(right.as_ref())),
            _ => false,
        };
        if !same_id
            || !self.equal_field(other, |f| f.private_ime_options.clone())
            || !self.equal_field(other, |f| f.package_name.clone())
            || !self.equal_field(other, |f| f.field_name.clone())
            || !self.equal_field(other, |f| f.hint_locales.as_ref().map(crate::native_locale_list::retain_same_list))
            || !self.equal_field(other, |f| f.target_input_method_user)
            || !self.equal_field(other, |f| f.content_mime_types.clone())
            || !self.equal_field(other, |f| f.action_label.clone())
            || !self.equal_field(other, |f| f.hint_text.clone())
            || !self.equal_field(other, |f| f.label.clone()) { return Ok(false); }
        if !self.opaque_field_equal(other, |f| f.extras.as_ref(),
            "EditorInfo distinct positive extras original Bundle.kindofEquals")? { return Ok(false); }
        let left = self.field_value(|f| f.initial_surrounding_text.clone());
        let right = other.field_value(|f| f.initial_surrounding_text.clone());
        match (left, right) {
            (None, None) => Ok(true),
            (Some(left), Some(right)) => left.is_equal_to(&right),
            _ => Ok(false),
        }
    }
    // Select only the field being compared, preserving Java's left-to-right short
    // circuit; never clone opaque foreign References under this extra storage loan.
    fn field_value<T>(&self, read: impl FnOnce(&Fields) -> T) -> T {
        read(&self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
    fn equal_field<T: PartialEq>(&self, other: &Self, read: impl Fn(&Fields) -> T) -> bool {
        let left = self.field_value(&read);
        let right = other.field_value(read);
        // Equality and temporary release run AFTER both loans. LocaleList uses
        // the original Rust owner lease/comparison, not SDK Clone/PartialEq C calls.
        left == right
    }
    fn opaque_field_equal(&self, other: &Self,
        read: fn(&Fields) -> Option<&native_application_abi::SharedReference>,
        unfinished: &'static str) -> Result<bool, CallbackFailure> {
        // Identity-only reads must retain both field values in place: never copy
        // naked addresses across a release/replace, or call foreign retain/error
        // constructors while holding a field loan. Stable lock order avoids AB/BA.
        let inspect = |left: &Fields, right: &Fields| match (read(left), read(right)) {
            (None, None) => Some(true),
            (Some(left), Some(right)) if left.as_ptr() == right.as_ptr() => Some(true),
            (Some(_), Some(_)) => None,
            _ => Some(false),
        };
        let result = if (self as *const Self as usize) < (other as *const Self as usize) {
            let left = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let right = other.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            inspect(&left, &right)
        } else {
            let right = other.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let left = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            inspect(&left, &right)
        };
        match result { Some(equal) => Ok(equal), None => Err(unpaired(unfinished)) }
    }
    /// Original public fields over this same object, retaining its real mutable
    /// allocation through delayed APP consumers without exposing private layout.
    pub fn sdk_reference(self: &Arc<Self>) -> crate::native_editor_info_client::EditorInfo {
        crate::native_editor_info_client::EditorInfo {
            object: unsafe { native_application_abi::SharedReference::from_owned(native_application_abi::Reference::from_raw_parts(
                Arc::into_raw(self.clone()).cast(),
                sdk_retain, sdk_release )) },
            input_type: sdk_input_type, ime_options: sdk_ime_options,
            initial_selection: sdk_initial_selection, initial_caps_mode: sdk_initial_caps_mode,
            package_name: sdk_package_name, private_ime_options: sdk_private_ime_options,
            action_label: sdk_action_label, hint_locales: sdk_hint_locales,
        }
    }
    /// Original makeCompatible mutates the SAME received EditorInfo before the
    /// IME wrapper posts startInput. It is not a copy or a non-editor override.
    pub fn make_compatible(&self, target_sdk_version: i32) {
        if target_sdk_version >= 11 { return; }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let flags = fields.input_type & 0x00ff_f000;
        match fields.input_type & 0x0000_0fff {
            0x00d1 => fields.input_type = 0x0021 | flags,
            0x00e1 => fields.input_type = 0x0081 | flags,
            0x0002 | 0x0012 => fields.input_type = 0x0002 | flags,
            _ => {},
        }
    }

    /// Allocates the original default-valued object before the View virtual input call.
    pub fn new() -> Arc<Self> {
        Arc::new(Self { fields: Mutex::new(Fields { input_type: 0, ime_options: 0,
            private_ime_options: None, internal_ime_options: 0, action_label: None, action_id: 0,
            initial_sel_start: -1, initial_sel_end: -1, initial_caps_mode: 0, initial_tool_type: 0,
            hint_text: None, label: None, package_name: None, autofill_id: None, field_id: 0,
            field_name: None, extras: None, supported_handwriting_gesture_types: 0,
            supported_handwriting_gesture_preview_types: 0, initial_surrounding_text: None,
            hint_locales: None, content_mime_types: None, target_input_method_user: None }) })
    }
    /// Original createCopyInternal creates a distinct object; AutofillId,
    /// surrounding and locales remain original aliases. Positive extras need
    /// their actual Bundle.deepCopy owner, not a copied opaque lease.
    pub fn create_copy_internal(&self) -> Result<Arc<Self>, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if fields.extras.is_some() { return Err(unpaired("EditorInfo actual extras.deepCopy")); }
        Ok(Arc::new(Self { fields: Mutex::new(fields) }))
    }
    /// Captures the original initial surrounding text for plain UTF-16 input.
    /// Password editors never transfer their surrounding text to the IME.
    pub fn set_initial_surrounding_sub_text(&self, text: &[u16], offset: i32)
        -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let captured = if matches!(fields.input_type & 0x0fff, 0x0081 | 0x00e1 | 0x0012) {
            None
        } else {
            SurroundingText::for_editor(text, offset, fields.initial_sel_start, fields.initial_sel_end)?
        };
        fields.initial_surrounding_text = captured.map(Arc::new);
        Ok(())
    }

    /// Original field-ordered Parcel writer for plain CharSequence values.
    /// Positive extras and hint locales retain explicit unpaired branches.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, _flags: i32) -> Result<(), CallbackFailure> {
        use proxy::{write_int, write_string16};
        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner()).clone();
        macro_rules! integer { ($value:expr) => { write_int(parcel, $value).map_err(native_binder_failure_sdk::status_to_callback_failure)? }; }
        macro_rules! string { ($value:expr) => { write_string16(parcel, $value).map_err(native_binder_failure_sdk::status_to_callback_failure)? }; }
        integer!(fields.input_type); integer!(fields.ime_options); string!(fields.private_ime_options.as_deref());
        integer!(fields.internal_ime_options); write_char_sequence(parcel, fields.action_label.as_deref())?;
        integer!(fields.action_id); integer!(fields.initial_sel_start); integer!(fields.initial_sel_end);
        integer!(fields.initial_caps_mode); integer!(fields.initial_tool_type);
        write_char_sequence(parcel, fields.hint_text.as_deref())?; write_char_sequence(parcel, fields.label.as_deref())?;
        string!(fields.package_name.as_deref());
        if let Some(id) = fields.autofill_id {
            string!(Some(&"android.view.autofill.AutofillId".to_utf16_vec()));
            id.write_to_parcel(parcel)?;
        } else { string!(None); }
        integer!(fields.field_id); string!(fields.field_name.as_deref());
        if fields.extras.is_some() { return Err(unpaired("EditorInfo positive Bundle Parcel")); }
        integer!(-1); // Parcel.writeBundle(null)
        integer!(fields.supported_handwriting_gesture_types); integer!(fields.supported_handwriting_gesture_preview_types);
        integer!(i32::from(fields.initial_surrounding_text.is_some()));
        if let Some(text) = fields.initial_surrounding_text { text.write_to_parcel(parcel)?; }
        if fields.hint_locales.is_some() { return Err(unpaired("EditorInfo positive LocaleList Parcel")); }
        string!(Some(&[])); // Original getEmptyLocaleList().mStringRepresentation.
        if let Some(types) = fields.content_mime_types {
            integer!(types.len() as i32); for value in types { string!(value.as_deref()); }
        } else { integer!(-1); }
        integer!(fields.target_input_method_user.unwrap_or(-10000));
        Ok(())
    }
    /// Creates the received EditorInfo in original field order, preserving nullable values.
    /// No unsupported positive Parcelable is silently substituted with null.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let editor = Self::new();
        let mut fields = editor.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.input_type = proxy::read_int(parcel); fields.ime_options = proxy::read_int(parcel);
        fields.private_ime_options = proxy::read_string16(parcel); fields.internal_ime_options = proxy::read_int(parcel);
        fields.action_label = read_char_sequence(parcel)?; fields.action_id = proxy::read_int(parcel);
        fields.initial_sel_start = proxy::read_int(parcel); fields.initial_sel_end = proxy::read_int(parcel);
        fields.initial_caps_mode = proxy::read_int(parcel); fields.initial_tool_type = proxy::read_int(parcel);
        fields.hint_text = read_char_sequence(parcel)?; fields.label = read_char_sequence(parcel)?;
        fields.package_name = proxy::read_string16(parcel);
        fields.autofill_id = match proxy::read_string16(parcel) {
            None => None,
            Some(class) if class == "android.view.autofill.AutofillId".to_utf16_vec() =>
                Some(crate::native_autofill_id::AutofillId::read_from_parcel(parcel)),
            Some(_) => return Err(unpaired("EditorInfo foreign AutofillId Parcelable creator")),
        };
        fields.field_id = proxy::read_int(parcel); fields.field_name = proxy::read_string16(parcel);
        if proxy::read_int(parcel) != -1 { return Err(unpaired("EditorInfo positive Bundle creator")); }
        fields.supported_handwriting_gesture_types = proxy::read_int(parcel);
        fields.supported_handwriting_gesture_preview_types = proxy::read_int(parcel);
        if proxy::read_int(parcel) != 0 {
            fields.initial_surrounding_text = Some(Arc::new(SurroundingText::read_from_parcel(parcel)?));
        }
        let locale_tags = proxy::read_string16(parcel);
        if locale_tags.as_ref().map_or(false, |value| !value.is_empty()) { return Err(unpaired("EditorInfo positive LocaleList creator")); }
        let count = proxy::read_int(parcel);
        fields.content_mime_types = if count < 0 { None } else {
            Some((0..count).map(|_| proxy::read_string16(parcel)).collect())
        };
        let user = proxy::read_int(parcel); fields.target_input_method_user = if user == -10000 { None } else { Some(user) };
        drop(fields);
        Ok(editor)
    }
}
// API: C:android.view.inputmethod.EditorInfo#<init>()
unsafe extern "C" fn sdk_retain(data: *const std::ffi::c_void) {
    Arc::increment_strong_count(data.cast::<EditorInfo>());
}
// API: C:android.view.inputmethod.EditorInfo#<init>()
unsafe extern "C" fn sdk_release(data: *const std::ffi::c_void) {
    drop(Arc::from_raw(data.cast::<EditorInfo>()));
}
// API: F:android.view.inputmethod.EditorInfo#inputType
unsafe extern "C" fn sdk_input_type(data: *const std::ffi::c_void) -> i32 {
    (*data.cast::<EditorInfo>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).input_type
}
// API: F:android.view.inputmethod.EditorInfo#imeOptions
unsafe extern "C" fn sdk_ime_options(data: *const std::ffi::c_void) -> i32 {
    (*data.cast::<EditorInfo>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).ime_options
}
// API: F:android.view.inputmethod.EditorInfo#initialSelStart, F:android.view.inputmethod.EditorInfo#initialSelEnd
unsafe extern "C" fn sdk_initial_selection(data: *const std::ffi::c_void, output: *mut [i32; 2]) {
    let fields = (*data.cast::<EditorInfo>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    output.write([fields.initial_sel_start, fields.initial_sel_end]);
}
// API: F:android.view.inputmethod.EditorInfo#initialCapsMode
unsafe extern "C" fn sdk_initial_caps_mode(data: *const std::ffi::c_void) -> i32 {
    (*data.cast::<EditorInfo>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).initial_caps_mode
}
// API: F:android.view.inputmethod.EditorInfo#packageName
unsafe extern "C" fn sdk_package_name(data: *const std::ffi::c_void, context: *mut std::ffi::c_void,
    receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const u16, usize, bool)) {
    let value = (*data.cast::<EditorInfo>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).package_name.clone();
    // Do not retain the owner storage guard across the foreign copying callback.
    receive(context, value.as_ref().map_or(std::ptr::null(), |text| text.as_ptr()),
        value.as_ref().map_or(0, Vec::len), value.is_some());
}
// API: F:android.view.inputmethod.EditorInfo#privateImeOptions
unsafe extern "C" fn sdk_private_ime_options(data: *const std::ffi::c_void, context: *mut std::ffi::c_void,
    receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const u16, usize, bool)) {
    let value = (*data.cast::<EditorInfo>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).private_ime_options.clone();
    receive(context, value.as_ref().map_or(std::ptr::null(), |text| text.as_ptr()),
        value.as_ref().map_or(0, Vec::len), value.is_some());
}
// API: F:android.view.inputmethod.EditorInfo#actionLabel
unsafe extern "C" fn sdk_action_label(data: *const std::ffi::c_void, context: *mut std::ffi::c_void,
    receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const u16, usize, bool)) {
    let value = (*data.cast::<EditorInfo>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).action_label.clone();
    receive(context, value.as_ref().map_or(std::ptr::null(), |text| text.as_ptr()),
        value.as_ref().map_or(0, Vec::len), value.is_some());
}
// API: F:android.view.inputmethod.EditorInfo#hintLocales
unsafe extern "C" fn sdk_hint_locales(data: *const std::ffi::c_void, output: *mut std::ffi::c_void,
    receive: unsafe extern "C" fn(*mut std::ffi::c_void, *const std::ffi::c_void)) {
    let locales = (*data.cast::<EditorInfo>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).hint_locales.clone();
    receive(output, locales.as_ref().map_or(std::ptr::null(), |locales| locales.borrow_owner()));
}
fn write_char_sequence(parcel: &mut BorrowedParcel<'_>, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
    proxy::write_int(parcel, 1).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    proxy::write_string16(parcel, value).map_err(native_binder_failure_sdk::status_to_callback_failure)
}
fn read_char_sequence(parcel: &BorrowedParcel<'_>) -> Result<Option<Vec<u16>>, CallbackFailure> {
    if proxy::read_int(parcel) != 1 { return Err(unpaired("EditorInfo Spanned TextUtils creator")); }
    Ok(proxy::read_string16(parcel))
}
