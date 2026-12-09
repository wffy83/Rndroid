// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Actual Resources reference passed across Framework owner C boundaries; no resource policy.
use super::{package_resources_client as reads, PackageResources, ResourceReadError, TypedArray};
use native_application_abi::{Reference, ReferenceTransfer};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
#[path="resource_text_client.rs"]
mod original_text;
extern "C" {
    fn native_resources_get_assets_sdk(handle: *const c_void,
        output: *mut native_resources_read_abi::AssetManagerReference) -> *mut c_void;
    fn native_resources_get_configuration_sdk(handle: *const c_void,
        output: *mut native_configuration_client::Configuration) -> *mut c_void;
    fn native_resources_get_display_metrics_sdk(handle: *const c_void,
        output: *mut native_display_metrics_object_client::DisplayMetrics) -> *mut c_void;
    fn native_resources_update_configuration_with_null_metrics(handle: *const c_void,
        configuration: *const native_configuration_client::Configuration) -> *mut c_void;
    fn native_resources_flush_layout_cache(handle: *const c_void) -> *mut c_void;
}
/// One original Resources object, not an immutable ResourcesImpl snapshot or a new Context.
#[derive(Clone)]
pub struct Resources(ResourcesSource);

#[derive(Clone)]
enum ResourcesSource {
    /// Original Resources.mSystem, whose shared owner retains its lifetime.
    System,
    /// The same Context/LoadedApk Resources reference.
    Package(PackageResources),
    /// SDK lease of the same returned Resources object, with its original borrowed handle.
    Sdk(ResourcesSdkView),
}
pub use native_resources_read_abi::ResourcesSdkView;

/// Owned Resources or Theme result from the paired APP image. The wire layout
/// is shared; the marker keeps getters from interchanging their outputs.
#[repr(C)]
pub struct ImageResourceResult<T> {
    struct_size: u32,
    present: u32,
    reference: ReferenceTransfer,
    kind: std::marker::PhantomData<fn() -> T>,
}

/// Result of the image's Application or Activity getResources callback.
pub type ImageResourcesResult = ImageResourceResult<ResourcesSdkView>;

/// Result of the image's Activity getTheme callback.
pub type ImageThemeResult = ImageResourceResult<super::Theme>;

impl<T> ImageResourceResult<T> {
    fn from_reference(value: Option<Reference>) -> Self {
        let (present, reference) = match value {
            Some(object) => (1, ReferenceTransfer::from_reference(object)),
            None => (0, ReferenceTransfer::empty()),
        };
        Self {
            struct_size: std::mem::size_of::<Self>() as u32,
            present,
            reference,
            kind: std::marker::PhantomData,
        }
    }

    // Consume the lease on every path. The original callback failure takes precedence.
    unsafe fn take_reference<E>(self, failure: *mut c_void,
        original: impl FnOnce(CallbackFailure) -> E, malformed: impl FnOnce() -> E)
        -> Result<Option<Reference>, E> {
        let empty = self.reference.is_empty();
        let reference = unsafe { self.reference.take() };
        if !failure.is_null() {
            drop(reference);
            return Err(original(unsafe { CallbackFailure::from_owned_handle(failure) }));
        }
        let valid = self.struct_size == std::mem::size_of::<Self>() as u32 && match self.present {
            0 => empty,
            1 => reference.is_some(),
            _ => false,
        };
        if !valid {
            drop(reference);
            return Err(malformed());
        }
        Ok(reference)
    }
}

impl ImageResourcesResult {
    /// Encodes the exact retained Resources returned by the original getter.
    pub fn new(view: Option<ResourcesSdkView>) -> Self {
        Self::from_reference(view.map(ResourcesSdkView::into_reference))
    }

    /// Receives a nullable Resources result and verifies its original issuer.
    ///
    /// # Safety
    /// Run once after the paired callback, keeping its image live through any
    /// partial result release. A nonnull failure transfers one original error.
    pub unsafe fn take<E>(self, failure: *mut c_void,
        original: impl FnOnce(CallbackFailure) -> E,
        malformed: impl FnOnce() -> E, foreign: impl FnOnce() -> E)
        -> Result<Option<Resources>, E> {
        let Some(object) = (unsafe { self.take_reference(failure, original, malformed) })?
            else { return Ok(None) };
        match PackageResources::from_owned_reference(object) {
            Ok(resources) => Ok(Some(Resources::from_package(resources))),
            Err(object) => ResourcesSdkView::from_reference(object)
                .map(|view| Some(Resources::from_sdk_view(view)))
                .map_err(|reference| {
                    drop(reference);
                    foreign()
                }),
        }
    }
}

