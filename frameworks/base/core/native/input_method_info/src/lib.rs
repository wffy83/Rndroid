// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputMethodInfo.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! Original InputMethodInfo(Context, ResolveInfo, additionalSubtypes) XML constructor.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_input_method_subtype::{InputMethodSubtype, InputMethodSubtypeBuilder};
use crate::native_package_client::ServiceResolveInfo;
use native_system_resources_client::{Resources, ResourceReadError, XmlResourceParser};
use native_throwable_text_abi::CatchMembership;
use std::sync::Arc;
mod sdk;
pub use sdk::{sdk_reference, sdk_list, borrowed_sdk_info};
mod subtype_array;
use subtype_array::SubtypeArray;

mod r {
    mod generated { include!(concat!(env!("OUT_DIR"), "/input_method_resource_ids.rs")); }
    pub use generated::{
        INPUTMETHOD, INPUTMETHOD_SUBTYPE,
        INPUTMETHOD_SUBTYPE_LABEL, INPUTMETHOD_SUBTYPE_ICON,
        INPUTMETHOD_SETTINGSACTIVITY as INPUTMETHOD_SETTINGS_ACTIVITY,
        INPUTMETHOD_ISVRONLY as INPUTMETHOD_IS_VR_ONLY,
        INPUTMETHOD_ISDEFAULT as INPUTMETHOD_IS_DEFAULT,
        INPUTMETHOD_SUPPORTSSWITCHINGTONEXTINPUTMETHOD as INPUTMETHOD_SUPPORTS_SWITCHING_TO_NEXT_INPUT_METHOD,
        INPUTMETHOD_SUPPORTSINLINESUGGESTIONS as INPUTMETHOD_SUPPORTS_INLINE_SUGGESTIONS,
        INPUTMETHOD_SUPPORTSINLINESUGGESTIONSWITHTOUCHEXPLORATION as INPUTMETHOD_SUPPORTS_INLINE_SUGGESTIONS_WITH_TOUCH_EXPLORATION,
        INPUTMETHOD_SUPPRESSESSPELLCHECKER as INPUTMETHOD_SUPPRESSES_SPELL_CHECKER,
        INPUTMETHOD_SHOWININPUTMETHODPICKER as INPUTMETHOD_SHOW_IN_INPUT_METHOD_PICKER,
        INPUTMETHOD_CONFIGCHANGES as INPUTMETHOD_CONFIG_CHANGES,
        INPUTMETHOD_SUPPORTSSTYLUSHANDWRITING as INPUTMETHOD_SUPPORTS_STYLUS_HANDWRITING,
        INPUTMETHOD_STYLUSHANDWRITINGSETTINGSACTIVITY as INPUTMETHOD_STYLUS_HANDWRITING_SETTINGS_ACTIVITY,
        INPUTMETHOD_SUBTYPE_PHYSICALKEYBOARDHINTLANGUAGETAG as INPUTMETHOD_SUBTYPE_PHYSICAL_KEYBOARD_HINT_LANGUAGE_TAG,
        INPUTMETHOD_SUBTYPE_PHYSICALKEYBOARDHINTLAYOUTTYPE as INPUTMETHOD_SUBTYPE_PHYSICAL_KEYBOARD_HINT_LAYOUT_TYPE,
        INPUTMETHOD_SUBTYPE_LANGUAGETAG as INPUTMETHOD_SUBTYPE_LANGUAGE_TAG,
        INPUTMETHOD_SUBTYPE_IMESUBTYPELOCALE as INPUTMETHOD_SUBTYPE_IME_SUBTYPE_LOCALE,
        INPUTMETHOD_SUBTYPE_IMESUBTYPEMODE as INPUTMETHOD_SUBTYPE_IME_SUBTYPE_MODE,
        INPUTMETHOD_SUBTYPE_IMESUBTYPEEXTRAVALUE as INPUTMETHOD_SUBTYPE_IME_SUBTYPE_EXTRA_VALUE,
        INPUTMETHOD_SUBTYPE_ISAUXILIARY as INPUTMETHOD_SUBTYPE_IS_AUXILIARY,
        INPUTMETHOD_SUBTYPE_OVERRIDESIMPLICITLYENABLEDSUBTYPE as INPUTMETHOD_SUBTYPE_OVERRIDES_IMPLICITLY_ENABLED_SUBTYPE,
        INPUTMETHOD_SUBTYPE_SUBTYPEID as INPUTMETHOD_SUBTYPE_SUBTYPE_ID,
        INPUTMETHOD_SUBTYPE_ISASCIICAPABLE as INPUTMETHOD_SUBTYPE_IS_ASCII_CAPABLE,
    };
}

