// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ResourcesImpl.loadDrawable caches/selection; Graphics owns all Drawable instances.
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
use super::{ensure_system, SystemResources};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(target_os = "android")]
use crate::native_graphics_drawable::{
    OriginalConstantState as DrawableFactory, WeakOriginalConstantState as WeakDrawableFactory,
};
#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[cfg(not(target_os = "android"))]
use native_drawable_factory_client::{DrawableFactory, WeakDrawableFactory};
use native_framework_resources::themed_resource_cache::need_new_resources;
use native_framework_resources::{
    ResolvedResourceValue,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CString};
use std::sync::{atomic::Ordering, Mutex};

// Original static preload factories, distinct from complex colors. Written only by prefork
// preload, immutable afterwards; these are not per-consumer or Graphics-local caches.
static PRELOADED_COLORS: Mutex<BTreeMap<i64, DrawableFactory>> = Mutex::new(BTreeMap::new());
static PRELOADED: [Mutex<BTreeMap<i64, DrawableFactory>>; 2] =
    [Mutex::new(BTreeMap::new()), Mutex::new(BTreeMap::new())];

thread_local! {
    // Only the single system ResourcesImpl is served by this module. Package ResourcesImpls
    // must have their own original per-instance thread-local stacks, not share this one.
    static LOOKUP_STACK: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    // Original per-ResourcesImpl LookupStack, with identity protected by this load's lease.
    #[cfg(target_os = "android")]
    static PLATFORM_LOOKUP_STACK: RefCell<Vec<(usize, u32)>> = const { RefCell::new(Vec::new()) };
}

extern "C" {
    fn atrace_get_enabled_tags() -> u64;
    fn atrace_begin_body(name: *const c_char);
    fn atrace_end_body();
}

pub(super) struct ResourceTrace;
#[cfg(target_os = "android")]
pub(super) fn animator_cache_invalid(
    state: &std::sync::Weak<crate::native_value_animator::animator_inflater::AnimatorConstantState>, changes: u32) -> bool {
    state.upgrade().map_or(true, |state| need_new_resources(changes, state.changing_configurations()))
}
#[cfg(target_os = "android")]
pub(super) fn state_list_animator_cache_invalid(
    state: &std::sync::Weak<crate::native_value_animator::state_list_animator::StateListAnimatorConstantState>,
    changes: u32) -> bool {
    state.upgrade().map_or(true, |state| need_new_resources(changes, state.changing_configurations()))
}
impl ResourceTrace {
    pub(super) fn begin(file: &str) -> Result<Self, String> {
        let file = CString::new(file).map_err(|_| "resource path contains NUL".to_owned())?;
        // SAFETY: Original libcutils tracing state; filename is borrowed synchronously.
        unsafe {
            if atrace_get_enabled_tags() & (1 << 13) != 0 {
                atrace_begin_body(file.as_ptr());
            }
        }
        Ok(Self)
    }
}
impl Drop for ResourceTrace {
    fn drop(&mut self) {
        // SAFETY: Original traceEnd checks the current tag state separately from traceBegin.
        unsafe {
            if atrace_get_enabled_tags() & (1 << 13) != 0 {
                atrace_end_body();
            }
        }
    }
}

struct Lookup { platform: bool }
impl Lookup {
    #[cfg(not(target_os = "android"))]
    fn push(id: u32) -> Result<Self, String> {
        LOOKUP_STACK.with(|stack| {
            let mut stack = stack.borrow_mut();
            if stack.contains(&id) {
                return Err("Recursive reference in drawable".to_owned());
            }
            stack.push(id);
            Ok(Self { platform: false })
        })
    }
    #[cfg(target_os = "android")]
    fn push_for(implementation: usize, id: u32) -> Result<Self, String> {
        PLATFORM_LOOKUP_STACK.with(|stack| {
            let mut stack = stack.borrow_mut();
            if stack.contains(&(implementation, id)) {
                return Err("Recursive reference in drawable".to_owned());
            }
            stack.push((implementation, id));
            Ok(Self { platform: true })
        })
    }
}

#[cfg(target_os = "android")]
mod platform {
    use super::*;
    use super::super::{package_resources::{self, PackageImpl}, resource_theme::{ParentResources, Theme}};
    use native_color_state_list_client::ColorStateList;
    use native_framework_resources::{PackageResourcesError, ResourceAssets};
    use native_resources_read_abi::ResourceReadError;
    use crate::native_graphics_drawable::{DrawableError, DrawableResources};
    use std::sync::Arc;
    #[cfg(not(native_framework_libcore))]
    use crate::native_graphics_drawable::DrawableColorResources;

