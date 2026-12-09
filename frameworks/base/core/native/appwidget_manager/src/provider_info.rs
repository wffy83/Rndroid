// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppWidgetProviderInfo's original fields, including the unconverted dimensions.
//! Package remains the allocating authority of the receiver/ApplicationInfo facts.
#[cfg(native_framework_libcore)]
use crate::native_user_handle;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_intent::Utf16ComponentName;
use crate::native_package_client::ApplicationResources;
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, sync::Arc};

/// Original parsed Bundle metadata value; Resource is not an integer/string coercion.
#[derive(Clone)]
pub enum MetadataValue {
    /// Original String units, with null separately represented by absence of an entry.
    String(Vec<u16>),
    /// Original Boolean value.
    Boolean(bool),
    /// Original Integer value.
    Integer(i32),
    /// Original Float bits.
    Float(u32),
    /// Original resource-id integer stored by manifest parsing.
    Resource(i32),
}

/// Same Package-issued receiver ActivityInfo fields consumed by the Widget path.
/// It retains the full existing ApplicationInfo resource/path carrier; this is not
/// just the component name, and does not certify unrelated ActivityInfo API fields.
#[derive(Clone)]
pub struct ProviderActivityInfo {
    /// Original receiver class/package identity.
    pub component: Utf16ComponentName,
    /// Original ApplicationInfo, including uid, target SDK and resource/library paths.
    pub application_resources: ApplicationResources,
    /// Original ApplicationInfo.flags, including external-storage rejection.
    pub application_flags: i32,
    /// Original component flags.
    pub flags: i32,
    /// Original direct-boot flag, after Package's system scan adjustments.
    pub direct_boot_aware: bool,
    /// Nullable metadata Bundle, distinct from an empty Bundle.
    pub metadata: Option<Vec<(Vec<u16>, MetadataValue)>>,
    /// ActivityInfo.labelRes.
    pub label_resource: i32,
    /// ActivityInfo.nonLocalizedLabel.
    pub nonlocalized_label: Option<Arc<Vec<u16>>>,
    /// ApplicationInfo.labelRes.
    pub application_label_resource: i32,
    /// ApplicationInfo.nonLocalizedLabel.
    pub application_nonlocalized_label: Option<Arc<Vec<u16>>>,
    /// ActivityInfo.icon, before ApplicationInfo fallback.
    pub icon: i32,
    /// ApplicationInfo.icon.
    pub application_icon: i32,
}
impl ProviderActivityInfo {
    /// One move of the actual Package query's ActivityInfo facts. Unknown boxed
    /// metadata kinds are an unpaired transport failure, not a coerced empty Bundle.
    pub fn from_package(info: crate::native_package_client::ReceiverResolveInfo)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        use native_handler_runtime::CallbackFailure;
        let metadata = if info.metadataPresent {
            Some(info.metadata.into_iter().map(|entry| {
                let value = match entry.kind {
                    0 => MetadataValue::String(entry.text.to_utf16_vec()),
                    1 => MetadataValue::Boolean(entry.bits != 0),
                    2 => MetadataValue::Integer(entry.bits as i32),
                    3 => MetadataValue::Float(entry.bits as u32),
                    4 => MetadataValue::Resource(entry.bits as i32),
                    _ => return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported, "Package receiver metadata kind is not paired"))),
                };
                Ok((entry.name.to_utf16_vec(), value))
            }).collect::<Result<Vec<_>, _>>()?)
        } else { None };
        Ok(Self {
            component: Utf16ComponentName::from_utf16(info.packageName.to_utf16_vec(),
                info.className.to_utf16_vec()),
            application_resources: info.applicationResources, application_flags: info.applicationFlags,
            flags: info.flags, direct_boot_aware: info.directBootAware, metadata,
            label_resource: info.labelResourceId,
            nonlocalized_label: info.nonLocalizedLabel.map(|value| Arc::new(value.to_utf16_vec())),
            application_label_resource: info.applicationLabelResourceId,
            application_nonlocalized_label: info.applicationNonLocalizedLabel.map(|value|
                Arc::new(value.to_utf16_vec())),
            icon: info.iconResourceId, application_icon: info.applicationIconResourceId,
        })
    }
    /// Original getIconResource: component icon precedes application icon.
    pub fn icon_resource(&self) -> i32 {
        if self.icon != 0 { self.icon } else { self.application_icon }
    }
    /// Original Bundle.getInt, including its TWO actual type-warning logs and
    /// logging failure. Resource entries are the same boxed Integer as Package.
    pub fn metadata_resource(&self, key: &[u16])
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        use native_bundle_object_client::{ProjectedMetadataIntError, ProjectedMetadataScalar, Text};
        use native_handler_runtime::CallbackFailure;
        let name = String::from_utf16(key).map_err(|error| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, format!("Bundle metadata key UTF-16 transport is not paired: {error}"))))?;
        let value = self.metadata.as_ref().and_then(|entries| entries.iter().find(|(name, _)| name == key))
            .map(|(_, value)| value);
        let string = match value {
            Some(MetadataValue::String(value)) => Some(String::from_utf16(value)
                .map_err(|error| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    format!("Bundle metadata String UTF-16 transport is not paired: {error}"))))?),
            _ => None,
        };
        let (kind, bits) = match value {
            None | Some(MetadataValue::String(_)) => (0, 0),
            Some(MetadataValue::Boolean(value)) => (1, i64::from(*value)),
            Some(MetadataValue::Integer(value)) => (2, i64::from(*value)),
            Some(MetadataValue::Float(value)) => (3, i64::from(*value)),
            Some(MetadataValue::Resource(value)) => (4, i64::from(*value as u32)),
        };
        let scalar = ProjectedMetadataScalar { present: value.is_some(), kind, bits,
            text: string.as_ref().map_or(Text { data: std::ptr::null(), length: 0 }, |value|
                Text { data: value.as_ptr(), length: value.len() }) };
        native_bundle_object_client::projected_metadata_get_int(&name, scalar).map_err(|error| match error {
            ProjectedMetadataIntError::InvalidCarrier(status) => CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, format!("Package receiver metadata carrier is invalid: {status:?}"))),
            ProjectedMetadataIntError::Log(original) => original,
        })
    }
}