/// Original maximum component-name UTF-16 length.
pub const COMPONENT_NAME_MAX_LENGTH: usize = 1000;
/// Original maximum non-system, not-enabled IMEs admitted from one package.
pub const MAX_IMES_PER_PACKAGE: usize = 20;

/// Immutable original InputMethodInfo. The returned ResolveInfo and each subtype stay shared.
pub struct InputMethodInfo {
    service: Arc<ServiceResolveInfo>,
    id: String,
    settings_activity_name: Option<String>,
    stylus_handwriting_settings_activity: Option<String>,
    default_resource_id: i32,
    subtypes: SubtypeArray,
    // Parcel strings retain UTF-16/null independently of the local package-key view.
    parcel_strings: Option<ParcelStrings>,
    auxiliary: bool,
    force_default: bool,
    supports_switching: bool,
    inline_suggestions: bool,
    inline_suggestions_with_touch_exploration: bool,
    suppresses_spell_checker: bool,
    show_in_picker: bool,
    handled_config_changes: i32,
    supports_stylus_handwriting: bool,
    vr_only: bool,
}

fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

fn resource_failure(mut error: ResourceReadError) -> CallbackFailure {
    if let Some(original) = error.original.take() {
        native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original))
    } else { CallbackFailure::new(error) }
}

fn parser_exception(message: &str) -> CallbackFailure {
    checked_exception("org.xmlpull.v1.XmlPullParserException", Some(message), CatchMembership::XmlPullParser)
}
fn checked_exception(class: &'static str, message: Option<&str>, membership: CatchMembership) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    // Actual constructor-site capture; no cause is assigned by InputMethodInfo's catch.
    let data = unsafe { leaf::native_throwable_leaf_create(
        native_throwable_text_abi::Description::utf8(class, message)
            .with_catch_membership(membership), native_stack_trace_capture()) };
    unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data, retain: leaf::native_throwable_leaf_retain,
            release: leaf::native_throwable_leaf_release, readout: BorrowedException { context: data,
                operations: LocalExceptionReadout { print_no_args: None, describe: Some(leaf::native_throwable_leaf_describe_utf8),
                    print_stack: Some(leaf::native_throwable_leaf_print), leaf_view: Some(leaf::native_throwable_leaf_view),
                    root_view: None, get_cause: None, unknown_host: false, dead_system: false,
                    thread_death: false, runtime_exception: false, java_error: false } } },
        failure: std::ptr::null_mut(),
    }) }
}


fn caught_context_failure(error: &CallbackFailure) -> bool {
    [CatchMembership::NameNotFound, CatchMembership::IndexOutOfBounds, CatchMembership::NumberFormat]
        .into_iter().any(|membership| native_throwable_sdk::has_catch_membership(error, membership))
}


/// Context-independent view of the original PackageManager object returned by
/// this constructor's actual Context. No PackageManager or Resources state lives here.
pub trait InputMethodInfoPackageManager {
    /// Same ServiceInfo.loadXmlMetaData evaluation.
    fn load_service_xml_metadata(&self, service: &ServiceResolveInfo, name: &str)
        -> Result<Option<XmlResourceParser>, CallbackFailure>;
    /// Same queried ApplicationInfo resource paths, without another service query.
    fn resolved_service_resources(&self, service: &ServiceResolveInfo)
        -> Result<native_system_resources_client::PackageResources, CallbackFailure>;
    /// Same ResolveInfo.loadLabel operation.
    fn resolved_service_label(&self, service: &ServiceResolveInfo)
        -> Result<Option<Arc<Vec<u16>>>, CallbackFailure>;
}