impl ImageThemeResult {
    /// Encodes the exact retained Theme returned by the original getter.
    pub fn new(view: Option<super::Theme>) -> Self {
        Self::from_reference(view.map(super::Theme::into_reference))
    }

    /// Receives a nullable Theme result and verifies its original issuer.
    ///
    /// # Safety
    /// Run once after the paired callback, keeping its image live through any
    /// partial result release. A nonnull failure transfers one original error.
    pub unsafe fn take<E>(self, failure: *mut c_void,
        original: impl FnOnce(CallbackFailure) -> E,
        malformed: impl FnOnce() -> E, foreign: impl FnOnce() -> E)
        -> Result<Option<super::Theme>, E> {
        let Some(object) = (unsafe { self.take_reference(failure, original, malformed) })?
            else { return Ok(None) };
        super::Theme::from_reference(object).map(Some).map_err(|reference| {
            drop(reference);
            foreign()
        })
    }
}

/// Same AssetInputStream returned by the original Resources API; no SDK cursor or buffer.
pub struct RawResourceStream(native_application_abi::Reference);
impl RawResourceStream{
    /// Borrows this same original stream for FileUtils.copy's synchronous call.
    pub fn as_reference(&self)->&native_application_abi::Reference{&self.0}
    /// Original explicit close, not an SDK destructor that swallows its result.
    pub fn close(&self)->Result<(),native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_resources_input_stream_close(reference:*const native_application_abi::Reference)
            ->*mut std::ffi::c_void;}
        let error=unsafe{native_resources_input_stream_close(&self.0)};
        if error.is_null(){Ok(())}else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(error)})}
    }
}
impl Resources {
    /// The process-shared Resources.getSystem() object.
    pub const fn system() -> Self { Self(ResourcesSource::System) }

    /// The source was directly selected by the system Resources owner.
    pub fn is_direct_system(&self) -> bool { matches!(self.0, ResourcesSource::System) }

    /// Retains the supplied original package Resources.
    pub fn from_package(value: PackageResources) -> Self { Self(ResourcesSource::Package(value)) }

