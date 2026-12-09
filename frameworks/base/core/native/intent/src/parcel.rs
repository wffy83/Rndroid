// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `Intent`'s original Java Parcelable layout for Framework Binder transactions.
//!
//! The process-local `Intent` projection predates cross-process Activity launches. This wrapper
//! retains Parcel-only fields alongside that same value instead of silently dropping them while
//! resolving an Activity or granting access to its nested ClipData items.

#[cfg(native_framework_libcore)]
use crate::native_process_uid;
use super::{ComponentName, Intent};
#[cfg(test)]
use binder::binder_impl::Parcel;
use binder::{binder_impl::BorrowedParcel, Parcelable, StatusCode};
use crate::native_bundle::{read_string8, Bundle, BundleWriteEntry, BundleWriteValue, ScalarValue};
use crate::native_rect::Rect;
#[cfg(native_framework_libcore)]
use super::clip_data::{self, ClipData};
#[cfg(native_framework_libcore)]
use std::sync::Arc;

/// One original Intent plus its Parcel-only fields, shared by the APP client and ATMS owner.
#[derive(Clone, Debug)]
pub struct ParcelledIntent<Text = String, Extras = Bundle, UriValue = Text,
    ComponentValue = ComponentName<Text>, Categories = super::OrderedStringSet<Text>> {
    /// Existing shared Intent resolution and matching value.
    pub value: Intent<Text, UriValue, ComponentValue, Categories>,
    /// Original Uri parcel type 1/2/3, retained when the data URI is present.
    pub data_uri_type: i32,
    /// Original optional source bounds.
    pub source_bounds: Option<Rect>,
    /// Original recursive selector, distinct from this Intent's resolved component.
    pub selector: Option<Box<Self>>,
    /// Original ClipData, retained when the same Intent is copied or forwarded.
    #[cfg(native_framework_libcore)]
    pub clip_data: Option<Arc<ClipData<Self>>>,
    /// Original `mContentUserHint`.
    pub content_user_hint: i32,
    /// Original lazy extras Bundle, including its Binder objects and file descriptors.
    pub extras: Option<Extras>,
    /// Original recursive Intent identity before fill-in/mutation.
    pub original_intent: Option<Box<Self>>,
    /// Original constructor marks a received Intent with `LOCAL_FLAG_FROM_PARCEL`.
    pub originated_from_parcel: bool,
    /// Original process-local trust flags; these are not written into the Parcel.
    pub local_flags: i32,
}

impl<Text, Extras, UriValue, ComponentValue, Categories: Default> Default
    for ParcelledIntent<Text, Extras, UriValue, ComponentValue, Categories> {
    fn default() -> Self {
        Self { value: Intent::default(), data_uri_type: 0, source_bounds: None,
            selector: None,
            #[cfg(native_framework_libcore)]
            clip_data: None,
            content_user_hint: -2, extras: None, original_intent: None,
            originated_from_parcel: false, local_flags: 0 }
    }
}

/// Failure from the original process-entry body, not successful handling of an unpaired value.
#[derive(Debug)]
pub enum ProcessEntryError {
    /// Original Parcel access error, retained for typed nested values.
    Parcel(binder::StatusCode),
    /// Same original Bundle lookup failure, without losing its object or cause.
    Original(native_handler_runtime::CallbackFailure),
    /// A not-yet-admitted URI or Bluetooth consumer.
    Unpaired(&'static str),
}
impl std::fmt::Display for ProcessEntryError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Parcel(error) => write!(out, "{error:?}"),
            Self::Original(error) => std::fmt::Debug::fmt(error, out),
            Self::Unpaired(message) => out.write_str(message) }
    }
}
impl std::error::Error for ProcessEntryError {}

impl From<Intent> for ParcelledIntent {
    fn from(value: Intent) -> Self {
        Self {
            value,
            ..Self::default()
        }
    }
}

