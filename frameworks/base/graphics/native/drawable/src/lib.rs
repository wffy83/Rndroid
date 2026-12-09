// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! API-34 platform Drawable owner for Native framework consumers.
//!
//! The resource and theme graphs are injected by their existing authority. This crate neither
//! queries Package/Overlay/User state nor creates a Java/JNI compatibility path. Drawable Java
//! state machines are represented as Rust constant state plus per-instance state; Skia remains
//! the narrow pixel, path, codec, nine-patch, and PNG implementation owner.

#![deny(missing_docs)]
#![deny(warnings)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_drawable;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_thread_package_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_application_activity_facet;
#[cfg(not(native_framework_libcore))]
extern crate native_bitmap;
#[cfg(not(native_framework_libcore))]
extern crate native_canvas;
#[cfg(not(native_framework_libcore))]
extern crate native_choreographer;
#[cfg(not(native_framework_libcore))]
extern crate native_color_state_list;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_outline;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_path_effect;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_shader;
#[cfg(not(native_framework_libcore))]
extern crate native_handler_runtime_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_nine_patch;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;
#[cfg(not(native_framework_libcore))]
extern crate native_render_node;
#[cfg(not(native_framework_libcore))]
extern crate native_state_set;
#[cfg(not(native_framework_libcore))]
extern crate native_value_animator;

mod inflate;
mod model;
/// SDK virtual-operation layout for an actual declaring APP Drawable class.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub mod class_abi;
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
mod application_class;
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
mod owner_abi;
#[cfg(native_framework_libcore)]
pub(crate) use owner_abi::new_action_bar_background;
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub mod sdk;
#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
mod render;
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub use owner_abi::{OriginalConstantState,WeakOriginalConstantState};
#[cfg(native_framework_libcore)]
pub(crate) use owner_abi::scrollbar_thumb_geometry;
#[cfg(native_framework_libcore)]
pub(crate) use owner_abi::property_failure;
#[cfg(native_framework_libcore)]
pub use owner_abi::DrawableInstanceHandle;
#[cfg(all(feature = "owner_abi", not(native_framework_libcore)))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub use owner_abi::{new_inset_instance, new_layer_instance};
/// Original DrawableContainer private animation Runnable, shared with Drawable.Callback.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub use owner_abi::container_fade::ContainerAnimationRunnable;

use native_framework_resources::{
    PackageResourcesError, PackageResourcesGeneration, ResourceAssets,
    SystemContextThemeGeneration, SystemResourceAssets,
};
use std::fmt;
use std::sync::Arc;

// GradientDrawable.sWrapNegativeAngleMeasurements is one process-wide field on the
// original Drawable owner. View's one-time compatibility initialization writes it.
static WRAP_NEGATIVE_ANGLE_MEASUREMENTS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);

/// Sets the original GradientDrawable compatibility field from View's target SDK.
/// This platform-only operation neither creates a Drawable nor copies its state.
pub fn set_wrap_negative_angle_measurements(wrap: bool) {
    WRAP_NEGATIVE_ANGLE_MEASUREMENTS.store(wrap, std::sync::atomic::Ordering::Relaxed);
}