/// Only the actual Context operations used by this original class. The same-owner
/// Context adapter breaks the Rust import cycle; it creates no alternate Context.
pub trait InputMethodInfoContext {
    /// Original virtual Context.getPackageManager, outside the XML try/finally.
    fn package_manager(&self)
        -> Result<Option<Box<dyn InputMethodInfoPackageManager>>, CallbackFailure>;
    /// Same Context's original user, before createPackageContext.
    fn registration_user_id(&self) -> i32;
    /// Original createPackageContext(package, 0), getResources, getBoolean expression.
    /// A missing package returns None; a null Resources is the original NPE.
    fn package_default_boolean(&self, package: &str, user: u32, resource: u32)
        -> Result<Option<bool>, CallbackFailure>;
}

impl InputMethodInfo {
    /// InputMethodInfo.loadLabel delegates to this same ResolveInfo, retaining the PM text
    /// result rather than resolving a newer ApplicationInfo or substituting the component ID.
    pub fn load_label_with_package_manager(&self, pm: &dyn InputMethodInfoPackageManager)
        -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> {
        pm.resolved_service_label(&self.service)
    }

    /// ComponentName.flattenToShortString on the original ServiceInfo, before permission filtering.
    pub fn compute_id(service: &ServiceResolveInfo) -> String {
        crate::native_intent::ComponentName::new(&service.service.packageName,
            &service.service.className).flatten_to_short_string()
    }