    /// Original openRawResource on this same Resources/ResourcesImpl receiver.
    pub fn open_raw_resource(&self,id:u32)->Result<RawResourceStream,native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_resources_open_raw_resource(handle:*const std::ffi::c_void,id:u32,
            output:*mut native_application_abi::Reference)->*mut std::ffi::c_void;}
        let mut output=std::mem::MaybeUninit::uninit();
        let error=unsafe{native_resources_open_raw_resource(self.borrowed_handle(),id,output.as_mut_ptr())};
        if error.is_null(){Ok(RawResourceStream(unsafe{output.assume_init()}))}
        else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(error)})}
    }
    /// Original same-Resources density/Theme overload. The shared Resources
    /// owner performs inflation and returns its canonical Drawable capability.
    pub fn drawable_for_density(&self, id: u32, density: i32, theme: Option<&super::Theme>)
        -> Result<Option<native_drawable_client::Drawable>, native_handler_runtime::CallbackFailure> {
        extern "C" {
            fn native_resources_get_drawable_for_density_sdk(resources: *const std::ffi::c_void,
                id: u32, density: i32, theme: *const std::ffi::c_void, present: *mut bool,
                output: *mut native_drawable_client::class_abi::DrawableValue) -> *mut std::ffi::c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { native_resources_get_drawable_for_density_sdk(self.borrowed_handle(),
            id, density, theme.map_or(std::ptr::null(), |theme| theme.borrowed_handle()),
            &mut present, output.as_mut_ptr()) };
        if !failure.is_null() {
            return Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) });
        }
        Ok(if present { Some(unsafe { native_drawable_client::Drawable::from_value(output.assume_init()) }) }
            else { None })
    }
    /// Original getDisplayMetrics returns this current Impl's same mutable object. The returned
    /// SDK reference survives setImpl without being retargeted or retaining the old Impl/assets.
    pub fn display_metrics(&self)
        -> Result<native_display_metrics_object_client::DisplayMetrics,
            native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_resources_get_display_metrics_sdk(
            self.borrowed_handle(), output.as_mut_ptr()) };
        if failure.is_null() {
            Ok(unsafe { output.assume_init() })
        } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original inherited Object.equals on the same original Resources allocation.
    pub fn same_object(&self, other: &Self) -> bool {
        extern "C" { fn native_resources_same_object(left: *const c_void, right: *const c_void) -> bool; }
        unsafe { native_resources_same_object(self.borrowed_handle(), other.borrowed_handle()) }
    }
    /// Original openRawResourceFd on this retained Resources receiver.
    pub fn open_raw_resource_fd(&self, id: u32)
        -> Result<super::package_resources_client::AssetFileDescriptor,
            native_handler_runtime::CallbackFailure> {
        reads::open_raw_resource_fd(self.borrowed_handle(), id)
    }
    /// Resources.getAssets returns this current ResourcesImpl's same AssetManager.
    /// The returned capability retains it independently of later Impl replacement.
    pub fn assets(&self) -> Result<AssetManager, native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_resources_get_assets_sdk(self.borrowed_handle(), output.as_mut_ptr()) };
        if failure.is_null() { Ok(unsafe { output.assume_init() }) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// The actual RunInLocale public updateConfiguration(config, null) call.
    /// This retains the same Resources and Configuration, not their private layout.
    pub fn update_configuration_with_null_metrics(&self,
        configuration: Option<&native_configuration_client::Configuration>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let error = unsafe { native_resources_update_configuration_with_null_metrics(
            self.borrowed_handle(), configuration.map_or(std::ptr::null(), |value| value)) };
        if error.is_null() { Ok(()) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) })
        }
    }
    /// Original Resources.updateConfiguration(config, metrics) on this same ResourcesImpl.
    pub fn update_configuration(&self,
        configuration: Option<&native_configuration_client::Configuration>,
        metrics: Option<&native_display_metrics_object_client::DisplayMetrics>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" {
            fn native_resources_update_configuration_with_metrics(handle: *const c_void,
                configuration: *const native_configuration_client::Configuration,
                metrics: *const native_display_metrics_object_client::DisplayMetrics) -> *mut c_void;
        }
        let error = unsafe { native_resources_update_configuration_with_metrics(
            self.borrowed_handle(),
            configuration.map_or(std::ptr::null(), |value| value),
            metrics.map_or(std::ptr::null(), std::ptr::from_ref)) };
        if error.is_null() { Ok(()) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) })
        }
    }
    /// Original Resources.getCompatibilityInfo().supportsScreen().
    pub fn compatibility_supports_screen(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        extern "C" {
            fn native_resources_compatibility_supports_screen(handle: *const c_void,
                output: *mut bool) -> *mut c_void;
        }
        let mut out = true;
        let error = unsafe { native_resources_compatibility_supports_screen(self.borrowed_handle(), &mut out) };
        if error.is_null() { Ok(out) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) })
        }
    }
    /// Resources.getConfiguration on the same current ResourcesImpl. The returned
    /// SDK reference retains that exact mutable object, not a fields snapshot.
    pub fn configuration(&self)
        -> Result<native_configuration_client::Configuration, native_handler_runtime::CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let error = unsafe { native_resources_get_configuration_sdk(self.borrowed_handle(), output.as_mut_ptr()) };
        if error.is_null() { Ok(unsafe { output.assume_init() }) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) }) }
    }
    /// Resources.getText on the same retained current-Impl receiver, without formatting.
    /// The selected plain CharSequence is returned as UTF-16; the pre-existing pool's
    /// styled-span and non-UTF8 value limitations are not treated as completed here.
    pub fn text(&self, id: u32) -> Result<Vec<u16>, ResourceReadError> {
        reads::read_text(self.borrowed_handle(), id)
    }

    /// Resources.getColor with the same real nullable Theme, not a null-theme substitute.
    pub fn color_with_theme(&self, id: u32, theme: Option<&super::Theme>)
        -> Result<u32, ResourceReadError> {
        reads::read_color_with_theme(self.borrowed_handle(), id, theme)
    }
    /// Resources.getResourceName on this receiver, preserving original NotFound/readout.
    pub fn resource_name(&self, id: u32) -> Result<String, ResourceReadError> {
        reads::read_resource_name(self.borrowed_handle(), id)
    }
    /// Resources.getResourceEntryName keeps the actual unformatted name value.
    pub fn entry_name(&self, id: u32) -> Result<Vec<u16>, ResourceReadError> {
        reads::read_entry_name(self.borrowed_handle(), id)
    }
    /// Resources.getFraction on the same System/Package/SDK receiver and bases.
    pub fn fraction(&self, id: u32, base: i32, parent_base: i32) -> Result<f32, ResourceReadError> {
        reads::read_fraction(self.borrowed_handle(), id, base, parent_base)
    }
    /// Original static Resources.getAttributeSetSourceResId for the actual XmlBlock.Parser.
    /// A null AttributeSet or the same closed parser has the original ID_NULL value.
    pub fn attribute_set_source_res_id(parser: Option<&super::XmlResourceParser>) -> u32 {
        parser.map_or(0, super::XmlResourceParser::source_resource_id)
    }
    /// Resources.newTheme on this exact retained receiver, initially empty. System
    /// and Package use the same existing constructor with their original API handle;
    /// an SDK view keeps that handle live without recreating Resources.
    pub fn new_theme(&self) -> Result<super::Theme, native_handler_runtime::CallbackFailure> {
        unsafe { super::Theme::new(self.borrowed_handle()) }
    }

    /// Constructs the return view at the original Framework SDK getter. Only that platform
    /// call site provides Resources.getSystem's actual owner lease; this client never links
    /// a second SYSTEM owner into an APP. Re-exporting an SDK object retains its same source.
    pub fn sdk_view(&self, system: impl FnOnce() -> Result<ResourcesSdkView, ResourceReadError>)
        -> Result<ResourcesSdkView, ResourceReadError> {
        match &self.0 {
            ResourcesSource::System => system(),
            ResourcesSource::Package(value) => Ok(value.sdk_view()),
            ResourcesSource::Sdk(value) => Ok(value.clone()),
        }
    }

    /// Adopts the retained Resources returned by a getter or callback.
    pub fn from_sdk_view(view: ResourcesSdkView) -> Self { Self(ResourcesSource::Sdk(view)) }

    /// Forwards the original SDK-issued result through an existing image callback.
    pub fn into_sdk_view(self) -> Option<ResourcesSdkView> {
        match self.0 {
            ResourcesSource::Sdk(view) => Some(view),
            _ => None,
        }
    }

    /// Original Resources.getLayout, returning the same XmlBlock.Parser object and cursor.
    pub fn layout(&self, id: u32) -> Result<super::XmlResourceParser, ResourceReadError> {
        super::XmlResourceParser::layout(self.borrowed_handle(), id)
    }

    /// Resources.getXml on the same receiver, preserving its original NotFound/cause.
    /// An SDK view borrows its actual System/Package handle while its object stays live.
    pub fn xml(&self, id: u32) -> Result<super::XmlResourceParser, ResourceReadError> {
        match &self.0 {
            ResourcesSource::System => super::XmlResourceParser::system_classified(id),
            ResourcesSource::Package(value) => value.xml_classified(id),
            ResourcesSource::Sdk(value) if value.as_handle().is_null() =>
                super::XmlResourceParser::system_classified(id),
            ResourcesSource::Sdk(value) => reads::read_xml(value.as_handle(), id),
        }
    }

    /// Resources.getAnimation on this exact Resources object, retaining the producer's
    /// original Throwable rather than deriving a class from its diagnostic.
    pub fn animation(&self, id: u32) -> Result<super::XmlResourceParser, ResourceReadError> {
        match &self.0 {
            ResourcesSource::System => super::XmlResourceParser::system_animation_classified(id),
            ResourcesSource::Package(value) => value.animation_classified(id),
            ResourcesSource::Sdk(value) => if value.as_handle().is_null() {
                super::XmlResourceParser::system_animation_classified(id)
            } else { reads::read_animation(value.as_handle(), id) },
        }
    }

    /// Resources.obtainAttributes on this receiver and the same live XML parser;
    /// a null Theme is not replaced by a newly created Theme.
    pub fn obtain_attributes(&self, parser: &mut super::XmlResourceParser,
        attributes: &[u32]) -> Result<super::UnthemedTypedArray, native_handler_runtime::CallbackFailure> {
        super::resource_unthemed_client::obtain_classified(self.borrowed_handle(), parser, attributes)
    }

    /// Original Resources.obtainAttributes accepts the nullable AttributeSet
    /// returned by Xml.asAttributeSet. The same producer handles its current
    /// cursor, including a just-opened parser, and the null-parser exception.
    pub fn obtain_attributes_nullable(&self, parser: Option<&mut super::XmlResourceParser>,
        attributes: &[u32]) -> Result<super::UnthemedTypedArray, native_handler_runtime::CallbackFailure> {
        super::resource_unthemed_client::obtain_nullable(self.borrowed_handle(), parser, attributes)
    }

    /// ResourcesImpl.flushLayoutCache on this exact retained Resources/XmlBlock owner.
    pub fn flush_layout_cache(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { native_resources_flush_layout_cache(self.borrowed_handle()) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Borrowed only while this reference is live. Null denotes the original system Resources.
    pub fn borrowed_handle(&self) -> *const c_void { match &self.0 {
        ResourcesSource::System => std::ptr::null(), ResourcesSource::Package(value) => value.borrowed_handle(),
        ResourcesSource::Sdk(value) => value.as_handle() } }
    /// Original Resources.getBoolean.
    pub fn boolean(&self, id: u32) -> Result<bool, ResourceReadError> { reads::read_boolean(self.borrowed_handle(), id) }
    /// Original Resources.getInteger on this same reference, with no numeric coercion.
    pub fn integer(&self, id: u32) -> Result<i32, ResourceReadError> { reads::read_integer(self.borrowed_handle(), id) }
    /// Original Resources.getIntArray; keeps signed entries and resource/type failures.
    pub fn int_array(&self, id: u32) -> Result<Vec<i32>, ResourceReadError> { reads::read_int_array(self.borrowed_handle(), id) }
    /// Original Resources.getFloat (TYPE_FLOAT only), not TypedArray.getFloat.
    pub fn float(&self, id: u32) -> Result<f32, ResourceReadError> { reads::read_float(self.borrowed_handle(), id) }
    /// Original Resources.getString.
    pub fn string(&self, id: u32) -> Result<String, ResourceReadError> { reads::read_string(self.borrowed_handle(), id) }
    /// Original nullable-entry Resources.getStringArray.
    pub fn string_array(&self, id: u32) -> Result<Vec<Option<String>>, String> {
        reads::read_string_array(self.borrowed_handle(), id).map_err(|error| error.to_string())
    }
    /// Ordered nullable string array with original NotFound versus other failure classification.
    pub fn string_array_classified(&self, id: u32) -> Result<Vec<Option<String>>, ResourceReadError> {
        reads::read_string_array(self.borrowed_handle(), id)
    }
    /// Resources.getIdentifier on this same Resources owner. A missing name returns zero;
    /// existing bridge failures remain unclassified, not Resources.NotFoundException.
    pub fn named_identifier(&self, name: &str, kind: &str, package: &str)
        -> Result<u32, ResourceReadError> {
        reads::named_identifier(self.borrowed_handle(), name, kind, package)
    }
    /// Original Resources.getDimensionPixelSize, using its current impl metrics.
    pub fn dimension(&self, id: u32) -> Result<i32, ResourceReadError> { reads::read_dimension_pixel_size(self.borrowed_handle(), id) }
    /// Original getDimensionPixelOffset truncates the same current metrics value.
    pub fn dimension_offset(&self,id:u32)->Result<i32,ResourceReadError>{reads::read_dimension_pixel_offset(self.borrowed_handle(),id)}
    /// Original unrounded Resources.getDimension using this same ResourcesImpl's metrics.
    pub fn dimension_float(&self, id: u32) -> Result<f32, ResourceReadError> { reads::read_dimension_float(self.borrowed_handle(), id) }
    /// Original Resources.getDisplayMetrics().density on this exact retained ResourcesImpl.
    pub fn density(&self) -> Result<f32, ResourceReadError> { reads::read_density(self.borrowed_handle()) }
    /// Original Resources.getValue on this retained reference. This consumer observes the
    /// resolved TypedValue type and raw data, not a density-scaled dimension projection.
    pub fn raw_value(&self, id: u32, resolve_refs: bool) -> Result<(u8, u32), ResourceReadError> {
        reads::read_raw_value(self.borrowed_handle(), id, resolve_refs)
    }
    /// Original Resources.obtainTypedArray.
    pub fn typed_array(&self, id: u32) -> Result<TypedArray, ResourceReadError> { unsafe { TypedArray::obtain(self.borrowed_handle(), id) } }
}

pub use native_resources_read_abi::AssetManagerReference as AssetManager;