fn wrap_negative_angle_measurements() -> bool {
    WRAP_NEGATIVE_ANGLE_MEASUREMENTS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Original Drawable.parseBlendMode XML value mapping, including legacy
/// PorterDuff MULTIPLY -> BlendMode.MODULATE and the caller's nullable default.
/// Values are the existing actual HWUI BlendMode integer representation.
pub fn parse_blend_mode(value: i32, default: Option<i32>) -> Option<i32> {
    match value {
        3 | 5 | 9 => Some(value),
        14 => Some(13),
        15 => Some(14),
        16 => Some(12),
        _ => default,
    }
}

/// Original Resources wrapper used by synchronous complex-color reads. This platform-only
/// projection has no cache or copied Resources/Theme state.
#[cfg(not(native_framework_libcore))]
pub trait DrawableColorResources: fmt::Debug + Send + Sync {
    /// Original Resources DrawableInflater's finite declaring-class lookup.
    /// Only same-LoadedApk/image API results cross this language metadata seam;
    /// it is not a second class loader, type registry, or APP Rust-layout bridge.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn declared_drawable(&self,name:&[u16])
        ->Result<Option<native_application_abi::Reference>,native_handler_runtime::CallbackFailure>{
        let _=name;Ok(None)
    }
    /// Current original DisplayMetrics densityDpi/noncompatDensityDpi. Image
    /// decoding and newDrawable(Resources) read these at their own original points.
    fn density_metrics(&self)->Result<[i32;2],PackageResourcesError>;
    /// TypedArray dimensions using this same ResourcesImpl's DisplayMetrics.
    fn apply_dimension(&self, unit: u32, value: f32) -> Result<f32, PackageResourcesError>;
    /// Loads the exact TypedArray value through this same Resources wrapper's current
    /// ResourcesImpl, including its original cache, recursion check and nullable decode.
    /// The returned unique instance lease transfers once back to the allocating owner.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn load_drawable(&self, value: &native_framework_resources::ResolvedResourceValue,
        density: i32, uptime: u64)
        -> Result<Option<DrawableInstanceHandle>,
            native_handler_runtime::CallbackFailure>;
    /// Original Resources.getDrawableForDensity entry for a resource identifier.
    /// Keeps this lookup distinct from TypedArray's already-selected attribute load.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn load_drawable_resource(&self, id:u32, density:i32, uptime:u64)
        ->Result<Option<DrawableInstanceHandle>,native_handler_runtime::CallbackFailure>;
    /// Original BitmapDrawable getValueForDensity on its same Resources wrapper.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn bitmap_value(&self,id:u32,density:i32)
        ->Result<native_framework_resources::ResolvedResourceValue,native_handler_runtime::CallbackFailure>;
    /// Original openRawResource(id,value) default-density requery, then the same
    /// concrete stream and shared ImageDecoder.decodeBitmap; no Drawable wrapper.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn decode_bitmap(&self,id:u32,density:Option<i32>,padding:Option<&mut [i32;4]>)
        ->Result<Arc<crate::native_bitmap::Bitmap>,native_handler_runtime::CallbackFailure>;
    /// Loads an exact resolved value through the original ResourcesImpl, unthemed.
    fn load_color(&self, value: &native_framework_resources::ResolvedResourceValue)
        -> Result<native_color_state_list_client::ColorStateList, PackageResourcesError>;
}

/// The original Resources owner retained by the Drawable.
#[cfg(native_framework_libcore)]
pub(crate) type DrawableResources = crate::native_system_resources::ParentResources;
/// The original Resources owner retained by the standalone Drawable.
#[cfg(not(native_framework_libcore))]
pub type DrawableResources = Arc<dyn DrawableColorResources>;

/// The original Resources.mClassLoader's finite same-image constructors.
/// Its implementation owns only that LoadedApk's code/provenance, never an
/// Application/Activity root that would cycle back through Resources.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub trait DeclaredDrawableConstructor:Send+Sync{
    /// Constructs the exact selected class or reports that this loader has no
    /// such migrated declaration. Failures retain their original producer.
    fn construct(&self,name:&[u16])
        ->Result<Option<native_application_abi::Reference>,native_handler_runtime::CallbackFailure>;
}

/// Borrowed original Resources.Theme operations used only while applyTheme executes.
/// It is never retained by a Drawable or exposed as an APP layout.
#[cfg(not(native_framework_libcore))]
pub trait DrawableTheme {
    /// Original Theme.getResources assets and current metrics.
    fn resources(&self) -> ResourceAssets;
    /// TypedArray dimensions from the original Theme's parent ResourcesImpl.
    fn apply_dimension(&self, unit: u32, value: f32) -> Result<f32, PackageResourcesError>;
    /// Original Theme.resolveAttributes, in the retained styleable's exact order.
    fn resolve_attributes(&self, values: &[u32], attributes: &[u32])
        -> Result<Vec<native_framework_resources::StyledResourceValue>, PackageResourcesError>;
    /// TypedArray's exact color value through the Theme's ResourcesImpl.
    fn load_color(&self, value: &native_framework_resources::ResolvedResourceValue)
        -> Result<native_color_state_list_client::ColorStateList, PackageResourcesError>;
    /// Original themed TypedArray.getDrawable on this Theme's parent ResourcesImpl.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn load_drawable(&self, value: &native_framework_resources::ResolvedResourceValue,
        density: i32, uptime: u64)
        -> Result<Option<DrawableInstanceHandle>,
            native_handler_runtime::CallbackFailure>;
    /// Theme.getResources().getDisplayMetrics().densityDpi on its actual wrapper/current Impl.
    /// This is distinct from the ResourceAssets selection-generation metrics projection.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn resources_density_dpi(&self)->Result<i32,PackageResourcesError>;
    /// Original BitmapDrawable theme update reads from this Theme's same Resources.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn bitmap_value(&self,id:u32,density:i32)
        ->Result<native_framework_resources::ResolvedResourceValue,native_handler_runtime::CallbackFailure>;
    /// Shared ImageDecoder on the same Resources/stream during a BitmapDrawable theme update.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn decode_bitmap(&self,id:u32,density:Option<i32>,padding:Option<&mut [i32;4]>)
        ->Result<Arc<crate::native_bitmap::Bitmap>,native_handler_runtime::CallbackFailure>;
    /// Original ColorStateList factory newInstance(theme)/obtainForTheme.
    fn obtain_color(&self, color: &native_color_state_list_client::ColorStateList)
        -> Result<native_color_state_list_client::ColorStateList, PackageResourcesError>;
    /// AnimatedVectorDrawable.applyTheme reads t.getResources and this same Theme, then uses
    /// the original ResourcesImpl Animator cache. No target execution occurs during inflate.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    fn load_animator(&self, id: u32, scale: f32)
        -> Result<Option<crate::native_value_animator::animator_inflater::Animator>,
            native_handler_runtime::CallbackFailure>;
}