impl ParcelledIntent {
    /// Original Intent.toString for this admitted Parcel object, using the
    /// existing secure base formatter and actual Parcel-only field presence.
    pub fn to_string_original(&self)->String {
        format!("Intent {{ {} }}",self.short_diagnostic(true))
    }
    /// Original toInsecureString explicitly permits the same raw URI spelling.
    pub fn to_insecure_string_original(&self)->String {
        format!("Intent {{ {} }}",self.short_diagnostic(false))
    }
    /// Original pending-new-intent diagnostic: secure=false, component=true,
    /// extras=false, clip=false, on the same Parcelled Intent.
    pub fn pending_short_string_original(&self)->String {self.format_short_diagnostic(false,false)}
    fn short_diagnostic(&self,secure:bool)->String {self.format_short_diagnostic(secure,true)}
    fn format_short_diagnostic(&self,secure:bool,extras:bool)->String {
        let mut text=if secure{self.value.to_short_string()}else{self.value.to_insecure_short_string()};
        let append=|text:&mut String,value:&str|{if !text.is_empty(){text.push(' ');}text.push_str(value);};
        if let Some(bounds)=&self.source_bounds {
            append(&mut text,&format!("bnds=[{},{}][{},{}]",bounds.left,bounds.top,bounds.right,bounds.bottom));
        }
        #[cfg(native_framework_libcore)]
        if extras {
            if let Some(clip) = &self.clip_data {
                append(&mut text, &format!("(has clip, {} items)", clip.len()));
            }
        }
        if extras&&self.extras.is_some(){append(&mut text,"(has extras)");}
        if self.content_user_hint!=-2{append(&mut text,&format!("u={}",self.content_user_hint));}
        if let Some(selector)=&self.selector {
            text.push_str(" sel=");text.push_str(&selector.format_short_diagnostic(secure,extras));text.push('}');
        }
        if let Some(original)=&self.original_intent {
            text.push_str(" org={");text.push_str(&original.format_short_diagnostic(secure,extras));text.push('}');
        }
        text
    }

    /// Original createChooser retains the nested Intent and its shareable URI grants.
    pub fn create_chooser(target:Self,title:Option<&[u16]>)
        ->Result<Self,native_handler_runtime::CallbackFailure> {
        #[cfg(not(native_framework_libcore))]
        if target.value.flags & 0xc3 != 0 {
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Intent.createChooser ClipData/URI grant migration is not paired")));
        }
        let write=|parcel:&mut BorrowedParcel<'_>|target.write_to_parcel(parcel);
        let mut entries=vec![BundleWriteEntry { key:"android.intent.extra.INTENT",
            value:BundleWriteValue::Parcelable { class_name:"android.content.Intent",write:&write } }];
        if let Some(title)=title { entries.push(BundleWriteEntry { key:"android.intent.extra.TITLE",
            value:BundleWriteValue::StringUtf16(Some(title)) }); }
        let chooser = Self { value:Intent::with_action("android.intent.action.CHOOSER"),
            extras:Some(Bundle::from_original_typed_entries(&entries)?),..Self::default() };
        #[cfg(native_framework_libcore)]
        let chooser = {
            let mut chooser = chooser;
            chooser.copy_chooser_grants(&target)?;
            chooser
        };
        Ok(chooser)
    }

    #[cfg(native_framework_libcore)]
    fn copy_chooser_grants(&mut self, target: &Self) -> Result<(), native_handler_runtime::CallbackFailure> {
        use native_utf16::EncodeUtf16 as _;
        let grant_flags = target.value.flags & 0xc3;
        if grant_flags == 0 { return Ok(()); }
        self.clip_data = if let Some(clip) = &target.clip_data {
            Some(clip.clone())
        } else if let Some(uri) = &target.value.data_uri {
            let kind = if target.data_uri_type == 0 { 1 } else { target.data_uri_type };
            let uri = crate::native_uri::Uri::from_parcel_spelling(kind, uri.to_utf16_vec())
                .map_err(crate::native_binder_failure_sdk::status_to_callback_failure)?;
            let mime_type = target.value.mime_type.as_deref().map(|mime| mime.to_utf16_vec());
            Some(Arc::new(ClipData::for_chooser_uri(Arc::new(uri), mime_type)?))
        } else { None };
        if self.clip_data.is_some() { self.value.flags |= grant_flags; }
        Ok(())
    }
    /// Intent.prepareToEnterProcess on this actual received allocation. The Home
    /// system-UID path retains the original content-user hint without fixing URIs.
    #[cfg(target_os = "android")]
    pub fn prepare_to_enter_process(&mut self, protected: bool,
        source: &framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState)
        -> Result<(), ProcessEntryError> {
        self.prepare_to_enter_process_flags(if protected { 1 << 2 } else { 0 }, source)
    }