/// Original mutable AppWidgetProviderInfo, not a prematurely filtered component array.
/// Default construction initializes these fields to the original Java zero/null values.
#[derive(Clone, Default)]
pub struct AppWidgetProviderInfo {
    /// Original provider field.
    pub provider: Option<Arc<Utf16ComponentName>>,
    /// Original raw dimension before the client-side updateDimensions call.
    pub min_width: i32,
    /// Original raw dimension.
    pub min_height: i32,
    /// Original raw resize dimension.
    pub min_resize_width: i32,
    /// Original raw resize dimension.
    pub min_resize_height: i32,
    /// Original raw maximum resize dimension.
    pub max_resize_width: i32,
    /// Original raw maximum resize dimension.
    pub max_resize_height: i32,
    /// Original target cell count.
    pub target_cell_width: i32,
    /// Original target cell count.
    pub target_cell_height: i32,
    /// Original periodic update interval.
    pub update_period_millis: i32,
    /// Original layout resource.
    pub initial_layout: i32,
    /// Original keyguard layout resource.
    pub initial_keyguard_layout: i32,
    /// Original configuration activity.
    pub configure: Option<Utf16ComponentName>,
    /// Original immutable label; clone keeps the same String identity.
    pub label: Option<Arc<Vec<u16>>>,
    /// Original icon resource.
    pub icon: i32,
    /// Original preview resource.
    pub preview_image: i32,
    /// Original preview layout resource.
    pub preview_layout: i32,
    /// Original auto-advance view identifier.
    pub auto_advance_view_id: i32,
    /// Original resize bitmask.
    pub resize_mode: i32,
    /// Original category bitmask.
    pub widget_category: i32,
    /// Same ActivityInfo allocation, shared by the original clone() as well.
    pub provider_info: Option<Arc<ProviderActivityInfo>>,
    /// Original feature bitmask.
    pub widget_features: i32,
    /// Original description resource.
    pub description_resource: i32,
    /// Original persisted provider inheritance fact.
    pub extended_from_app_widget_provider: bool,
}

/// One actual mutable Framework AppWidgetProviderInfo allocation. A remote
/// result retains this object until its Parcel writes, not an early field copy.
pub struct ProviderInfoAllocation(ReentrantMutex<RefCell<AppWidgetProviderInfo>>,
    native_handler_runtime::ObjectToken);