/// The original Theme borrowed for an applyTheme operation.
#[cfg(native_framework_libcore)]
pub(crate) type DrawableThemeRef<'a> = &'a crate::native_system_resources::Theme;
/// The original Theme borrowed by the standalone Drawable.
#[cfg(not(native_framework_libcore))]
pub type DrawableThemeRef<'a> = &'a dyn DrawableTheme;

#[cfg(native_framework_libcore)]
pub(crate) use owner_abi::{apply_theme_borrowed, borrow_owned_instance, color_instance_for_resources,
    decoded_image_for_resources, inflate_value_for_resources, new_instance_for_resources};
#[cfg(all(feature = "owner_abi", not(native_framework_libcore)))]
pub use owner_abi::{apply_theme_borrowed, color_instance_for_resources,
    decoded_image_for_resources, inflate_value_for_resources, new_instance_for_resources};
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub use owner_abi::{cache_properties_borrowed,
    constant_state_borrowed, set_instance_configurations, borrow_instance, DrawableBorrow, DrawableChild, new_color_instance,
    sdk_reference_for_instance, new_scrollbar_instance, bitmap_instance_for_resources};

pub use model::{
    DrawableCallback, DrawableConstantState, DrawableInstance, DrawableSnapshot, Insets, Rect,
};
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub use model::BackgroundDrawableCallback;
#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
pub use render::RenderedDrawable;

/// Exact caller-authoritative inputs for one resource load.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DrawableLoadRequest {
    /// Drawable resource identifier in the injected package graph.
    pub resource_id: u32,
    /// Density override passed to API-34 resource selection, or zero for the current density.
    pub density_override: u16,
    /// Current Android state-attribute identifiers, such as `state_enabled`.
    pub state: Vec<u32>,
    /// Explicit consumer level; None preserves the drawable constructor's initial level.
    pub level: Option<i32>,
    /// Caller uptime used to initialize animation state without creating an owner thread.
    pub uptime_millis: u64,
}

/// Immutable identity of the Resources and system Context Theme consumed by Graphics.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DrawableGenerationIdentity {
    /// Android package name whose resources are selected.
    pub package_name: String,
    /// Android user whose overlay ordering is captured.
    pub user_id: u32,
    /// Package/overlay authority generation.
    pub package_generation: u64,
    /// Configuration generation shared by resources and theme.
    pub configuration_generation: u64,
    /// System Context theme generation.
    pub theme_generation: u64,
}

/// System resource facts needed by Drawable but owned and resolved by Resources.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DrawablePlatformConfiguration {
    /// Exact generation-bound `android:string/config_icon_mask` value in its 100x100 viewport.
    pub adaptive_icon_mask_path: String,
}

/// Generation-bound platform Drawable authority consumed by the final Resources loader.
#[derive(Clone, Debug)]
pub struct DrawableResourceAuthority {
    resources: ResourceAssets,
    theme: Option<SystemContextThemeGeneration>,
    pub(crate) color_resources: Option<DrawableResources>,
    identity: Option<DrawableGenerationIdentity>,
    pub(crate) platform: Option<DrawablePlatformConfiguration>,
}