    /// Parses the service's same metadata snapshot through this actual user-aware Context's PM.
    /// The parser is explicitly closed after the original catch on success and every failure.
    pub fn new_with_context(context: &dyn InputMethodInfoContext, service: Arc<ServiceResolveInfo>,
        additional_subtypes: Option<&[Option<Arc<InputMethodSubtype>>]>) -> Result<Arc<Self>, CallbackFailure> {
        let id = Self::compute_id(&service);
        let mut auxiliary = true;
        // The original virtual getPackageManager is outside the XML try/finally.
        let pm = context.package_manager()?;
        let mut parser: Option<XmlResourceParser> = None;
        let parsed = (|| -> Result<_, CallbackFailure> {
            let pm = pm.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
            parser = pm.load_service_xml_metadata(&service, "android.view.im")?;
            let parser = parser.as_mut().ok_or_else(|| parser_exception("No android.view.im meta-data"))?;
            // This second resource getter is independent of loadXmlMetaData's Resources.
            let resources = Resources::from_package(pm.resolved_service_resources(&service)?);
            let first = loop {
                let event = parser.next_event_classified().map_err(resource_failure)?;
                if event.event_type == 1 || event.event_type == 2 { break event; }
            };
            if first.name.as_deref() != Some("input-method") {
                return Err(parser_exception("Meta-data does not start with input-method tag"));
            }
            let mut array = resources.obtain_attributes(parser, &r::INPUTMETHOD)?;
            let settings_activity = array.get_string_classified(r::INPUTMETHOD_SETTINGS_ACTIVITY)?;
            if service.service.className.encode_utf16().count() > COMPONENT_NAME_MAX_LENGTH
                || settings_activity.as_ref().map_or(false,
                    |name| name.encode_utf16().count() > COMPONENT_NAME_MAX_LENGTH) {
                return Err(parser_exception("Activity name exceeds maximum of 1000 characters"));
            }
            let vr_only = array.get_boolean_classified(r::INPUTMETHOD_IS_VR_ONLY, false)?;
            let default_resource_id = array.get_resource_id_classified(r::INPUTMETHOD_IS_DEFAULT, 0)?;
            let supports_switching = array.get_boolean_classified(r::INPUTMETHOD_SUPPORTS_SWITCHING_TO_NEXT_INPUT_METHOD, false)?;
            let inline_suggestions = array.get_boolean_classified(r::INPUTMETHOD_SUPPORTS_INLINE_SUGGESTIONS, false)?;
            let inline_with_touch = array.get_boolean_classified(r::INPUTMETHOD_SUPPORTS_INLINE_SUGGESTIONS_WITH_TOUCH_EXPLORATION, false)?;
            let suppresses_spell_checker = array.get_boolean_classified(r::INPUTMETHOD_SUPPRESSES_SPELL_CHECKER, false)?;
            let show_in_picker = array.get_boolean_classified(r::INPUTMETHOD_SHOW_IN_INPUT_METHOD_PICKER, true)?;
            let handled_config_changes = array.get_int_classified(r::INPUTMETHOD_CONFIG_CHANGES, 0)?;
            let supports_stylus_handwriting = array.get_boolean_classified(r::INPUTMETHOD_SUPPORTS_STYLUS_HANDWRITING, false)?;
            let stylus_settings = array.get_string_classified(r::INPUTMETHOD_STYLUS_HANDWRITING_SETTINGS_ACTIVITY)?;
            array.recycle_classified()?;

            let depth = first.depth;
            let mut subtypes = Vec::new();
            loop {
                let event = parser.next_event_classified().map_err(resource_failure)?;
                if (event.event_type == 3 && event.depth <= depth) || event.event_type == 1 { break; }
                if event.event_type != 2 { continue; }
                if event.name.as_deref() != Some("subtype") {
                    return Err(parser_exception("Meta-data in input-method does not start with subtype tag"));
                }
                // The AttributeSet is this same cursor, now positioned at this START_TAG.
                let mut array = resources.obtain_attributes(parser, &r::INPUTMETHOD_SUBTYPE)?;
                let hint_language = array.get_string_classified(r::INPUTMETHOD_SUBTYPE_PHYSICAL_KEYBOARD_HINT_LANGUAGE_TAG)?;
                let hint_layout = array.get_string_classified(r::INPUTMETHOD_SUBTYPE_PHYSICAL_KEYBOARD_HINT_LAYOUT_TYPE)?;
                let mut builder = InputMethodSubtypeBuilder::new();
                builder.set_name_resource_id(array.get_resource_id_classified(r::INPUTMETHOD_SUBTYPE_LABEL, 0)?);
                builder.set_icon_resource_id(array.get_resource_id_classified(r::INPUTMETHOD_SUBTYPE_ICON, 0)?);
                // Selected LatinIME XML has null language hints. A non-null locale ID must
                // execute the original ULocale constructor/toLanguageTag, never raw pass-through.
                if hint_language.is_some() { return Err(boundary("InputMethodSubtype physical-keyboard ULocale conversion is unfinished")); }
                builder.set_physical_keyboard_hint(None,
                    hint_layout.unwrap_or_default().to_utf16_vec());
                builder.set_language_tag(array.get_string_classified(r::INPUTMETHOD_SUBTYPE_LANGUAGE_TAG)?
                    .map(|text| text.to_utf16_vec()));
                builder.set_locale(array.get_string_classified(r::INPUTMETHOD_SUBTYPE_IME_SUBTYPE_LOCALE)?
                    .map(|text| text.to_utf16_vec()));
                builder.set_mode(array.get_string_classified(r::INPUTMETHOD_SUBTYPE_IME_SUBTYPE_MODE)?
                    .map(|text| text.to_utf16_vec()));
                builder.set_extra_value(array.get_string_classified(r::INPUTMETHOD_SUBTYPE_IME_SUBTYPE_EXTRA_VALUE)?
                    .map(|text| text.to_utf16_vec()));
                builder.set_auxiliary(array.get_boolean_classified(r::INPUTMETHOD_SUBTYPE_IS_AUXILIARY, false)?);
                builder.set_overrides_implicitly_enabled(array.get_boolean_classified(r::INPUTMETHOD_SUBTYPE_OVERRIDES_IMPLICITLY_ENABLED_SUBTYPE, false)?);
                builder.set_subtype_id(array.get_int_classified(r::INPUTMETHOD_SUBTYPE_SUBTYPE_ID, 0)?);
                builder.set_ascii_capable(array.get_boolean_classified(r::INPUTMETHOD_SUBTYPE_IS_ASCII_CAPABLE, false)?);
                let subtype = builder.build();
                array.recycle_classified()?;
                if !subtype.is_auxiliary() { auxiliary = false; }
                subtypes.push(Some(subtype));
            }
            Ok((settings_activity, stylus_settings, default_resource_id, vr_only, supports_switching,
                inline_suggestions, inline_with_touch, suppresses_spell_checker, show_in_picker,
                handled_config_changes, supports_stylus_handwriting, subtypes))
        })();
        // catch happens before finally. A finally close replaces a pending failure only if
        // its real owner throws; this XmlBlock close has the original void/no-throw contract.
        let parsed = parsed.map_err(|error| if caught_context_failure(&error) {
            parser_exception(&format!("Unable to create context for: {}", service.service.packageName))
        } else { error });
        if let Some(parser) = parser.as_mut() { parser.close(); }
        let (settings_activity_name, stylus_handwriting_settings_activity, default_resource_id,
            vr_only, supports_switching, inline_suggestions, inline_suggestions_with_touch_exploration,
            suppresses_spell_checker, show_in_picker, handled_config_changes,
            supports_stylus_handwriting, mut subtypes) = parsed?;
        if subtypes.is_empty() { auxiliary = false; }
        if let Some(additional) = additional_subtypes {
            for subtype in additional {
                let mut duplicate = false;
                for existing in &subtypes {
                    if match subtype { None => existing.is_none(),
                        Some(subtype) => subtype.equals(existing.as_deref())? } {
                        duplicate = true; break;
                    }
                }
                if !duplicate {
                    subtypes.push(subtype.clone());
                } else {
                    // Current resource String projection is plain UTF-8; no replacement of
                    // the subtype or its original warning is used to hide duplicates.
                    let subtype = subtype.as_ref()
                        .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
                    let mut message: Vec<u16> = "Duplicated subtype definition found: ".to_utf16_vec();
                    message.extend(subtype.nullable_locale().map_or_else(|| "null".to_utf16_vec(), <[u16]>::to_vec));
                    message.extend(", ".encode_utf16());
                    message.extend(subtype.nullable_mode().map_or_else(|| "null".to_utf16_vec(), <[u16]>::to_vec));
                    native_log_println::println_buffer(crate::native_log_output::SYSTEM, 5,
                        &"InputMethodInfo".to_utf16_vec(), &message);
                }
            }
        }
        Ok(Arc::new(Self { service, id, settings_activity_name,
            stylus_handwriting_settings_activity, default_resource_id,
            subtypes: SubtypeArray::new(subtypes), parcel_strings: None, auxiliary,
            force_default: false, supports_switching, inline_suggestions,
            inline_suggestions_with_touch_exploration, suppresses_spell_checker, show_in_picker,
            handled_config_changes, supports_stylus_handwriting, vr_only }))
    }