    #[cfg(target_os = "android")]
    fn prepare_to_enter_process_flags(&mut self, flags: i32,
        _source: &framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState)
        -> Result<(), ProcessEntryError> {
        if let Some(extras) = self.extras.as_ref() { extras.set_defusable(true); }
        if let Some(selector) = self.selector.as_mut() {
            selector.prepare_to_enter_process_flags(0, _source)?;
        }
        #[cfg(native_framework_libcore)]
        if let Some(clip) = &self.clip_data {
            for item in clip.items() {
                if let Some(nested) = item.intent() {
                    nested.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .prepare_to_enter_process_flags(0, _source)?;
                }
            }
        }
        if let Some(original) = self.original_intent.as_mut() {
            original.prepare_to_enter_process_flags(0, _source)?;
        }
        if self.content_user_hint != -2 && native_process_uid::my_uid() % 100_000 != 1000 {
            return Err(ProcessEntryError::Unpaired("Intent.fixUris process-entry consumer is not paired"));
        }
        self.local_flags |= flags;
        if self.value.action.as_deref().map_or(false, |action| action.starts_with("android.bluetooth.")) {
            let has_device = match self.extras.as_ref() {
                Some(extras) => extras.contains_key(Some("android.bluetooth.device.extra.DEVICE"))
                    .map_err(ProcessEntryError::Original)?,
                None => false,
            };
            if has_device {
                return Err(ProcessEntryError::Unpaired("Intent BluetoothDevice extras process-entry consumer is not paired"));
            }
        }
        Ok(())
    }

    /// `Intent.hasFileDescriptors` only checks its extras Bundle, not selector or ClipData.
    /// The Bundle retains the exact libbinder Parcel FD state from the received wire.
    pub fn has_file_descriptors(&self) -> bool {
        self.extras
            .as_ref()
            .map_or(false, Bundle::has_file_descriptors)
    }

    /// `Intent.makeMainSelectorActivity`: outer MAIN/LAUNCHER and a distinct selector carrying
    /// the supplied action/category. NEW_TASK is deliberately not set by this constructor.
    pub fn make_main_selector_activity(selector_action: &str, selector_category: &str) -> Self {
        let mut value = Intent::with_action("android.intent.action.MAIN");
        value.add_category("android.intent.category.LAUNCHER");
        let mut selector = Intent::with_action(selector_action);
        selector.add_category(selector_category);
        Self {
            value,
            selector: Some(Box::new(Self::from(selector))),
            ..Self::default()
        }
    }
}