impl DrawableResourceAuthority {
    /// Binds Graphics to already-validated package Resources and system Context Theme objects.
    ///
    /// Construction fails closed when either input is stale, their configurations differ, or the
    /// theme is not backed by the framework/system resource identity selected by its owner.
    pub fn new(
        resources: PackageResourcesGeneration,
        theme: SystemContextThemeGeneration,
    ) -> Result<Self, DrawableError> {
        let facts = resources.facts();
        let identity = DrawableGenerationIdentity {
            package_name: facts.package_name().to_owned(),
            user_id: facts.user_id(),
            package_generation: facts.package_generation(),
            configuration_generation: resources.configuration_generation(),
            theme_generation: theme.theme_generation(),
        };
        if !resources.matches(
            identity.user_id,
            &identity.package_name,
            identity.package_generation,
            identity.configuration_generation,
        ) {
            return Err(DrawableError::Stale(
                "package Resources generation is not current at Graphics bind".to_owned(),
            ));
        }
        if !theme.matches(identity.theme_generation, identity.configuration_generation) {
            return Err(DrawableError::Stale(
                "system Context Theme generation does not match Resources".to_owned(),
            ));
        }
        Ok(Self {
            resources: resources.into(),
            theme: Some(theme),
            color_resources: None,
            identity: Some(identity),
            platform: None,
        })
    }

    /// Original unthemed system-resource loading used by Zygote. No Package identity or Theme
    /// is synthesized; resource reads retain the original system AssetManager.
    pub fn for_system_resources(resources: SystemResourceAssets) -> Self {
        Self {
            resources: resources.into(),
            theme: None,
            color_resources: None,
            identity: None,
            platform: None,
        }
    }

    /// Borrows the original Resources wrapper for synchronous color loads in a platform Drawable.
    /// The loader does not capture a Theme or create a second ResourcesImpl/cache.
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn for_platform_resources(resources: ResourceAssets,
        colors: DrawableResources) -> Self {
        Self { resources, theme: None, color_resources: Some(colors), identity: None,
            platform: None }
    }

    /// Binds Resources-owned platform configuration required by adaptive icons.
    ///
    /// Resources must obtain this value from the same current system generation. Graphics has no
    /// resource-name lookup and fails adaptive-icon drawing when this seam was not supplied.
    pub fn with_platform_configuration(
        mut self,
        platform: DrawablePlatformConfiguration,
    ) -> Result<Self, DrawableError> {
        if platform.adaptive_icon_mask_path.is_empty()
            || platform.adaptive_icon_mask_path.as_bytes().contains(&0)
        {
            return Err(DrawableError::Invalid(
                "adaptive icon mask path is empty or contains NUL".to_owned(),
            ));
        }
        self.ensure_current("before platform configuration bind")?;
        self.platform = Some(platform);
        Ok(self)
    }

    /// Returns Package generation identity only for a Package-backed resource source.
    pub fn identity(&self) -> Option<&DrawableGenerationIdentity> {
        self.identity.as_ref()
    }

    /// True only while both injected authority objects still match their original generations.
    pub fn is_current(&self) -> bool {
        self.resources.is_current()
            && self.theme.as_ref().map_or(true, |theme| {
                let identity = self.identity.as_ref().expect("Package theme identity");
                theme.matches(identity.theme_generation, identity.configuration_generation)
            })
    }

    /// Loads one complete standard platform Drawable and returns an independent instance.
    pub fn load(&self, request: DrawableLoadRequest) -> Result<Option<DrawableInstance>, DrawableError> {
        if request.resource_id == 0 {
            return Err(DrawableError::NotFound(
                "drawable resource identifier is zero".to_owned(),
            ));
        }
        self.ensure_current("before drawable resolution")?;
        let mut stack = Vec::new();
        let mut instance = inflate::inflate_live_resource(
            &Arc::new(self.clone()),
            request.resource_id,
            i32::from(request.density_override),
            &mut stack,
            request.uptime_millis,
        )?;
        self.ensure_current("after drawable inflation")?;
        // Drawable.getIntrinsicWidth/Height legitimately return -1, including ColorDrawable.
        // Resource loading never imposes a bitmap-output size requirement on these values.
        if let Some(instance)=instance.as_mut(){
            instance.set_state(request.state)?;
            if let Some(level) = request.level {
                instance.set_level(level)?;
            }
        }
        Ok(instance)
    }

    fn ensure_current(&self, point: &str) -> Result<(), DrawableError> {
        if self.is_current() {
            Ok(())
        } else {
            Err(DrawableError::Stale(format!(
                "drawable authority became stale {point}"
            )))
        }
    }
}