    /// Same original ID used by the service's map and enabled-name comparison.
    pub fn id(&self) -> &str { &self.id }
    /// Original constructor's VR-only flag, checked only after parsing succeeds.
    pub fn is_vr_only(&self) -> bool { self.vr_only }
    /// Original auxiliary flag, computed before additional-subtype merging.
    pub fn is_auxiliary(&self) -> bool { self.auxiliary }
    /// Original ApplicationInfo.FLAG_SYSTEM from the same queried ApplicationInfo.
    pub fn is_system(&self) -> bool { self.service.applicationFlags & 1 != 0 }
    /// Original package name, without a new PM query or candidate-derived Context.
    pub fn package_name(&self) -> &str { &self.service.service.packageName }
    /// Original isDefault: current user/package Context, then its Resources boolean.
    /// Only actual NameNotFound/Resources.NotFound are false; nullable Resources is NPE.
    pub fn is_default_with_context(&self, context: &dyn InputMethodInfoContext) -> Result<bool, CallbackFailure> {
        if self.force_default { return Ok(true); }
        if self.default_resource_id == 0 { return Ok(false); }
        let result = (|| {
            let user = u32::try_from(context.registration_user_id())
                .map_err(|_| boundary("InputMethodInfo.isDefault needs the Context's concrete user"))?;
            Ok(context.package_default_boolean(self.package_name(), user,
                self.default_resource_id as u32)?.unwrap_or(false))
        })();
        match result {
            Err(error) if native_throwable_sdk::has_catch_membership(&error, CatchMembership::NameNotFound)
                || native_throwable_sdk::has_catch_membership(&error, CatchMembership::MissingResource) => Ok(false),
            result => result,
        }
    }
    /// Same original ResolveInfo/ApplicationInfo projection; not a new Package query.
    pub fn service(&self) -> &Arc<ServiceResolveInfo> { &self.service }
    /// Original getSubtypeCount; it does not decompress the array.
    pub fn subtype_count(&self) -> i32 { self.subtypes.count() }
    /// Original getSubtypeAt, preserving nullable entries and lazy decode failures.
    pub fn subtype_at(&self, index: i32) -> Result<Option<Arc<InputMethodSubtype>>, CallbackFailure> {
        self.subtypes.get(index)
    }
    /// Same internal original dereference at each loop iteration, not an eager null scan.
    pub fn required_subtype(&self, index: i32) -> Result<Arc<InputMethodSubtype>, CallbackFailure> {
        self.subtype_at(index)?.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))
    }
    /// Same original getSubtypeAt iteration, retaining every object.
    pub fn subtypes(&self) -> impl Iterator<Item = Result<Arc<InputMethodSubtype>, CallbackFailure>> + '_ {
        (0..self.subtype_count()).map(|index| self.required_subtype(index))
    }
    /// Original hash lookup stops at the first same subtype hash.
    pub fn subtype_index_for_hash(&self, hash: i32) -> Result<i32, CallbackFailure> {
        for (index, subtype) in self.subtypes().enumerate() {
            if subtype?.hash_code() == hash { return Ok(index as i32); }
        }
        Ok(-1)
    }
    /// Same returned Android String contents, not a private APP layout or lossy codec.
    pub fn id_utf16(&self) -> Option<Vec<u16>> {
        self.parcel_strings.as_ref().map_or_else(|| Some(self.id.to_utf16_vec()),
            |strings| strings.id.clone())
    }
    /// Original equals invokes this Info's mId.equals on the other same Info's mId.
    pub fn equals_info(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let Some(other) = other else { return Ok(false); };
        if std::ptr::eq(self, other) { return Ok(true); }
        let id = self.id_utf16().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        Ok(other.id_utf16().as_deref() == Some(id.as_slice()))
    }
    /// Original InputMethodInfo.writeToParcel order; the same subtype-array cache is used.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        use binder::Parcelable;
        use native_binder_death::proxy::{write_int, write_string16, write_string8_utf16};
        let strings = self.parcel_strings.clone().unwrap_or_else(|| ParcelStrings {
            id: Some(self.id.to_utf16_vec()),
            settings: self.settings_activity_name.as_ref().map(|value| value.to_utf16_vec()),
            stylus_settings: self.stylus_handwriting_settings_activity.as_ref()
                .map(|value| value.to_utf16_vec()) });
        let status = native_binder_failure_sdk::status_to_callback_failure;
        write_string16(parcel, strings.id.as_deref()).map_err(status)?;
        write_string16(parcel, strings.settings.as_deref()).map_err(status)?;
        for value in [self.default_resource_id, i32::from(self.auxiliary),
            i32::from(self.supports_switching), i32::from(self.inline_suggestions),
            i32::from(self.inline_suggestions_with_touch_exploration),
            i32::from(self.suppresses_spell_checker), i32::from(self.show_in_picker),
            i32::from(self.vr_only)] { write_int(parcel, value).map_err(status)?; }
        self.service.write_to_parcel(parcel).map_err(|code| status(code.into()))?;
        self.subtypes.write(parcel)?;
        write_int(parcel, self.handled_config_changes).map_err(status)?;
        write_int(parcel, i32::from(self.supports_stylus_handwriting)).map_err(status)?;
        write_string8_utf16(parcel, strings.stylus_settings.as_deref()).map_err(status)
    }
    /// Original Parcel constructor. ResolveInfo uses the same existing native facts codec.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Arc<Self>, CallbackFailure> {
        use binder::Parcelable;
        use native_binder_death::proxy::{read_int, read_string16, read_string8_utf16};
        let id = read_string16(parcel); let settings = read_string16(parcel);
        let default_resource_id = read_int(parcel);
        let auxiliary = read_int(parcel) == 1;
        let supports_switching = read_int(parcel) == 1;
        let inline_suggestions = read_int(parcel) == 1;
        let inline_suggestions_with_touch_exploration = read_int(parcel) == 1;
        let suppresses_spell_checker = read_int(parcel) != 0;
        let show_in_picker = read_int(parcel) != 0;
        let vr_only = read_int(parcel) != 0;
        let mut service = ServiceResolveInfo::default();
        service.read_from_parcel(parcel).map_err(|code|
            native_binder_failure_sdk::status_to_callback_failure(code.into()))?;
        let subtypes = SubtypeArray::read(parcel)?;
        let handled_config_changes = read_int(parcel);
        let supports_stylus_handwriting = read_int(parcel) != 0;
        let stylus_settings = read_string8_utf16(parcel);
        // Only the existing internal package-key/display projection is UTF-8;
        // public getters/equality and re-parceling use the original nullable UTF-16.
        Ok(Arc::new(Self { service: Arc::new(service),
            id: id.as_deref().map(String::from_utf16_lossy).unwrap_or_default(),
            settings_activity_name: settings.as_deref().map(String::from_utf16_lossy),
            stylus_handwriting_settings_activity: stylus_settings.as_deref().map(String::from_utf16_lossy),
            parcel_strings: Some(ParcelStrings { id, settings, stylus_settings }),
            default_resource_id, subtypes, auxiliary, force_default: false, supports_switching,
            inline_suggestions, inline_suggestions_with_touch_exploration, suppresses_spell_checker,
            show_in_picker, handled_config_changes, supports_stylus_handwriting, vr_only }))
    }
    /// Original immutable constructor fields used by subsequent IMMS selection.
    pub fn values(&self) -> InputMethodValues<'_> {
        InputMethodValues { settings_activity_name: self.settings_activity_name.as_deref(),
            stylus_handwriting_settings_activity: self.stylus_handwriting_settings_activity.as_deref(),
            default_resource_id: self.default_resource_id, force_default: self.force_default,
            supports_switching: self.supports_switching, inline_suggestions: self.inline_suggestions,
            inline_suggestions_with_touch_exploration: self.inline_suggestions_with_touch_exploration,
            suppresses_spell_checker: self.suppresses_spell_checker, show_in_picker: self.show_in_picker,
            handled_config_changes: self.handled_config_changes,
            supports_stylus_handwriting: self.supports_stylus_handwriting }
    }
}