/// Strong reference to that same original allocation.
pub type ProviderInfo = Arc<ProviderInfoAllocation>;
/// Allocates the original class with its supplied zero/parsed/Parcel fields.
pub fn new_info(fields: AppWidgetProviderInfo) -> ProviderInfo {
    Arc::new(ProviderInfoAllocation::from_fields(fields))
}
impl ProviderInfoAllocation {
    pub(in crate::native_appwidget_manager_client) fn from_fields(fields: AppWidgetProviderInfo) -> Self {
        Self(ReentrantMutex::new(RefCell::new(fields)), native_handler_runtime::ObjectToken::new())
    }
    /// Constructor-issued identity of this SAME original allocation for Message.obj.
    /// Arc aliases retain it; explicit clone/new/CREATOR allocations issue distinct identities.
    pub fn object_token(&self) -> native_handler_runtime::ObjectToken { self.1 }
    /// Short field access. The getter must not call an owner/consumer while
    /// borrowing this cell; a returned reference must own its original lease.
    pub fn read<T>(&self, getter: impl FnOnce(&AppWidgetProviderInfo) -> T) -> T {
        let guard = self.0.lock(); let fields = guard.borrow(); getter(&fields)
    }
    /// Short field assignment, ending before any foreign call or Parcel write.
    pub fn write<T>(&self, setter: impl FnOnce(&mut AppWidgetProviderInfo) -> T) -> T {
        let guard = self.0.lock(); let mut fields = guard.borrow_mut(); setter(&mut fields)
    }
    /// Original cloneIfLocalBinder's separate class allocation. Label and
    /// ActivityInfo references remain shared, ComponentName fields are cloned.
    pub fn clone_original(&self) -> ProviderInfo {
        let mut fields=self.read(Clone::clone);
        // Java clone() clones this ComponentName, unlike ordinary same-field
        // reads. Label and providerInfo retain their original shared objects.
        fields.provider=fields.provider.map(|value|Arc::new(value.clone_object()));
        fields.configure=fields.configure.map(|value|value.clone_object());
        new_info(fields)
    }
    /// Original toString's getProfile-before-provider field evaluation. Use
    /// the same UserHandle/ComponentName API owners, not a Rust Debug DTO.
    pub fn diagnostic_text(&self)->Result<Vec<u16>,native_handler_runtime::CallbackFailure>{
        let receiver=self.read(|fields|fields.provider_info.clone())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let profile=native_user_handle::get_user_id(receiver.application_resources.uid);
        let mut output:Vec<u16>="AppWidgetProviderInfo(".to_utf16_vec();
        let profile=crate::native_user_handle_object::of(profile)?;
        output.extend(profile.to_string_units()?);
        output.push('/' as u16);
        match self.read(|fields|fields.provider.clone()){
            Some(provider)=>output.extend(provider.java_to_string_utf16()),
            None=>output.extend("null".encode_utf16()),
        }
        output.push(')' as u16);Ok(output)
    }
    /// Six original sequential assignments, with each conversion outside the
    /// short borrow. A failed conversion keeps earlier assignments committed.
    pub fn update_dimensions(&self, metrics: &dyn DisplayMetrics)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        macro_rules! dimension {
            ($field:ident) => {{
                let packed = self.read(|fields| fields.$field);
                let pixels = metrics.dimension_pixel_size(packed)?;
                self.write(|fields| fields.$field = pixels);
            }};
        }
        dimension!(min_width); dimension!(min_height);
        dimension!(min_resize_width); dimension!(min_resize_height);
        dimension!(max_resize_width); dimension!(max_resize_height);
        Ok(())
    }
}
/// Original ParceledListSlice's nullable result and nullable element values.
/// The concrete service produces non-null elements; a caller's null is not
/// silently filtered before the original updateDimensions dereference.
pub type ProviderList = Option<Vec<Option<ProviderInfo>>>;

/// The same original mutable DisplayMetrics object captured by this manager.
/// Native Context supplies the real owner view; this is not a metrics snapshot.
pub trait DisplayMetrics: Send + Sync {
    /// Original TypedValue conversion, reading this object's actual fields at this call.
    fn dimension_pixel_size(&self, packed: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure>;
}
impl AppWidgetProviderInfo {
    /// Original sequential field assignments: an error retains already converted fields.
    pub fn update_dimensions(&mut self, metrics: &dyn DisplayMetrics)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.min_width = metrics.dimension_pixel_size(self.min_width)?;
        self.min_height = metrics.dimension_pixel_size(self.min_height)?;
        self.min_resize_width = metrics.dimension_pixel_size(self.min_resize_width)?;
        self.min_resize_height = metrics.dimension_pixel_size(self.min_resize_height)?;
        self.max_resize_width = metrics.dimension_pixel_size(self.max_resize_width)?;
        self.max_resize_height = metrics.dimension_pixel_size(self.max_resize_height)?;
        Ok(())
    }
}