/// Drawable resource, XML, state, codec, rendering, or currentness failure.
#[derive(Debug)]
pub enum DrawableError {
    /// Original XmlPullParserException at its actual inflater failure point.
    Parser(native_handler_runtime::CallbackFailure),
    /// Same original Android failure, including Colour query and parser causes.
    Original(native_handler_runtime::CallbackFailure),
    /// Resource was absent, was not a Drawable, or had an invalid required reference.
    NotFound(String),
    /// Original XML resource failure, including its captured cause and owned lifetime.
    Resource(PackageResourcesError),
    /// Compiled XML or a standard platform Drawable attribute was malformed.
    Inflate(String),
    /// Caller state, bounds, size, time, or output arguments were invalid.
    Invalid(String),
    /// Skia or the owner-specific C++ bridge rejected an image or drawing operation.
    Bridge(String),
    /// Package/configuration/theme generation changed during an operation.
    Stale(String),
}

impl fmt::Display for DrawableError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parser(error) | Self::Original(error) => fmt::Display::fmt(error, formatter),
            Self::NotFound(message) => write!(formatter, "drawable not found: {message}"),
            Self::Resource(error) => fmt::Display::fmt(error, formatter),
            Self::Inflate(message) => write!(formatter, "drawable inflate: {message}"),
            Self::Invalid(message) => write!(formatter, "invalid drawable request: {message}"),
            Self::Bridge(message) => write!(formatter, "drawable graphics bridge: {message}"),
            Self::Stale(message) => write!(formatter, "stale drawable generation: {message}"),
        }
    }
}

impl std::error::Error for DrawableError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Parser(error) | Self::Original(error) => Some(error),
            Self::Resource(error) => Some(error),
            _ => None,
        }
    }
}

impl From<PackageResourcesError> for DrawableError {
    fn from(error: PackageResourcesError) -> Self {
        match error {
            PackageResourcesError::XmlParser(message) => parser_exception(message),
            error => Self::Resource(error),
        }
    }
}

impl From<native_handler_runtime::CallbackFailure> for DrawableError {
    fn from(error: native_handler_runtime::CallbackFailure) -> Self { Self::Original(error) }
}

/// Suppresses this fresh error's diagnostic frames without allocating a Java
/// stack array. The same error/cause remains owned on success and failure.
/// # Safety
/// `error` is the fresh, unpublished Core error just created by this inflater.
/// No borrowed diagnostic view or concurrent field update overlaps this call.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) unsafe fn suppress_native_diagnostic_trace(error: native_throwable_sdk::Throwable)
    -> Result<native_throwable_sdk::Throwable, DrawableError> {
    match native_throwable_print_abi::leaf::set_empty_stack_trace(error.readout()) {
        Ok(()) => Ok(error),
        Err(code) => Err(DrawableError::Original(native_handler_runtime::CallbackFailure::new(
            DiagnosticTraceFailure { code: code as u32, original: error.into_callback_failure() }))),
    }
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
#[derive(Debug)]
struct DiagnosticTraceFailure { code: u32, original: native_handler_runtime::CallbackFailure }
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl fmt::Display for DiagnosticTraceFailure {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(output, "Native error diagnostic projection failed ({})", self.code)
    }
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
impl std::error::Error for DiagnosticTraceFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.original) }
}

pub(crate) fn parser_exception(message: String) -> DrawableError {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    // The class is fixed by the reached XmlPullParserException throw, never by a diagnostic.
    let trace = unsafe { native_stack_trace_capture() };
    let data = unsafe { leaf::native_throwable_leaf_create(
        native_throwable_text_abi::Description::utf8("org.xmlpull.v1.XmlPullParserException",
            Some(&message)), trace) };
    let result = ConstructorResult { reference: ThrowableReference { data,
        retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
        readout: BorrowedException { context: data, operations: LocalExceptionReadout { print_no_args: None,
            describe: Some(leaf::native_throwable_leaf_describe_utf8),
            print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
            unknown_host: false, dead_system: false, thread_death: false,
            runtime_exception: false, java_error: false,
        } } }, failure: std::ptr::null_mut() };
    DrawableError::Parser(unsafe { native_throwable_sdk::constructor_failure(result) })
}

pub(crate) fn vector_theme_failure(error: DrawableError) -> DrawableError {
    let DrawableError::Parser(failure) = error else { return error };
    // Existing Runtime lease protects the SAME parser/readout as RuntimeException(Throwable).
    let original = failure.uncaught().expect("actual parser constructor readout");
    let cause = native_throwable_print_abi::Cause { context: original.error.payload,
        release: original.error.destroy, describe: original.error.describe,
        print_stack: original.print_stack, readout: original.readout };
    DrawableError::Original(native_throwable_sdk::runtime_exception_cause(cause))
}