impl Parcelable for ParcelledIntent {
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        // Process-local typed extras are not this Parcel's Bundle. Until a shared Bundle value
        // converter exists, rejecting them prevents `From<Intent>` from silently erasing data.
        if self.value.client_label.is_some()
            || self.value.client_intent.is_some()
            || self.value.alarm_count.is_some()
            || self.value.reboot_nowait.is_some()
            || self.value.time_zone.is_some()
            || self.value.extra_uid.is_some()
            || self.value.extra_user_handle.is_some()
            || self.value.extra_user.is_some()
            || self.value.extra_replacing.is_some()
            || self.value.extra_removed_for_all_users.is_some()
            || self.value.extra_dock_state.is_some()
            || self.value.extra_hdmi_plugged_state.is_some()
            || self.value.extra_subscription_index.is_some()
            || self.value.extra_slot_index.is_some()
            || self.value.extra_device_type.is_some()
            || self.value.extra_is_active.is_some()
            || self.value.extra_realtime_ns.is_some()
            || self.value.extra_packages.is_some()
            || self.value.extra_changed_package_list.is_some()
            || self.value.extra_changed_component_name_list.is_some()
            || self.value.extra_changed_component_name.is_some()
            || self.value.extra_dont_kill_app.is_some()
            || self.value.extra_reason.is_some()
            || self.value.extra_changed_uid_list.is_some()
            || self.value.extra_app_widget_ids.is_some()
            || self.value.extra_app_widget_id.is_some()
            || (self.value.data_uri.is_none() && self.value.data.has_uri)
            || (self.value.extra_condition_id.is_none()
                && self.value.extra_condition_id_uri_type != 0)
        {
            return Err(StatusCode::BAD_VALUE);
        }
        write_string8(parcel, self.value.action.as_deref())?;
        match self.value.data_uri.as_deref() {
            Some(uri) => {
                let uri_type = if self.data_uri_type == 0 {
                    1
                } else {
                    self.data_uri_type
                };
                if !(1..=3).contains(&uri_type) {
                    return Err(StatusCode::BAD_VALUE);
                }
                parcel.write(&uri_type)?;
                write_string8(parcel, Some(uri))?;
            }
            None => {
                if self.data_uri_type != 0 {
                    return Err(StatusCode::BAD_VALUE);
                }
                parcel.write(&0i32)?;
            }
        }
        write_string8(parcel, self.value.mime_type.as_deref())?;
        write_string8(parcel, self.value.identifier.as_deref())?;
        parcel.write(&(self.value.flags as i32))?;
        write_string8(parcel, self.value.package_name.as_deref())?;
        if let Some(component) = &self.value.component {
            parcel.write(&Some(component.package_name().to_owned()))?;
            parcel.write(&Some(component.class_name().to_owned()))?;
        } else {
            parcel.write(&Option::<String>::None)?;
        }
        if let Some(bounds) = self.source_bounds {
            parcel.write(&1i32)?;
            parcel.write(&bounds.left)?;
            parcel.write(&bounds.top)?;
            parcel.write(&bounds.right)?;
            parcel.write(&bounds.bottom)?;
        } else {
            parcel.write(&0i32)?;
        }
        let count =
            i32::try_from(self.value.categories.len()).map_err(|_| StatusCode::BAD_VALUE)?;
        parcel.write(&count)?;
        // Java Intent stores categories in ArraySet: valueAt() iterates ascending signed
        // String.hashCode, keeping insertion order only among equal-hash values.
        let mut categories: Vec<&String> = self.value.categories.iter().collect();
        categories.sort_by_key(|category| java_string_hash_code(category));
        for category in categories {
            write_string8(parcel, Some(category))?;
        }
        if let Some(selector) = &self.selector {
            parcel.write(&1i32)?;
            selector.write_to_parcel(parcel)?;
        } else {
            parcel.write(&0i32)?;
        }
        #[cfg(native_framework_libcore)]
        {
            parcel.write(&i32::from(self.clip_data.is_some()))?;
            if let Some(clip) = &self.clip_data {
                clip.write(parcel, |intent, parcel| intent.write_to_parcel(parcel).map_err(|error|
                    crate::native_binder_failure_sdk::status_to_callback_failure(error.into())))
                    .map_err(clip_data::parcel_status)?;
            }
        }
        #[cfg(not(native_framework_libcore))]
        parcel.write(&0i32)?;
        parcel.write(&self.content_user_hint)?;
        // All reached extras use the one original Bundle. With no projected typed values
        // to verify, forward that complete Bundle without unmarshalling its Parcelable
        // contents. Otherwise keep the existing consistency check; never replace unknown
        // Parcel entries with a newly synthesized partial Bundle.
        let mut requested = Vec::new();
        let mut values = Vec::new();
        for (key, value) in [
            ("android.service.wallpaper.extra.FROM_FOREGROUND_APP", self.value.extra_from_foreground_app),
            ("android.intent.extra.FROM_HOME_KEY", self.value.extra_from_home_key),
        ] {
            if let Some(value) = value {
                requested.push((key, ScalarValue::Boolean(value)));
                values.push(BundleWriteEntry { key, value: BundleWriteValue::Boolean(value) });
            }
        }
        for (key, value) in [
            ("android.intent.extra.EXTRA_START_REASON", self.value.extra_start_reason.as_deref()),
            ("android.intent.extra.TEXT", self.value.extra_text.as_deref()),
            ("key", self.value.extra_key.as_deref()),
            ("input_method_id", self.value.extra_input_method_id.as_deref()),
            ("android.app.extra.AUTOMATIC_ZEN_RULE_ID",
                self.value.extra_automatic_zen_rule_id.as_deref()),
        ] {
            if let Some(value) = value {
                requested.push((key, ScalarValue::String(Some(value.to_owned()))));
                values.push(BundleWriteEntry { key, value: BundleWriteValue::String(Some(value)) });
            }
        }
        for (key, value) in [
            ("state", self.value.extra_phone_state.as_ref()),
            ("setting_name", self.value.extra_setting_name.as_ref()),
            ("new_value", self.value.extra_setting_new_value.as_ref()),
        ] {
            if let Some(value) = value {
                requested.push((key, ScalarValue::String(value.clone())));
                values.push(BundleWriteEntry { key,
                    value: BundleWriteValue::String(value.as_deref()) });
            }
        }
        for (key, value) in [
            ("android.intent.extra.distraction_restrictions",
                self.value.extra_distraction_restrictions),
            ("restored_from_sdk_int", self.value.extra_setting_restored_from_sdk_int),
            ("android.app.extra.RESOURCE_TYPE", self.value.extra_resource_type),
        ] {
            if let Some(value) = value {
                requested.push((key, ScalarValue::Integer(value)));
                values.push(BundleWriteEntry { key, value: BundleWriteValue::Integer(value) });
            }
        }
        if let Some(value) = self.value.extra_time {
            requested.push(("time", ScalarValue::Long(value)));
            values.push(BundleWriteEntry { key: "time", value: BundleWriteValue::Long(value) });
        }
        if let Some(value) = self.value.extra_user_id {
            requested.push(("userId", ScalarValue::Integer(value)));
            values.push(BundleWriteEntry { key: "userId", value: BundleWriteValue::Integer(value) });
        }
        if let Some(value) = self.value.extra_automatic_zen_rule_status {
            let key = "android.app.extra.AUTOMATIC_ZEN_RULE_STATUS";
            requested.push((key, ScalarValue::Integer(value)));
            values.push(BundleWriteEntry { key, value: BundleWriteValue::Integer(value) });
        }
        let condition_uri_type = if self.value.extra_condition_id_uri_type == 0 {
            1 // Uri.parse produces StringUri for a new string-valued condition ID.
        } else {
            self.value.extra_condition_id_uri_type
        };
        let condition_uri_class = match condition_uri_type {
            1 => "android.net.Uri$StringUri",
            2 => "android.net.Uri$OpaqueUri",
            3 => "android.net.Uri$HierarchicalUri",
            _ => return Err(StatusCode::BAD_VALUE),
        };
        let write_condition_uri = |out: &mut BorrowedParcel<'_>| {
            out.write(&condition_uri_type)?;
            write_string8(out, self.value.extra_condition_id.as_deref())
        };
        if let Some(value) = self.value.extra_condition_id.as_deref() {
            requested.push(("condition_id", ScalarValue::Uri {
                spelling: value.to_owned(), parcel_type: condition_uri_type,
            }));
            values.push(BundleWriteEntry { key: "condition_id",
                value: BundleWriteValue::Parcelable {
                    class_name: condition_uri_class, write: &write_condition_uri,
                } });
        }
        let synthesized = if let Some(existing) = self.extras.as_ref().filter(|bundle| !bundle.is_empty()) {
            if !requested.is_empty() {
                let entries = existing.scalar_entries()?;
                for (key, value) in &requested {
                    if !entries.iter().any(|(actual_key, actual_value)|
                        actual_key == *key && actual_value == value) {
                        return Err(StatusCode::BAD_VALUE);
                    }
                }
            }
            None
        } else if values.is_empty() {
            None
        } else {
            Some(Bundle::from_typed_entries(&values)?)
        };
        Bundle::write_nullable(parcel, synthesized.as_ref().or(self.extras.as_ref()))?;
        if let Some(original) = &self.original_intent {
            parcel.write(&1i32)?;
            original.write_to_parcel(parcel)?;
        } else {
            parcel.write(&0i32)?;
        }
        Ok(())
    }

    fn read_from_parcel(&mut self, parcel: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
        *self = Self::read_body(parcel, 0)?;
        Ok(())
    }
}