#[derive(Clone)]
struct ParcelStrings { id: Option<Vec<u16>>, settings: Option<Vec<u16>>, stylus_settings: Option<Vec<u16>> }

impl PartialEq for InputMethodInfo {
    fn eq(&self, other: &Self) -> bool { self.id == other.id }
}
impl Eq for InputMethodInfo {}

/// Borrowed immutable fields; no subtype, resource or locale operation runs here.
pub struct InputMethodValues<'a> {
    /// Nullable original settings component.
    pub settings_activity_name: Option<&'a str>,
    /// Nullable original handwriting settings component.
    pub stylus_handwriting_settings_activity: Option<&'a str>,
    /// Original boolean resource ID, not its eagerly resolved value.
    pub default_resource_id: i32,
    /// Original production constructor always sets false.
    pub force_default: bool,
    /// Original switching-to-next support.
    pub supports_switching: bool,
    /// Original inline-suggestion support.
    pub inline_suggestions: bool,
    /// Original touch-exploration inline-suggestion support.
    pub inline_suggestions_with_touch_exploration: bool,
    /// Original spell-checker suppression flag.
    pub suppresses_spell_checker: bool,
    /// Original picker visibility flag.
    pub show_in_picker: bool,
    /// Original handled configuration mask.
    pub handled_config_changes: i32,
    /// Original stylus-handwriting support.
    pub supports_stylus_handwriting: bool,
}