    // Original Resources wrapper, not a second implementation/cache. Nested color calls read
    // its current mResourcesImpl, while this load keeps its own already-read implementation.
    use ParentResources as Resources;
    impl std::fmt::Debug for Resources {
        fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            output.write_str(match self { Self::System(_) => "Resources.mSystem", Self::Package(_) => "Resources" })
        }
    }
    impl Resources {
        fn drawable_resources(&self) -> DrawableResources {
            #[cfg(native_framework_libcore)]
            {
                self.clone()
            }
            #[cfg(not(native_framework_libcore))]
            {
                Arc::new(self.clone())
            }
        }
        fn dimension(&self, unit: u32, value: f32) -> Result<f32, PackageResourcesError> {
            let (metrics, font_scale) = match self {
                Self::System(value) => {
                    let access = value.access.lock().unwrap();
                    (access.metrics.snapshot(), access.runtime.snapshot().font_scale)
                }
                Self::Package(value) => {
                    let implementation = value.color_implementation();
                    let access = implementation.access.lock().unwrap();
                    (access.configuration.metrics.snapshot(), access.configuration.runtime.snapshot().font_scale)
                }
            };
            if unit == 2 && font_scale != 1.0 {
                return Err(PackageResourcesError::Bridge(
                    "ResourcesImpl non-default SP FontScaleConverter is not implemented".to_owned()));
            }
            Ok(match unit {
                0 => value,
                1 => value * metrics.density,
                2 => value * metrics.scaled_density,
                3 => value * metrics.xdpi * (1.0_f32 / 72.0),
                4 => value * metrics.xdpi,
                5 => value * metrics.xdpi * (1.0_f32 / 25.4),
                _ => 0.0,
            })
        }
    }
    // The standalone owner and the resident Framework share the Resources methods.
    macro_rules! drawable_resource_operations {
        ($vis:vis) => {
            $vis fn declared_drawable(&self,name:&[u16])->Result<Option<native_application_abi::Reference>,
                native_handler_runtime::CallbackFailure>{
                let loader=match self{Self::System(_)=>None,
                    Self::Package(resources)=>resources.declared_drawable_constructor.read().unwrap().clone()};
                match loader{Some(loader)=>loader.construct(name),None=>Ok(None)}
            }
            $vis fn density_metrics(&self)->Result<[i32;2],PackageResourcesError> {
                let metrics=match self {
                    Self::System(resources)=>resources.access.lock().unwrap().metrics.snapshot(),
                    Self::Package(resources)=>resources.color_implementation().access.lock().unwrap()
                        .configuration.metrics.snapshot(),
                };
                Ok([metrics.density_dpi,metrics.noncompat.2])
            }
            $vis fn apply_dimension(&self, unit: u32, value: f32) -> Result<f32, PackageResourcesError> {
                self.dimension(unit, value)
            }
            $vis fn load_drawable(&self, value: &ResolvedResourceValue, density: i32, uptime: u64)
                -> Result<Option<DrawableInstanceHandle>, native_handler_runtime::CallbackFailure> {
                // The original loadDrawableForCookie inflates XML with null Theme; the
                // enclosing ResourcesImpl applies its actual Theme after that load returns.
                load_typed_value_at(self, value, None, density, uptime)
                    .map_err(ResourceReadError::into_callback_failure)
            }
            $vis fn load_drawable_resource(&self,id:u32,density:i32,uptime:u64)
                ->Result<Option<DrawableInstanceHandle>,native_handler_runtime::CallbackFailure>{
                load_resource_at(self,id,density,None,uptime).map_err(ResourceReadError::into_callback_failure)
            }
            $vis fn bitmap_value(&self,id:u32,density:i32)
                ->Result<ResolvedResourceValue,native_handler_runtime::CallbackFailure>{
                self.assets().resolve_resource(id,density as u16,true)
                    .map_err(|error|resource_failure(error).into_callback_failure())
            }
            $vis fn decode_bitmap(&self,id:u32,density:Option<i32>,padding:Option<&mut [i32;4]>)
                ->Result<Arc<crate::native_bitmap::Bitmap>,native_handler_runtime::CallbackFailure>{
                bitmap_stream(self,id,density,padding)
            }
            $vis fn load_color(&self, value: &ResolvedResourceValue) -> Result<ColorStateList, PackageResourcesError> {
                match self {
                    Self::System(resources) => super::super::complex_color_resources::load_system(resources, value, None),
                    Self::Package(resources) => super::super::complex_color_resources::load_color_state_list(
                        &ParentResources::Package(resources.clone()), value, None),
                }
            }
        };
    }

    #[cfg(native_framework_libcore)]
    impl Resources {
        drawable_resource_operations!(pub(crate));
    }

    #[cfg(not(native_framework_libcore))]
    impl crate::native_graphics_drawable::DrawableColorResources for Resources {
        drawable_resource_operations!();
    }

    macro_rules! drawable_theme_operations {
        ($vis:vis) => {
            $vis fn resources_density_dpi(&self)->Result<i32,PackageResourcesError>{
                Ok(self.parent().density_metrics()?[0])
            }
            $vis fn resources(&self) -> ResourceAssets {
                self.parent().assets()
            }
            $vis fn apply_dimension(&self, unit: u32, value: f32) -> Result<f32, PackageResourcesError> {
                self.parent().dimension(unit, value)
            }
            $vis fn bitmap_value(&self,id:u32,density:i32)
                ->Result<ResolvedResourceValue,native_handler_runtime::CallbackFailure>{
                self.parent().bitmap_value(id,density)
            }
            $vis fn decode_bitmap(&self,id:u32,density:Option<i32>,padding:Option<&mut [i32;4]>)
                ->Result<Arc<crate::native_bitmap::Bitmap>,native_handler_runtime::CallbackFailure>{
                bitmap_stream(self.parent(),id,density,padding)
            }
            $vis fn load_color(&self, value: &ResolvedResourceValue) -> Result<ColorStateList, PackageResourcesError> {
                super::super::complex_color_resources::load_color_state_list(self.parent(), value, Some(self))
            }
            $vis fn load_drawable(&self, value: &ResolvedResourceValue, density: i32, uptime: u64)
                -> Result<Option<DrawableInstanceHandle>, native_handler_runtime::CallbackFailure> {
                load_typed_value_at(self.parent(), value, Some(self), density, uptime)
                    .map_err(ResourceReadError::into_callback_failure)
            }
            $vis fn obtain_color(&self, color: &ColorStateList) -> Result<ColorStateList, PackageResourcesError> {
                super::super::complex_color_resources::factory_instance(color.clone(), Some(self))
            }
            $vis fn load_animator(&self, id: u32, scale: f32)
                -> Result<Option<crate::native_value_animator::animator_inflater::Animator>,
                    native_handler_runtime::CallbackFailure> {
                crate::native_value_animator::animator_inflater::load_animator(&AnimatorAccess {
                    resources: self.parent().clone(), theme: Some(self), state_list_cache: None }, id, scale)
            }
        };
    }

    #[cfg(native_framework_libcore)]
    impl Theme {
        drawable_theme_operations!(pub(crate));
    }

    #[cfg(not(native_framework_libcore))]
    impl crate::native_graphics_drawable::DrawableTheme for Theme {
        drawable_theme_operations!();
        fn resolve_attributes(&self, values: &[u32], attributes: &[u32])
            -> Result<Vec<native_framework_resources::StyledResourceValue>, PackageResourcesError> {
            Theme::resolve_attributes(self, values, attributes)
        }
    }

    struct AnimatorAccess<'a> {
        resources: Resources,
        theme: Option<&'a Theme>,
        state_list_cache: Option<&'a Arc<crate::native_value_animator::animator_inflater::StateListAnimatorCache>>,
    }
    impl crate::native_value_animator::animator_inflater::AnimatorResourceAccess for AnimatorAccess<'_> {
        fn animator_cache(&self) -> Arc<crate::native_value_animator::animator_inflater::AnimatorCache> {
            match &self.resources {
                Resources::System(value) => value.animator_cache.clone(),
                Resources::Package(value) => value.color_implementation().animator_cache.clone(),
            }
        }
        fn theme_key(&self) -> Option<Vec<(u32, bool)>> { self.theme.map(Theme::key) }
        fn resources(&self) -> native_system_resources_client::Resources {
            match &self.resources {
                Resources::System(_) => native_system_resources_client::Resources::system(),
                Resources::Package(value) =>
                    native_system_resources_client::Resources::from_package(
                        value.clone().into_sdk_resources()),
            }
        }
        fn theme(&self) -> Option<native_system_resources_client::Theme> {
            self.theme.map(Theme::sdk_reference)
        }
        fn changing_configurations(&self, id: u32) -> Result<u32, native_handler_runtime::CallbackFailure> {
            self.resources.assets().resolve_resource(id, 0, true)
                .map(|value| native_activity_info_config::from_native(value.changing_configurations()))
                .map_err(|error| {
                    let mut error = resource_failure(error);
                    match error.original.take() {
                        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
                            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
                        None => native_handler_runtime::CallbackFailure::new(error),
                    }
                })
        }
    }

    impl crate::native_value_animator::animator_inflater::StateListAnimatorResourceAccess for AnimatorAccess<'_> {
        fn state_list_animator_cache(&self)
            -> Arc<crate::native_value_animator::animator_inflater::StateListAnimatorCache> {
            self.state_list_cache.expect("SLA load retains its original ResourcesImpl cache").clone()
        }
        fn state_list_attributes(&self, parser: &native_system_resources_client::XmlResourceParser)
            -> Result<Vec<native_framework_resources::CompiledXmlAttribute>, native_handler_runtime::CallbackFailure> {
            let view = parser.sdk_view()?;
            // The owned SDK view retains this exact serialized Cursor; the
            // returned metadata owns its values and no cursor borrow escapes.
            unsafe { super::super::resource_xml::attribute_metadata(view.as_handle()) }
        }
    }

    /// Same original Resources and the cache evaluated before Context.getTheme.
    /// This load-local adapter owns no ResourcesImpl or animation state of its own.
    pub struct StateListAnimatorResources {
        resources: Resources,
        cache: Arc<crate::native_value_animator::animator_inflater::StateListAnimatorCache>,
    }
    impl StateListAnimatorResources {
        pub(super) unsafe fn from_reference(resources: *const c_void)
            -> Result<Self, native_handler_runtime::CallbackFailure> {
            let resources = if resources.is_null() { Resources::System(ensure_system()?) }
                else { Resources::Package(package_resources::resource_reference(resources)) };
            let cache = match &resources {
                Resources::System(value) => value.state_list_animator_cache.clone(),
                Resources::Package(value) => value.color_implementation().state_list_animator_cache.clone(),
            };
            Ok(Self { resources, cache })
        }
        /// Original AnimatorInflater load using this already-evaluated cache,
        /// the actual current Theme key and this same Resources wrapper.
        /// # Safety
        /// theme is null or the retained original Theme result. Preserve its
        /// actual owner and this load through parsing, close and failure RETURN.
        pub unsafe fn load_state_list_animator(&self, theme: *const c_void, id: u32)
            -> Result<Option<Arc<crate::native_value_animator::state_list_animator::StateListAnimator>>,
                native_handler_runtime::CallbackFailure> {
            crate::native_value_animator::animator_inflater::load_state_list_animator(&AnimatorAccess {
                resources: self.resources.clone(), theme: theme.cast::<Theme>().as_ref(),
                state_list_cache: Some(&self.cache),
            }, id)
        }
    }

    fn bitmap_stream(wrapper:&Resources,id:u32,density:Option<i32>,padding:Option<&mut [i32;4]>)
        ->Result<Arc<crate::native_bitmap::Bitmap>,native_handler_runtime::CallbackFailure>{
        let (input, value) = super::super::asset_input_stream::open_with_value(wrapper.assets(), id)?;
        // NinePatchDrawable uses the density of the opened resource. BitmapDrawable
        // supplies its already-adjusted density from getValueForDensity.
        let density = density.unwrap_or_else(|| match value.density() {
            0 => 160,
            0xffff => 0,
            density => i32::from(density),
        });
        let input = Arc::new(input);
        // The drawable owns this InputStream. The decoder
        // borrows the SAME concrete Asset and closes only its codec/CloseGuard.
        let source=crate::native_image_decoder::AssetInputStreamSource::for_bitmap(input.clone(),
            wrapper.drawable_resources(),wrapper.assets(),density);
        let result=crate::native_image_decoder::decode_asset_bitmap(source,padding);
        input.close();
        result
    }

    enum Implementation<'a> { System(&'a SystemResources), Package(&'a PackageImpl) }
    impl Implementation<'_> {
        fn assets(&self)->native_framework_resources::ResourceAssets {
            match self {Self::System(resources)=>resources.assets.clone().into(),
                Self::Package(resources)=>resources.assets()}
        }
        fn cache(&self, color: bool) -> &native_framework_resources::themed_resource_cache::ThemedResourceCache<
            Vec<(u32, bool)>, WeakDrawableFactory> {
            match self { Self::System(value) => if color { &value.color_drawable_cache } else { &value.drawable_cache },
                Self::Package(value) => if color { &value.color_drawable_cache } else { &value.drawable_cache } }
        }
        fn preloading(&self) -> bool {
            match self { Self::System(value) => value.preloading.load(Ordering::Relaxed), Self::Package(_) => false }
        }
        fn layout(&self) -> usize {
            let layout = match self { Self::System(value) => value.access.lock().unwrap().runtime.snapshot().screen_layout,
                Self::Package(value) => value.configuration().screen_layout };
            usize::from(layout & 0xc0 == 0x80)
        }
        fn identity(&self) -> usize {
            match self { Self::System(value) => (*value as *const SystemResources) as usize,
                Self::Package(value) => (*value as *const PackageImpl) as usize }
        }
        fn density_dpi(&self) -> i32 {
            match self {
                Self::System(resources) => resources.access.lock().unwrap().metrics.snapshot().density_dpi,
                Self::Package(resources) => resources.access.lock().unwrap()
                    .configuration.metrics.snapshot().density_dpi,
            }
        }
        fn load(&self, wrapper: &Resources, value: &ResolvedResourceValue, theme: Option<&Theme>,
            density: i32, uptime: u64) -> Result<Option<DrawableInstanceHandle>, ResourceReadError> {
            // Original useCache is decided before adjusting the temporary TypedValue density.
            // The immutable asset selection is retained; this signed scalar is the temporary
            // TypedValue field used only by this ResourcesImpl load and its image decoder.
            let use_cache = density == 0 || i32::from(value.density()) == self.density_dpi();
            let mut value_density = i32::from(value.density());
            if density > 0 && value_density > 0 && value_density != 0xffff {
                value_density = if value_density == density { self.density_dpi() }
                    else { value_density.wrapping_mul(self.density_dpi()) / density };
            }
            let result = (|| {
                let color = (0x1c..=0x1f).contains(&value.data_type());
                let cache = self.cache(color);
                let key = if color { i64::from(value.data() as i32) } else { value.cache_key() };
                let changes = native_activity_info_config::from_native(value.changing_configurations());
                let generation = cache.generation();
                if !self.preloading() && use_cache {
                    let theme_key = theme.map(Theme::key);
                    if let Some(factory) = cache.get(key, theme_key.as_ref(), WeakDrawableFactory::upgrade) {
                        let mut instance = new_instance(wrapper, &factory, uptime)?;
                        // ConstantState.newDrawable(Resources,Theme) applies without mutate.
                        apply(&instance, theme, false)?;
                        crate::native_graphics_drawable::set_instance_configurations(&mut instance, changes);
                        return Ok(Some(instance));
                    }
                }
                let factory = if color { &PRELOADED_COLORS } else { &PRELOADED[self.layout()] }
                    .lock().unwrap().get(&key).cloned();
                let instance = match factory {
                    Some(factory) => Some(new_instance(wrapper, &factory, uptime)?),
                    None if color => Some(inflate(wrapper, value, density, uptime)?),
                    None => self.load_cookie(wrapper, value, density, value_density, uptime)?,
                };
                let Some(mut instance)=instance else{return Ok(None);};
                let (container, uses_theme) = crate::native_graphics_drawable::cache_properties_borrowed(&instance).map_err(LoadFailure::Graphics)?;
                if uses_theme { apply(&instance, theme, true)?; }
                crate::native_graphics_drawable::set_instance_configurations(&mut instance, changes);
                if use_cache {
                    if let Some(factory) = constant_state(&instance)? {
                        if self.preloading() {
                            if let Self::System(resources) = self {
                                let configurations = factory.changing_configurations();
                                if resources.verify_preload_config(configurations, if color { 0 } else { 0x2000 },
                                    value.resolved_resource_id(), "drawable") {
                                    if color { PRELOADED_COLORS.lock().unwrap().insert(key, factory); }
                                    else if configurations & 0x2000 == 0 {
                                        PRELOADED[0].lock().unwrap().insert(key, factory.clone());
                                        PRELOADED[1].lock().unwrap().insert(key, factory);
                                    } else { PRELOADED[self.layout()].lock().unwrap().insert(key, factory); }
                                }
                            }
                        } else {
                            // Theme.getKey is read at this insertion point, not reused from lookup.
                            let theme_key = theme.map(Theme::key);
                            match self {
                                Self::System(value) => { let _access = value.access.lock().unwrap();
                                    cache.put(key, theme_key.as_ref(), generation, uses_theme, || factory.downgrade()); }
                                Self::Package(value) => { let _access = value.access.lock().unwrap();
                                    cache.put(key, theme_key.as_ref(), generation, uses_theme, || factory.downgrade()); }
                            }
                        }
                    }
                    if container {
                        if let Some(factory) = constant_state(&instance)? {
                            instance = new_instance(wrapper, &factory, uptime)?;
                        }
                    }
                }
                Ok(Some(instance))
            })();
            result.map_err(|cause| {
                let (original, caught) = read_failure(cause);
                if !caught { return original; }
                let id = value.requested_resource_id();
                let name = match wrapper.assets().resource_name(id) {
                    Ok(name) => name,
                    Err(PackageResourcesError::NotFound(_)) => "(missing name)".to_owned(),
                    Err(error) => return read_failure(LoadFailure::Resource(error)).0,
                };
                // Original outer NotFound clears its own stack, retaining this same cause.
                not_found_with_cause(format!("Drawable {name} with resource ID #0x{id:x}"), original, true)
            })
        }
        fn load_cookie(&self, wrapper: &Resources, value: &ResolvedResourceValue,
            density: i32, value_density: i32, uptime: u64)
            -> Result<Option<DrawableInstanceHandle>, LoadFailure> {
            let id = value.requested_resource_id();
            let file = match value.string_value() {
                Some(file) => file,
                None => {
                    // getResourceName is evaluated before TypedValue.toString and the NFE.
                    let name = wrapper.assets().resource_name(id).map_err(LoadFailure::Resource)?;
                    let description = value.with_native_value(|raw| {
                        let raw = unsafe { &*raw };
                        let mut text = format!("TypedValue{{t=0x{:x}/d=0x{:x}", raw.data_type, raw.data);
                        if raw.data_type == 3 { text.push_str(" \"<null>\""); }
                        let cookie = if raw.cookie == -1 { -1 } else { raw.cookie.wrapping_add(1) };
                        if cookie != 0 { text.push_str(&format!(" a={cookie}")); }
                        if raw.resolved_id != 0 { text.push_str(&format!(" r=0x{:x}", raw.resolved_id)); }
                        text.push('}');
                        text
                    }).map_err(LoadFailure::Resource)?;
                    return Err(LoadFailure::Resource(PackageResourcesError::NotFound(format!(
                        "Resource \"{name}\" ({id:x}) is not a Drawable (color or path): {description}"))));
                }
            };
            let trace = ResourceTrace::begin(file).map_err(|message|
                LoadFailure::Resource(PackageResourcesError::Bridge(message)))?;
            let result = (|| {
                let _lookup = Lookup::push_for(self.identity(), id)
                    .map_err(|message| LoadFailure::Exception(exception_message(message)))?;
                if file.ends_with(".xml") {
                    let name = wrapper.assets().resource_name(id).map_err(LoadFailure::Resource)?;
                    if name.split_once(':').and_then(|(_, tail)| tail.split_once('/'))
                        .map(|(kind, _)| kind) == Some("color") {
                        match wrapper.load_color(value) {
                            Ok(color) => return color_instance(wrapper, color, uptime).map(Some),
                            Err(original @ (PackageResourcesError::NotFound(_)
                                | PackageResourcesError::Original { not_found: true, .. })) => {
                                return match inflate(wrapper, value, density, uptime) {
                                    Ok(instance) => Ok(Some(instance)),
                                    Err(fallback) => {
                                        let (fallback, caught) = read_failure(fallback);
                                        if caught { Err(LoadFailure::Resource(original)) }
                                        else { Err(LoadFailure::Read(fallback)) }
                                    }
                                };
                            }
                            Err(error) => return Err(LoadFailure::Resource(error)),
                        }
                    }
                }
                if file.ends_with(".xml"){return inflate(wrapper,value,density,uptime).map(Some);}
                if file.starts_with("frro://"){
                    return Err(LoadFailure::Graphics(DrawableError::Invalid(
                        "ResourcesImpl FRRO image stream is not paired".to_owned())));
                }
                let cookie=value.with_native_value(|raw|unsafe{(*raw).cookie}).map_err(LoadFailure::Resource)?;
                let input=Arc::new(super::super::asset_input_stream::AssetInputStream::open_non_asset(
                    self.assets(),cookie,file).map_err(|failure|LoadFailure::Graphics(DrawableError::Original(failure)))?);
                let source=crate::native_image_decoder::AssetInputStreamSource::new(input,
                    wrapper.drawable_resources(),self.assets(),value_density);
                match crate::native_image_decoder::decode_asset_drawable(source){
                    Ok(drawable)=>Ok(Some(drawable)),
                    Err(failure) if native_throwable_sdk::has_catch_membership(&failure,
                        native_throwable_text_abi::CatchMembership::IOException)=>Ok(None),
                    Err(failure)=>Err(LoadFailure::Graphics(DrawableError::Original(failure))),
                }
            })();
            // Original catch and normal return both end the trace before constructing an NFE.
            drop(trace);
            result.map_err(|cause| {
                let (original, caught) = read_failure(cause);
                if !caught { return LoadFailure::Read(original); }
                LoadFailure::Read(not_found_with_cause(
                    format!("File {file} from drawable resource ID #0x{id:x}"), original, false))
            })
        }
    }

    enum LoadFailure { Resource(PackageResourcesError), Graphics(DrawableError), Read(ResourceReadError),
        Exception(ResourceReadError) }
    fn resource_failure(error: PackageResourcesError) -> ResourceReadError {
        let mut result = None;
        unsafe { package_resources::read_failure(error,
            &native_resources_read_abi::ReadFailure::receiver(&mut result)); }
        result.expect("Resources supplied its actual failure")
    }
    fn read_failure(error: LoadFailure) -> (ResourceReadError, bool) {
        match error {
            LoadFailure::Exception(error) => (error, true),
            LoadFailure::Read(error) => { let caught = error.not_found; (error, caught) }
            LoadFailure::Graphics(DrawableError::Resource(error)) | LoadFailure::Resource(error) => {
                if let PackageResourcesError::Original { failure, not_found, is_exception } = error {
                    let (mut original, caught) = read_failure(LoadFailure::Graphics(DrawableError::Original(failure)));
                    original.not_found = not_found;
                    return (original, caught || is_exception);
                }
                let caught = matches!(error, PackageResourcesError::NotFound(_) | PackageResourcesError::XmlFileNotFound(_));
                if let PackageResourcesError::XmlParser(_) = error {
                    return read_failure(LoadFailure::Graphics(DrawableError::from(error)));
                }
                (resource_failure(error), caught)
            }
            LoadFailure::Graphics(DrawableError::Parser(failure)) => {
                (callback_failure(failure), true)
            }
            LoadFailure::Graphics(DrawableError::Original(failure)) => {
                let original = failure.uncaught();
                let caught = original.as_ref().map_or(false, |original|
                    original.readout.operations.runtime_exception && !original.readout.operations.java_error);
                if let Some(original) = original { unsafe { (original.error.destroy.unwrap())(original.error.payload); } }
                (callback_failure(failure), caught)
            }
            LoadFailure::Graphics(error) => (ResourceReadError { not_found: false,
                original: None, message: error.to_string() }, false),
        }
    }
    fn callback_failure(failure: native_handler_runtime::CallbackFailure) -> ResourceReadError {
        let message = failure.to_string();
        ResourceReadError { not_found: false, message,
            original: Some(native_binder_failure_sdk::callback_failure_local_exception(failure)) }
    }
    fn exception_message(message: String) -> ResourceReadError {
        use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
        use native_throwable_sdk::{ConstructorResult, ThrowableReference};
        extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
        let trace = unsafe { native_stack_trace_capture() };
        let data = unsafe { leaf::native_throwable_leaf_create(
            native_throwable_text_abi::Description::utf8("java.lang.Exception", Some(&message)), trace) };
        let result = ConstructorResult { reference: ThrowableReference { data,
            retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
            readout: BorrowedException { context: data, operations: LocalExceptionReadout { print_no_args: None,
                describe: Some(leaf::native_throwable_leaf_describe_utf8),
                print_stack: Some(leaf::native_throwable_leaf_print),
                leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
                unknown_host: false, dead_system: false, thread_death: false,
                runtime_exception: false, java_error: false,
            } } }, failure: std::ptr::null_mut() };
        callback_failure(unsafe { native_throwable_sdk::constructor_failure(result) })
    }
    fn not_found_with_cause(message: String, mut original: ResourceReadError, clear_stack: bool) -> ResourceReadError {
        use native_throwable_print_abi::{caused, BorrowedException, Cause, LocalExceptionReadout};
        let source = original.original.take().expect("caught original Throwable");
        let operations = unsafe { *source.readout().cast::<LocalExceptionReadout>() };
        let (context, _, _, release) = source.into_raw_parts();
        let cause = Cause { context, release: Some(release), describe: operations.describe,
            print_stack: operations.print_stack, readout: BorrowedException { context, operations } };
        extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
        let trace = if clear_stack { std::ptr::null_mut() } else { unsafe { native_stack_trace_capture() } };
        static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
            describe: Some(caused::native_throwable_caused_describe_utf8),
            print_stack: Some(caused::native_throwable_caused_print),
            leaf_view: None, root_view: Some(caused::native_throwable_caused_root_view),
            get_cause: Some(caused::native_throwable_caused_get_cause),
            runtime_exception: true, java_error: false, thread_death: false,
            unknown_host: false, dead_system: false,
        };
        let description = native_throwable_text_abi::Description::utf8(
            "android.content.res.Resources$NotFoundException", Some(&message),
        ).with_catch_membership(native_throwable_text_abi::CatchMembership::ResourcesNotFound);
        let root = unsafe { caused::native_throwable_caused_create(description, trace, cause) };
        ResourceReadError { not_found: true, message, original: Some(unsafe {
            binder::LocalException::from_owned(root, (&READOUT as *const LocalExceptionReadout).cast(),
                caused::native_throwable_caused_retain, caused::native_throwable_caused_release)
        }) }
    }
    fn new_instance(wrapper: &Resources, factory: &DrawableFactory, uptime: u64)
        -> Result<DrawableInstanceHandle, LoadFailure> {
        crate::native_graphics_drawable::new_instance_for_resources(
            factory, wrapper.assets(), wrapper.drawable_resources(), uptime,
        ).map_err(LoadFailure::Graphics)
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn copy_constant_drawable(resources: &native_system_resources_client::Resources,
        state: &DrawableFactory) -> Result<DrawableInstanceHandle, native_handler_runtime::CallbackFailure> {
        let handle = resources.borrowed_handle();
        let wrapper = if handle.is_null() { Resources::System(ensure_system()?) }
            else { Resources::Package(unsafe { package_resources::resource_reference(handle) }) };
        new_instance(&wrapper, state, native_handler_runtime::uptime_millis())
            .map_err(|error| read_failure(error).0.into_callback_failure())
    }
    fn inflate(wrapper: &Resources, value: &ResolvedResourceValue, density: i32, uptime: u64)
        -> Result<DrawableInstanceHandle, LoadFailure> {
        crate::native_graphics_drawable::inflate_value_for_resources(
            value, wrapper.assets(), wrapper.drawable_resources(), density, uptime,
        ).map_err(LoadFailure::Graphics)
    }
    fn color_instance(wrapper: &Resources, color: ColorStateList, uptime: u64)
        -> Result<DrawableInstanceHandle, LoadFailure> {
        crate::native_graphics_drawable::color_instance_for_resources(
            color, wrapper.assets(), wrapper.drawable_resources(), uptime,
        ).map_err(LoadFailure::Graphics)
    }
    fn constant_state(instance: &DrawableInstanceHandle) -> Result<Option<DrawableFactory>, LoadFailure> {
        crate::native_graphics_drawable::constant_state_borrowed(instance)
            .map_err(LoadFailure::Graphics)
    }
    fn apply(instance: &DrawableInstanceHandle, theme: Option<&Theme>, mutate: bool) -> Result<(), LoadFailure> {
        if let Some(theme) = theme {
            if !mutate && !crate::native_graphics_drawable::cache_properties_borrowed(instance)
                .map_err(LoadFailure::Graphics)?.1 {
                return Ok(());
            }
            crate::native_graphics_drawable::apply_theme_borrowed(instance, theme, mutate)
                .map_err(LoadFailure::Graphics)?;
        }
        Ok(())
    }

    pub(super) fn load_system(resources: &Arc<SystemResources>, value: &ResolvedResourceValue,
        theme: Option<&Theme>, density: i32, uptime: u64) -> Result<Option<DrawableInstanceHandle>, ResourceReadError> {
        Implementation::System(resources).load(&Resources::System(resources.clone()), value, theme, density, uptime)
    }
    pub(super) fn load_selected(parent: &ParentResources, value: &ResolvedResourceValue,
        theme: Option<&Theme>, density: i32) -> Result<Option<DrawableInstanceHandle>, ResourceReadError> {
        let uptime = native_handler_runtime::uptime_millis();
        load_typed_value_at(parent, value, theme, density, uptime)
    }
    fn load_typed_value_at(parent:&ParentResources,value:&ResolvedResourceValue,
        theme:Option<&Theme>,density:i32,uptime:u64)
        ->Result<Option<DrawableInstanceHandle>,ResourceReadError>{
        // TypedArray.getDrawableForDensity reselects resourceId only when positive,
        // before Resources.loadDrawable's independent current-Impl read.
        let selected=if density>0{Some(parent.assets()
            .resolve_resource(value.resolved_resource_id(),density as u16,true).map_err(resource_failure)?)}else{None};
        load_selected_at(parent,selected.as_ref().unwrap_or(value),theme,density,uptime)
    }
    fn load_selected_at(parent: &ParentResources, value: &ResolvedResourceValue,
        theme: Option<&Theme>, density: i32, uptime: u64)
        -> Result<Option<DrawableInstanceHandle>, ResourceReadError> {
        match parent {
            ParentResources::System(resources) => Implementation::System(resources).load(parent, value, theme, density, uptime),
            ParentResources::Package(resources) => {
                // Resources.loadDrawable snapshots the current Impl independently of the
                // obtain-time TypedArray assets. Preserve its already-selected TypedValue.
                let implementation = resources.color_implementation();
                Implementation::Package(&implementation).load(
                    parent, value, theme, density, uptime)
            }
        }
    }
    pub(super) fn complex_failure(message: String, error: PackageResourcesError) -> PackageResourcesError {
        let caught = match &error {
            PackageResourcesError::NotFound(_) | PackageResourcesError::XmlFileNotFound(_)
                | PackageResourcesError::XmlParser(_) => true,
            PackageResourcesError::Original { failure, is_exception, .. } => {
                if *is_exception { true } else {
                    let original = failure.uncaught();
                    let caught = original.as_ref().map_or(false, |original|
                        original.readout.operations.runtime_exception && !original.readout.operations.java_error);
                    if let Some(original) = original { unsafe { (original.error.destroy.unwrap())(original.error.payload); } }
                    caught
                }
            }
            _ => false,
        };
        if !caught {
            // Native/unknown failures are not an Exception catch and keep their owned carrier.
            return error;
        }
        let (original, _) = read_failure(LoadFailure::Resource(error));
        let mut original = not_found_with_cause(message, original, false);
        PackageResourcesError::Original {
            failure: native_binder_failure_sdk::status_to_callback_failure(
                binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
                    .with_local_exception(original.original.take().expect("Resources constructed this same cause"))),
            not_found: true,
            is_exception: true,
        }
    }
    pub(super) unsafe fn load_animator(resources:*const c_void,theme:*const c_void,id:u32)
        ->Result<Option<crate::native_value_animator::animator_inflater::Animator>,native_handler_runtime::CallbackFailure>{
        let resources=if resources.is_null(){Resources::System(ensure_system()?)}
            else{Resources::Package(package_resources::resource_reference(resources))};
        crate::native_value_animator::animator_inflater::load_animator(&AnimatorAccess{
            resources,theme:theme.cast::<Theme>().as_ref(),state_list_cache:None},id,1.0)
    }
    pub(super) unsafe fn reference(resources: *const c_void, id: u32, density: i32, theme: *const c_void)
        -> Result<Option<DrawableInstanceHandle>, ResourceReadError> {
        let wrapper = if resources.is_null() { Resources::System(ensure_system()
            .map_err(|original| resource_failure(super::super::original_resource_error(original)))?) }
            else { Resources::Package(package_resources::resource_reference(resources)) };
        let theme = theme.cast::<Theme>().as_ref();
        load_resource_at(&wrapper,id,density,theme,native_handler_runtime::uptime_millis())
    }
    fn load_resource_at(wrapper:&Resources,id:u32,density:i32,theme:Option<&Theme>,uptime:u64)
        ->Result<Option<DrawableInstanceHandle>,ResourceReadError>{
        // AssetManager JNI accepts a short; the Java API and adjustment retain the full int.
        let value = wrapper.assets().resolve_resource(id, density as u16, true).map_err(resource_failure)?;
        match wrapper {
            Resources::System(resources) => Implementation::System(resources).load(wrapper, &value, theme, density, uptime),
            Resources::Package(resources) => {
                let implementation = resources.color_implementation();
                Implementation::Package(&implementation).load(wrapper, &value, theme, density, uptime)
            }
        }
    }
}
impl Drop for Lookup {
    fn drop(&mut self) {
        #[cfg(target_os = "android")]
        if self.platform {
            PLATFORM_LOOKUP_STACK.with(|stack| { stack.borrow_mut().pop(); });
            return;
        }
        #[cfg(not(target_os = "android"))]
        let _ = self.platform;
        LOOKUP_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

pub(super) fn invalid(weak: &WeakDrawableFactory, changes: u32) -> bool {
    weak.upgrade().map_or(true, |state| {
        need_new_resources(changes, state.changing_configurations())
    })
}

/// Same-platform Resources.getDrawableForDensity with its borrowed Resources and Theme
/// handles. The APP boundary continues to use SDK leases and existing opaque API handles.
/// # Safety
/// Non-null handles must be this Resources owner's live objects, protected by the caller's
/// strong leases until return. The returned Drawable is uniquely owned by the caller.
#[cfg(target_os = "android")]
pub unsafe fn reference_drawable_for_density(resources: *const c_void, id: u32,
    density: i32, theme: *const c_void)
    -> Result<Option<DrawableInstanceHandle>, native_resources_read_abi::ResourceReadError> {
    platform::reference(resources, id, density, theme)
}

/// Original AnimatorInflater Context overload after its Resources/Theme argument
/// evaluation, retaining the same ResourcesImpl cache and current Theme key.
/// # Safety
/// Handles are the borrowed API handles protected by those actual objects.
#[cfg(target_os="android")]
pub unsafe fn reference_animator(resources:*const c_void,theme:*const c_void,id:u32)
    ->Result<Option<crate::native_value_animator::animator_inflater::Animator>,native_handler_runtime::CallbackFailure>{
    platform::load_animator(resources,theme,id)
}

#[cfg(target_os = "android")]
pub use platform::StateListAnimatorResources;
#[cfg(native_framework_libcore)]
pub(crate) use platform::copy_constant_drawable;

/// Original getResources/getStateListAnimatorCache prefix, before getTheme.
/// # Safety
/// resources is the retained same Resources API handle (null denotes system).
/// Keep the returned value local to this original load, not in resident fields.
#[cfg(target_os = "android")]
pub unsafe fn state_list_animator_resources(resources: *const c_void)
    -> Result<StateListAnimatorResources, native_handler_runtime::CallbackFailure> {
    StateListAnimatorResources::from_reference(resources)
}

/// Publishes this original Resources object's same-LoadedApk finite class-code
/// projection. It does not replace Resources/Impl or keep an Application alive.
/// # Safety
/// handle is a live original PackageResources handle held by the caller. This
/// native metadata attachment is performed once before original consumers run.
#[cfg(target_os="android")]
pub unsafe fn install_declared_drawable_constructor(handle:*const c_void,
    loader:std::sync::Arc<dyn crate::native_graphics_drawable::DeclaredDrawableConstructor>)
    ->Result<(),native_handler_runtime::CallbackFailure>{
    if handle.is_null(){return Ok(());}
    let resources=super::package_resources::resource_reference(handle);
    let mut field=resources.declared_drawable_constructor.write().unwrap();
    if let Some(current)=field.as_ref(){
        if std::sync::Arc::as_ptr(current).cast::<c_void>()==std::sync::Arc::as_ptr(&loader).cast::<c_void>(){return Ok(());}
        drop(field);return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,"Resources already has another LoadedApk class-code projection")));
    }
    *field=Some(loader);Ok(())
}
/// New configuration/display Resources retain the same finite native constructor,
/// independently of which shared ResourcesImpl is selected or later rebased.
/// # Safety
/// Both are retained original Resources handles from the same platform owner.
#[cfg(target_os="android")]
pub unsafe fn inherit_declared_drawable_constructor(parent:*const c_void,derived:*const c_void)
    ->Result<(),native_handler_runtime::CallbackFailure>{
    if parent.is_null()||derived.is_null(){return Ok(());}
    let parent=super::package_resources::resource_reference(parent);
    let loader=parent.declared_drawable_constructor.read().unwrap().clone();
    if let Some(loader)=loader{install_declared_drawable_constructor(derived,loader)?;}
    Ok(())
}