impl ParcelledIntent {
    fn read_body(parcel: &BorrowedParcel<'_>, depth: usize) -> Result<Self, StatusCode> {
        // These fields are recursively inlined, including ClipData item Intents.
        // Bound native stack use before walking client-controlled nests.
        if depth >= super::PARCEL_NESTING_LIMIT { return Err(StatusCode::BAD_VALUE); }
        let action = read_string8(parcel)?;
        let uri_type: i32 = parcel.read()?;
        let data_uri = match uri_type {
            0 => None,
            1..=3 => Some(read_string8(parcel)?.ok_or(StatusCode::BAD_VALUE)?),
            _ => return Err(StatusCode::BAD_VALUE),
        };
        let mime_type = read_string8(parcel)?;
        let identifier = read_string8(parcel)?;
        let flags: i32 = parcel.read()?;
        let package_name = read_string8(parcel)?;
        // ComponentName.writeToParcel uses Java String16, unlike Intent's String8 fields.
        let component = match parcel.read::<Option<String>>()? {
            Some(package) => Some(ComponentName::new(
                package,
                parcel
                    .read::<Option<String>>()?
                    .ok_or(StatusCode::BAD_VALUE)?,
            )),
            None => None,
        };
        let source_bounds = if parcel.read::<i32>()? != 0 {
            Some(Rect {
                left: parcel.read()?,
                top: parcel.read()?,
                right: parcel.read()?,
                bottom: parcel.read()?,
            })
        } else {
            None
        };
        let count: i32 = parcel.read()?;
        let mut categories = super::OrderedStringSet::default();
        if count > 0 {
            for _ in 0..count {
                categories.insert(read_string8(parcel)?.ok_or(StatusCode::BAD_VALUE)?);
            }
        }
        let selector = if parcel.read::<i32>()? != 0 {
            Some(Box::new(Self::read_body(parcel, depth + 1)?))
        } else {
            None
        };
        let has_clip = parcel.read::<i32>()? != 0;
        #[cfg(native_framework_libcore)]
        let clip_data = if has_clip {
            Some(Arc::new(ClipData::read(parcel, |parcel| Self::read_body(parcel, depth + 1))?))
        } else { None };
        #[cfg(not(native_framework_libcore))]
        if has_clip { return Err(StatusCode::BAD_VALUE); }
        let content_user_hint = parcel.read()?;
        let extras = Bundle::read_nullable(parcel)?;
        let original_intent = if parcel.read::<i32>()? != 0 {
            Some(Box::new(Self::read_body(parcel, depth + 1)?))
        } else {
            None
        };
        // Keep an opaque received Bundle byte-for-byte even when it contains other Parcelable
        // kinds. The current Home caller writes a single scalar String, so that reached read
        // decodes the reason; unrelated Bundles must not regress merely by crossing this wire.
        let scalars = extras.as_ref().and_then(|bundle| bundle.scalar_entries().ok())
            .unwrap_or_default();
        let string = |name: &str| scalars.iter().find_map(|(key, value)|
            if key == name { match value { ScalarValue::String(value) => value.clone(),
                _ => None } } else { None });
        let extra_start_reason = string("android.intent.extra.EXTRA_START_REASON");
        let extra_from_home_key = scalars.iter().find_map(|(key, value)| match value {
            ScalarValue::Boolean(value) if key == "android.intent.extra.FROM_HOME_KEY" => Some(*value),
            _ => None,
        });
        let extra_text = string("android.intent.extra.TEXT");
        let extra_key = string("key");
        let extra_automatic_zen_rule_id = string("android.app.extra.AUTOMATIC_ZEN_RULE_ID");
        let extra_input_method_id = string("input_method_id");
        let extra_from_foreground_app = scalars.iter().find_map(|(key, value)|
            if key == "android.service.wallpaper.extra.FROM_FOREGROUND_APP" {
                match value { ScalarValue::Boolean(value) => Some(*value), _ => None }
            } else { None });
        let nullable_string = |name: &str| scalars.iter().find_map(|(key, value)|
            if key == name { match value { ScalarValue::String(value) => Some(value.clone()),
                _ => None } } else { None });
        let integer = |name: &str| scalars.iter().find_map(|(key, value)|
            if key == name { match value { ScalarValue::Integer(value) => Some(*value),
                _ => None } } else { None });
        let extra_phone_state = nullable_string("state");
        let extra_setting_name = nullable_string("setting_name");
        let extra_setting_new_value = nullable_string("new_value");
        let extra_distraction_restrictions = integer("android.intent.extra.distraction_restrictions");
        let extra_setting_restored_from_sdk_int = integer("restored_from_sdk_int");
        let extra_resource_type = integer("android.app.extra.RESOURCE_TYPE");
        let extra_time = scalars.iter().find_map(|(key, value)|
            if key == "time" { match value { ScalarValue::Long(value) => Some(*value),
                _ => None } } else { None });
        let extra_user_id = scalars.iter().find_map(|(key, value)|
            if key == "userId" { match value { ScalarValue::Integer(value) => Some(*value),
                _ => None } } else { None });
        let extra_automatic_zen_rule_status = scalars.iter().find_map(|(key, value)|
            if key == "android.app.extra.AUTOMATIC_ZEN_RULE_STATUS" {
                match value { ScalarValue::Integer(value) => Some(*value), _ => None }
            } else { None });
        let extra_condition_id = scalars.iter().find_map(|(key, value)|
            if key == "condition_id" { match value { ScalarValue::Uri { spelling, parcel_type } =>
                Some((spelling.clone(), *parcel_type)), _ => None } } else { None });
        let mut value = Intent {
            action,
            identifier,
            flags: flags as u32,
            package_name,
            component,
            categories,
            extra_start_reason,
            extra_from_home_key,
            extra_text,
            extra_time,
            extra_condition_id: extra_condition_id.as_ref().map(|(spelling, _)| spelling.clone()),
            extra_condition_id_uri_type: extra_condition_id.map_or(0, |(_, parcel_type)| parcel_type),
            extra_key,
            extra_phone_state,
            extra_setting_name,
            extra_setting_new_value,
            extra_distraction_restrictions,
            extra_setting_restored_from_sdk_int,
            extra_resource_type,
            extra_user_id,
            extra_automatic_zen_rule_id,
            extra_automatic_zen_rule_status,
            extra_input_method_id,
            extra_from_foreground_app,
            ..Intent::default()
        };
        value.set_data_and_mime_type(data_uri, mime_type);
        Ok(Self {
            value,
            data_uri_type: uri_type,
            source_bounds,
            selector,
            #[cfg(native_framework_libcore)]
            clip_data,
            content_user_hint,
            extras,
            original_intent,
            originated_from_parcel: true,
            local_flags: 1 << 1,
        })
    }
}