/// Original Resources.getDrawableForDensity: the same loader/cache result
/// leaves through its canonical Drawable API issuer, including legal null.
/// # Safety
/// Original Resources and nullable Theme are retained throughout this call;
/// present/output are paired synchronous result storage in the same SDK cohort.
// API: M:android.content.res.Resources#getDrawableForDensity(int,int,android.content.res.Resources.Theme)
#[cfg(target_os="android")]
#[no_mangle]
pub unsafe extern "C" fn native_resources_get_drawable_for_density_sdk(resources:*const c_void,
    id:u32,density:i32,theme:*const c_void,present:*mut bool,
    output:*mut native_drawable_client::class_abi::DrawableValue)->*mut c_void{
    match reference_drawable_for_density(resources,id,density,theme){
        Ok(drawable)=>{
            present.write(drawable.is_some());
            if let Some(drawable)=drawable{
                let drawable=std::sync::Arc::new(Mutex::new(drawable));
                output.write(native_drawable_client::class_abi::DrawableValue::from_owner(crate::native_graphics_drawable::sdk::reference(&drawable)));
            }
            std::ptr::null_mut()
        },Err(original)=>original.into_callback_failure().into_owned_handle(),
    }
}

/// TypedArray.getDrawable's original Resources.loadDrawable receiver. The value has already
/// been resolved against the obtain-time assets; it must never be looked up again by ID.
#[cfg(target_os = "android")]
pub(super) fn load_selected(parent: &super::resource_theme::ParentResources,
    value: &ResolvedResourceValue, theme: Option<&super::resource_theme::Theme>, density: i32)
    -> Result<Option<DrawableInstanceHandle>, native_resources_read_abi::ResourceReadError> {
    platform::load_selected(parent, value, theme, density)
}