fn java_string_hash_code(value: &str) -> i32 {
    value.encode_utf16().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

binder::impl_serialize_for_parcelable!(ParcelledIntent);
binder::impl_deserialize_for_parcelable!(ParcelledIntent);

// Java Parcel.writeString8 is length + UTF-8 bytes + a NUL byte, 4-byte aligned. NDK's
// String serializer writes UTF-16, so it cannot be used for these fields.
fn write_string8(parcel: &mut BorrowedParcel<'_>, value: Option<&str>) -> Result<(), StatusCode> {
    let Some(value) = value else { return parcel.write(&-1i32); };
    let length = i32::try_from(value.len()).map_err(|_| StatusCode::BAD_VALUE)?;
    let mut bytes = Vec::with_capacity(value.len() + 1);
    bytes.extend_from_slice(value.as_bytes());
    bytes.push(0);
    let start = parcel.get_data_position();
    parcel.write(&bytes)?;
    let end = parcel.get_data_position();
    unsafe {
        parcel.set_data_position(start)?;
    }
    parcel.write(&length)?;
    unsafe {
        parcel.set_data_position(end)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string8_layout_is_not_ndk_string16() {
        let mut parcel = Parcel::new();
        write_string8(&mut parcel.borrowed(), Some("abc")).unwrap();
        assert_eq!(parcel.borrowed_ref().get_data_size(), 8);
        unsafe {
            parcel.borrowed_ref().set_data_position(0).unwrap();
        }
        assert_eq!(parcel.borrowed_ref().read::<i32>().unwrap(), 3);
        unsafe {
            parcel.borrowed_ref().set_data_position(0).unwrap();
        }
        assert_eq!(
            read_string8(parcel.borrowed_ref()).unwrap().as_deref(),
            Some("abc")
        );
        assert_eq!(parcel.borrowed_ref().get_data_position(), 8);
    }

    #[test]
    fn string8_nul_byte_extends_aligned_payload() {
        let mut parcel = Parcel::new();
        write_string8(&mut parcel.borrowed(), Some("abcd")).unwrap();
        assert_eq!(parcel.borrowed_ref().get_data_size(), 12);
        unsafe {
            parcel.borrowed_ref().set_data_position(0).unwrap();
        }
        assert_eq!(
            read_string8(parcel.borrowed_ref()).unwrap().as_deref(),
            Some("abcd")
        );
        assert_eq!(parcel.borrowed_ref().get_data_position(), 12);
    }

    #[test]
    fn basic_intent_roundtrip_retains_parcel_fields() {
        let mut value = Intent::with_action("android.intent.action.MAIN");
        value.component = Some(ComponentName::new("example.pkg", "example.pkg.Main"));
        value.add_category("android.intent.category.LAUNCHER");
        value.set_data_uri(Some("content://example/item".to_owned()));
        let original = ParcelledIntent {
            value,
            data_uri_type: 2,
            source_bounds: Some(Rect {
                left: 1,
                top: 2,
                right: 3,
                bottom: 4,
            }),
            extras: Some(Bundle::empty()),
            ..ParcelledIntent::default()
        };
        let mut parcel = Parcel::new();
        parcel.borrowed().write(&Some(original)).unwrap();
        unsafe {
            parcel.borrowed_ref().set_data_position(0).unwrap();
        }
        let decoded = parcel
            .borrowed_ref()
            .read::<Option<ParcelledIntent>>()
            .unwrap()
            .unwrap();
        assert_eq!(
            decoded.value.action.as_deref(),
            Some("android.intent.action.MAIN")
        );
        assert_eq!(
            decoded.value.data_uri.as_deref(),
            Some("content://example/item")
        );
        assert_eq!(decoded.data_uri_type, 2);
        assert_eq!(decoded.source_bounds.unwrap().left, 1);
        assert!(decoded.extras.unwrap().is_empty());
        assert!(decoded.originated_from_parcel);
    }

    #[test]
    fn categories_follow_java_arrayset_value_at_order_on_wire() {
        let mut value = Intent::default();
        value.add_category("B");
        value.add_category("A");
        let mut parcel = Parcel::new();
        parcel
            .borrowed()
            .write(&Some(ParcelledIntent::from(value)))
            .unwrap();
        unsafe {
            parcel.borrowed_ref().set_data_position(0).unwrap();
        }
        let decoded = parcel
            .borrowed_ref()
            .read::<Option<ParcelledIntent>>()
            .unwrap()
            .unwrap();
        assert_eq!(decoded.value.categories.as_slice(), &["A", "B"]);
    }

    #[test]
    fn process_local_extra_is_not_silently_dropped() {
        let value = Intent { client_label: Some(7), ..Intent::default() };
        let mut parcel = Parcel::new();
        assert_eq!(
            parcel.borrowed().write(&Some(ParcelledIntent::from(value))),
            Err(StatusCode::BAD_VALUE)
        );
    }

    #[test]
    fn automatic_zen_rule_extras_survive_parcel_with_explicit_zero_status() {
        let mut value = Intent::with_action("android.app.action.AUTOMATIC_ZEN_RULE_STATUS_CHANGED");
        value.package_name = Some("example.owner".to_owned());
        value.extra_automatic_zen_rule_id = Some("rule-id".to_owned());
        value.extra_automatic_zen_rule_status = Some(0);
        let mut parcel = Parcel::new();
        parcel.borrowed().write(&Some(ParcelledIntent::from(value))).unwrap();
        unsafe { parcel.borrowed_ref().set_data_position(0).unwrap(); }
        let decoded = parcel.borrowed_ref().read::<Option<ParcelledIntent>>()
            .unwrap().unwrap();
        assert_eq!(decoded.value.extra_automatic_zen_rule_id.as_deref(), Some("rule-id"));
        assert_eq!(decoded.value.extra_automatic_zen_rule_status, Some(0));
        assert_eq!(decoded.value.package_name.as_deref(), Some("example.owner"));
    }

    #[test]
    fn chooser_forwards_nested_intent_and_title_without_scalar_unmarshalling() {
        let target = ParcelledIntent::from(Intent::with_action("android.intent.action.SET_WALLPAPER"));
        // Preserve the original CharSequence String16 units, including a surrogate
        // that cannot pass through a Rust scalar String projection.
        let title = [0x0057, 0xd800, 0x0000];
        let chooser = ParcelledIntent::create_chooser(target, Some(&title)).unwrap();
        assert!(chooser.extras.as_ref().unwrap().scalar_entries().is_err());
        let mut parcel = Parcel::new();
        chooser.write_to_parcel(&mut parcel.borrowed()).unwrap();
        let original = parcel.marshal().unwrap();
        unsafe { parcel.borrowed_ref().set_data_position(0).unwrap(); }
        let mut decoded = ParcelledIntent::default();
        decoded.read_from_parcel(parcel.borrowed_ref()).unwrap();
        assert_eq!(decoded.value.action.as_deref(), Some("android.intent.action.CHOOSER"));
        let extras = decoded.extras.as_ref().unwrap();
        let body = match extras.parcelable_body_for_class("android.intent.extra.INTENT",
            "android.content.Intent").unwrap() {
            crate::native_bundle::StorageSessionParcelable::Value(Some(body)) => body,
            _ => panic!("chooser lost its original nested Intent Parcelable"),
        };
        let mut nested = ParcelledIntent::default();
        nested.read_from_parcel(body.borrowed_ref()).unwrap();
        assert_eq!(nested.value.action.as_deref(), Some("android.intent.action.SET_WALLPAPER"));
        assert_eq!(body.borrowed_ref().get_data_position(), body.borrowed_ref().get_data_size());
        let mut forwarded = Parcel::new();
        decoded.write_to_parcel(&mut forwarded.borrowed()).unwrap();
        assert_eq!(forwarded.marshal().unwrap(), original);
    }

    #[test]
    fn forwarding_does_not_ignore_conflicting_projected_typed_extras() {
        let extras = Bundle::from_typed_entries(&[BundleWriteEntry {
            key: "android.intent.extra.TEXT",
            value: BundleWriteValue::String(Some("original")),
        }]).unwrap();
        let mut value = Intent::with_action("example.ACTION");
        value.extra_text = Some("conflict".to_owned());
        let intent = ParcelledIntent { value, extras: Some(extras), ..ParcelledIntent::default() };
        let mut parcel = Parcel::new();
        assert_eq!(intent.write_to_parcel(&mut parcel.borrowed()), Err(StatusCode::BAD_VALUE));
    }
}

impl Intent{
    /// Original dockStateToString over its five declared dock constants.
    pub fn dock_state_to_string(dock:i32)->String{
        match dock{4=>"EXTRA_DOCK_STATE_HE_DESK".to_owned(),3=>"EXTRA_DOCK_STATE_LE_DESK".to_owned(),
            2=>"EXTRA_DOCK_STATE_CAR".to_owned(),1=>"EXTRA_DOCK_STATE_DESK".to_owned(),0=>"EXTRA_DOCK_STATE_UNDOCKED".to_owned(),_=>dock.to_string()}
    }
}