#[cfg(target_os = "android")]
pub(super) fn complex_failure(message: String, error: native_framework_resources::PackageResourcesError)
    -> native_framework_resources::PackageResourcesError {
    platform::complex_failure(message, error)
}

impl SystemResources {
    #[cfg(not(target_os = "android"))]
    fn drawable_layout(&self) -> usize {
        usize::from(
            self.access.lock().unwrap().runtime.snapshot().screen_layout & 0xc0 == 0x80,
        )
    }

    #[cfg(target_os = "android")]
    fn load_drawable(self: &std::sync::Arc<Self>, value: &ResolvedResourceValue,
        density: u16, uptime: u64) -> Result<Option<DrawableInstanceHandle>, native_handler_runtime::CallbackFailure> {
        platform::load_system(self, value, None, i32::from(density), uptime)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)
    }

    #[cfg(not(target_os = "android"))]
    fn load_drawable(
        &self,
        value: &ResolvedResourceValue,
        density: u16,
        uptime: u64,
    ) -> Result<DrawableInstanceHandle, String> {
        let load = || {
            // Current admitted preload and its nested TypedArray calls use density zero.
            // Java's adjusted signed int density cannot be truncated into the selected u16.
            if density != 0 {
                return Err(
                    "ResourcesImpl nonzero drawable density adjustment is not attached".to_owned(),
                );
            }
            let color = (0x1c..=0x1f).contains(&value.data_type());
            let cache = if color {
                &self.color_drawable_cache
            } else {
                &self.drawable_cache
            };
            let key = if color {
                i64::from(value.data() as i32)
            } else {
                value.cache_key()
            };
            let changes = native_activity_info_config::from_native(value.changing_configurations());
            let generation = cache.generation();
            if !self.preloading.load(Ordering::Relaxed) {
                if let Some(factory) = cache.get(key, None, WeakDrawableFactory::upgrade) {
                    let mut instance = factory.new_instance(&self.assets, uptime)?;
                    instance.set_changing_configurations(changes);
                    return Ok(instance);
                }
            }
            let factory = if color {
                &PRELOADED_COLORS
            } else {
                &PRELOADED[self.drawable_layout()]
            }
            .lock()
            .unwrap()
            .get(&key)
            .cloned();
            // No cache or Resources lock survives construction, which may recursively load.
            let mut instance = match factory {
                Some(factory) => factory.new_instance(&self.assets, uptime)?,
                None if color => DrawableInstanceHandle::inflate_value(value, density, uptime)?,
                None => self.load_drawable_for_cookie(value, density, uptime)?,
            };
            let (container, uses_theme) = instance.cache_properties()?;
            // This entry has a null Theme. No mutate/applyTheme/clearMutated occurs.
            instance.set_changing_configurations(changes);
            if let Some(factory) = instance.constant_state()? {
                if self.preloading.load(Ordering::Relaxed) {
                    let configurations = factory.changing_configurations();
                    if self.verify_preload_config(
                        configurations,
                        if color { 0 } else { 0x2000 },
                        value.resolved_resource_id(),
                        "drawable",
                    ) {
                        if color {
                            PRELOADED_COLORS.lock().unwrap().insert(key, factory);
                        } else if configurations & 0x2000 == 0 {
                            PRELOADED[0].lock().unwrap().insert(key, factory.clone());
                            PRELOADED[1].lock().unwrap().insert(key, factory);
                        } else {
                            PRELOADED[self.drawable_layout()]
                                .lock()
                                .unwrap()
                                .insert(key, factory);
                        }
                    }
                } else {
                    let _access = self.access.lock().unwrap();
                    cache.put(key, None, generation, uses_theme, || factory.downgrade());
                }
            }
            // Original second getConstantState is independent of whether insertion succeeded.
            if container {
                if let Some(factory) = instance.constant_state()? {
                    instance = factory.new_instance(&self.assets, uptime)?;
                }
            }
            Ok(instance)
        };
        load().map_err(|cause| {
            let id = value.requested_resource_id();
            let name = self
                .assets
                .resource_name(id)
                .unwrap_or_else(|_| "(missing name)".to_owned());
            format!("Drawable {name} with resource ID #0x{id:x}: {cause}")
        })
    }

    #[cfg(not(target_os = "android"))]
    fn load_drawable_for_cookie(
        &self,
        value: &ResolvedResourceValue,
        density: u16,
        uptime: u64,
    ) -> Result<DrawableInstanceHandle, String> {
        let id = value.requested_resource_id();
        let file = value
            .string_value()
            .ok_or_else(|| format!("Resource #0x{id:x} is not a Drawable (color or path)"))?;
        let trace = ResourceTrace::begin(file)?;
        let result = (|| {
            let _lookup = Lookup::push(id)?;
            if file.ends_with(".xml") {
                // ResourceName is the original AssetManager2 package:type/entry formatting.
                // A color XML is first loaded as a ColorStateList, not a StateListDrawable.
                let name = self.assets.resource_name(id).map_err(|e| e.to_string())?;
                let resource_type = name
                    .split_once(':')
                    .and_then(|(_, tail)| tail.split_once('/'))
                    .map(|(kind, _)| kind);
                if resource_type == Some("color") {
                    return match self.load_color(value) {
                        Ok(color) => DrawableInstanceHandle::from_color_state_list(
                            color,
                            &self.assets,
                            uptime,
                        ),
                        Err(original) => {
                            // If XML Drawable fallback also fails, preserve the original color
                            // loader error, not its subsequent drawable-inflater error.
                            DrawableInstanceHandle::inflate_value(value, density, uptime)
                                .map_err(|_| original.to_string())
                        }
                    };
                }
            }
            // The Graphics raw loader must not call this cache entry for the same root value.
            // ImageDecoder remains an explicit pending owner path.
            DrawableInstanceHandle::inflate_value(value, density, uptime)
        })();
        drop(trace);
        result.map_err(|cause| format!("File {file} from drawable resource ID #0x{id:x}: {cause}"))
    }
}

#[cfg(not(native_framework_libcore))]
pub(super) unsafe extern "C" fn load_drawable_value(
    value: *const native_framework_resources::SystemResourceValue,
    density: u16,
    uptime: u64,
    failure: *mut *mut c_void,
) -> *mut c_void {
    failure.write(std::ptr::null_mut());
    let result = (|| {
        if value.is_null() {
            return Err(native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, "null drawable TypedValue")));
        }
        let resources = ensure_system()?;
        let value = resources
            .assets
            .borrow_resource_value(&*value)
            .map_err(super::package_resources::resource_failure)?;
        #[cfg(target_os = "android")]
        {
        resources.load_drawable(&value, density, uptime)
        }
        #[cfg(not(target_os = "android"))]
        {
            resources.load_drawable(&value, density, uptime).map(Some).map_err(|detail|
                native_handler_runtime::CallbackFailure::new(
                    native_framework_resources::PackageResourcesError::Bridge(detail)))
        }
    })();
    match result {
        Ok(instance) => instance.map_or(std::ptr::null_mut(),DrawableInstanceHandle::into_native_handle),
        Err(cause) => {
            failure.write(cause.into_owned_handle());
            std::ptr::null_mut()
        }
    }
}


#[cfg(native_framework_libcore)]
pub(crate) fn system_drawable(value: &ResolvedResourceValue, density: u16, uptime: u64)
    -> Result<Option<DrawableInstanceHandle>, native_handler_runtime::CallbackFailure> {
    let resources = ensure_system()?;
    let value = resources.assets.bind_value(value);
    resources.load_drawable(&value, density, uptime)
}
