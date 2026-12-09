// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/TransitionAnimation.java
// Copyright (C) 2021 The Android Open Source Project

//! The reached constructor of com.android.internal.policy.TransitionAnimation.

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_manager_framework_client::is_low_ram_device_static;
use crate::native_animation_utils_interpolator_client::{load_interpolator, InterpolatorContext, LoadInterpolatorError};
use crate::native_context_impl::NativeApplicationContext;
use native_interpolator_client::{Interpolator, PathInterpolatorError};
use crate::native_log_decelerate_interpolator::LogDecelerateInterpolator;
use crate::native_rect::Rect;
use native_system_resources_client::styleables;
use once_cell::sync::Lazy;
use std::sync::Arc;

mod resources {
    include!(concat!(env!("OUT_DIR"), "/transition_animation_resource_ids.rs"));
}

// The original TransitionAnimation Context is borrowed for its synchronous constructor.
// AnimationUtils only consumes the virtual getter contract; it does not own ContextImpl
// or its LayoutInflater/View dependencies.
struct TransitionInterpolatorContext<'a>(&'a NativeApplicationContext);
impl InterpolatorContext for TransitionInterpolatorContext<'_> {
    fn interpolator_resources(&self)
        -> Result<Option<native_system_resources_client::Resources>, native_handler_runtime::CallbackFailure> {
        self.0.context_resources().map_err(|mut error| {
            match error.original.take() {
                Some(original) => native_binder_failure_sdk::status_to_callback_failure(
                    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
                None => native_handler_runtime::CallbackFailure::new(error),
            }
        })
    }
    fn interpolator_theme(&self)
        -> Result<Option<native_system_resources_client::Theme>, native_handler_runtime::CallbackFailure> {
        self.0.get_theme_classified().map(Some)
    }
}

impl crate::native_animation_utils_interpolator_client::AnimationContext for TransitionInterpolatorContext<'_> {
    fn animation_target_sdk(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.0.application_target_sdk().map_err(crate::native_context_impl::resource_context_boundary)
    }
    fn animation_display_metrics(&self)
        -> Result<crate::native_display_metrics::DisplayMetricsObject, native_handler_runtime::CallbackFailure> {
        let resources = self.interpolator_resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_system_resources::display_metrics_for_resources(&resources)
            .map_err(crate::native_animation_utils_interpolator_client::resource_failure)
    }
}

// Java initializes this class static before any instance field initializers.
static TOUCH_RESPONSE_INTERPOLATOR: Lazy<Interpolator> = Lazy::new(|| {
    Interpolator::cubic(0.3, 0.0, 0.1, 1.0)
        .expect("TransitionAnimation static touch-response PathInterpolator")
});

/// Constructor errors retain the original operation's failure category.
#[derive(Debug)]
pub enum TransitionAnimationError {
    /// Same Resources/Theme producer's owned original Throwable.
    Original(native_handler_runtime::CallbackFailure),
    /// PathInterpolator.initPath validation or allocation failed.
    Path(PathInterpolatorError),
    /// AnimationUtils.getAnimation/XML/Theme construction failed.
    Interpolator(LoadInterpolatorError),
    /// A Context Resources or Theme read failed.
    Resource(String),
    /// The original SystemProperties or Framework ActivityManager read failed.
    System(String),
}
impl std::fmt::Display for TransitionAnimationError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Original(value) => value.fmt(output),
            Self::Path(value) => value.fmt(output),
            Self::Interpolator(value) => value.fmt(output),
            Self::Resource(value) | Self::System(value) => output.write_str(value),
        }
    }
}
impl std::error::Error for TransitionAnimationError {}
impl TransitionAnimationError {
    /// Retain original typed constructor causes; old String-only source edges
    /// stay explicitly opaque, rather than guessed Java exception classes.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Original(original) => original,
            Self::Interpolator(error) => error.into_failure(),
            Self::Path(error) if (1..=3).contains(&error.0) =>
                native_throwable_sdk::illegal_argument_message(Some(
                    &error.to_string().to_utf16_vec())),
            other => native_handler_runtime::CallbackFailure::new(other),
        }
    }
}

#[allow(dead_code)]
struct ThumbnailFadeInInterpolator(Option<Interpolator>);
#[allow(dead_code)]
impl ThumbnailFadeInInterpolator {
    fn get_interpolation(&self, input: f32) -> f32 {
        if input < 0.5 { 0.0 } else {
            self.0.as_ref().expect("TransitionAnimation fast-out interpolator is null")
                .get_interpolation((input - 0.5) / 0.5)
        }
    }
}
#[allow(dead_code)]
struct ThumbnailFadeOutInterpolator(Option<Interpolator>);
#[allow(dead_code)]
impl ThumbnailFadeOutInterpolator {
    fn get_interpolation(&self, input: f32) -> f32 {
        if input < 0.5 {
            self.0.as_ref().expect("TransitionAnimation linear-out interpolator is null")
                .get_interpolation(input / 0.5)
        } else { 1.0 }
    }
}

/// One original TransitionAnimation instance, distinct from PhoneWindowManager.
#[allow(dead_code)]
pub struct TransitionAnimation {
    context: NativeApplicationContext,
    tag: String,
    interpolator: LogDecelerateInterpolator,
    touch_response_interpolator: Interpolator,
    clip_horizontal_interpolator: Interpolator,
    decelerate_interpolator: Option<Interpolator>,
    fast_out_linear_in_interpolator: Option<Interpolator>,
    linear_out_slow_in_interpolator: Option<Interpolator>,
    thumbnail_fade_in_interpolator: Arc<ThumbnailFadeInInterpolator>,
    thumbnail_fade_out_interpolator: Arc<ThumbnailFadeOutInterpolator>,
    tmp_from_clip_rect: Rect,
    tmp_to_clip_rect: Rect,
    tmp_rect: Rect,
    clip_reveal_translation_y: i32,
    config_short_anim_time: i32,
    default_window_animation_style_res_id: i32,
    debug: bool,
    grid_layout_recents_enabled: bool,
    low_ram_recents_enabled: bool,
}

/// The selected original Animation resource and the SAME AttributeCache.Entry
/// Context. This is not an Animation: the original loader may still return null
/// after Resources.NotFound/InflateException or propagate another failure.
pub struct SelectedAnimationResource {
    /// Original TypedArray resource id after the selected translucent remap.
    pub resource_id: i32,
    /// Exact resource-only Context allocation which obtained the cached array.
    pub context: NativeApplicationContext,
}

fn valid_animation_resource(id: i32) -> bool {
    id != -1 && id as u32 & 0xff00_0000 != 0 && id as u32 & 0x00ff_0000 != 0
}

fn translucent_animation_resource(id: i32, transit: i32) -> i32 {
    match (transit, id as u32) {
        (24, resources::ACTIVITY_OPEN_ENTER) => resources::ACTIVITY_TRANSLUCENT_OPEN_ENTER as i32,
        (25, resources::ACTIVITY_CLOSE_EXIT) => resources::ACTIVITY_TRANSLUCENT_CLOSE_EXIT as i32,
        _ => id,
    }
}

impl TransitionAnimation {
    fn load_default_animation_attr(&self, attr: i32, translucent: bool)
        -> Result<Option<Arc<crate::native_view_animation::Animation>>, native_handler_runtime::CallbackFailure> {
        let Some(mut selected) = self.default_app_animation_attr_resource(attr, -1)? else {
            return Ok(None);
        };
        if translucent {
            selected.resource_id = match selected.resource_id as u32 {
                resources::ACTIVITY_OPEN_ENTER => resources::ACTIVITY_TRANSLUCENT_OPEN_ENTER as i32,
                resources::ACTIVITY_CLOSE_EXIT => resources::ACTIVITY_TRANSLUCENT_CLOSE_EXIT as i32,
                _ => selected.resource_id,
            };
        }
        self.load_selected_animation(&selected)
    }

    /// AnimationUtils.loadAnimation for the policy-selected resource. The
    /// direct caller receives its original exception, including inflate errors.
    pub fn load_animation_from_context(context: &NativeApplicationContext, resource_id: i32)
        -> Result<Option<Arc<crate::native_view_animation::Animation>>, native_handler_runtime::CallbackFailure> {
        crate::native_animation_utils_interpolator_client::load_animation(
            &TransitionInterpolatorContext(context), resource_id as u32)
    }
    /// Original loadAnimationSafely using the exact selected Entry.Context.
    /// Only the original two catch classes log and return null; unknown/other
    /// failures escape unchanged, including valid unported animation classes.
    pub fn load_selected_animation(&self, selected: &SelectedAnimationResource)
        -> Result<Option<Arc<crate::native_view_animation::Animation>>, native_handler_runtime::CallbackFailure> {
        use native_throwable_text_abi::CatchMembership;
        match Self::load_animation_from_context(&selected.context, selected.resource_id) {
            Err(original) if native_throwable_sdk::has_catch_membership(&original, CatchMembership::ResourcesNotFound)
                || native_throwable_sdk::has_catch_membership(&original, CatchMembership::InflateException) => {
                let readout = native_throwable_sdk::borrowed_readout(&original)
                    .expect("concrete original catch membership retains readout");
                unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::SYSTEM, 5,
                    &self.tag.to_utf16_vec(),
                    &"Unable to load animation resource".to_utf16_vec(), readout) }
                    .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                Ok(None)
            }
            result => result,
        }
    }
    /// Original loadAnimationAttr(lp,attr,transit) selection before XML execution.
    pub fn app_animation_attr_resource(&self,
        params: Option<&crate::native_window_manager_layout_params::WindowAttributes>, attr: i32, transit: i32)
        -> Result<Option<SelectedAnimationResource>, native_handler_runtime::CallbackFailure> {
        // Original negative attr skips getCachedAnimations, including its debug
        // logs and Context/cache reads; remapping ID_NULL is still ID_NULL.
        if attr < 0 { return Ok(None); }
        self.window_animation_attr_selection(params, attr as usize, transit)
    }

    /// Original loadDefaultAnimationAttr(attr,transit) delegates to the private
    /// style overload with package android and translucent=false. Style zero
    /// returns before inspecting attr or touching AttributeCache.
    pub fn default_app_animation_attr_resource(&self, attr: i32, transit: i32)
        -> Result<Option<SelectedAnimationResource>, native_handler_runtime::CallbackFailure> {
        let style = self.default_window_animation_style_res_id;
        if style == 0 || attr < 0 { return Ok(None); }
        if self.debug {
            let message: Vec<u16> = format!("Loading animations: package=android resId=0x{:x}", style as u32)
                .to_utf16_vec();
            crate::native_log_output::record_utf16(crate::native_log_output::SYSTEM, 2,
                &self.tag.to_utf16_vec(), &message);
            crate::native_log_output::record_utf16(crate::native_log_output::SYSTEM, 2,
                &self.tag.to_utf16_vec(),
                &"Loading animations: picked package=android".to_utf16_vec());
        }
        self.cached_animation_resource("android", style, attr as usize, transit)
    }

    fn window_animation_attr_selection(&self,
        params: Option<&crate::native_window_manager_layout_params::WindowAttributes>, attr: usize, transit: i32)
        -> Result<Option<SelectedAnimationResource>, native_handler_runtime::CallbackFailure> {
        use std::sync::atomic::Ordering;
        if self.debug {
            let mut message: Vec<u16> = "Loading animations: layout params pkg=".to_utf16_vec();
            let package = params.and_then(|params| params.package_name.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone());
            message.extend(package.as_deref().unwrap_or(&"null".to_utf16_vec()));
            message.extend(" resId=0x".encode_utf16());
            message.extend(match params {
                Some(params) => format!("{:x}", params.window_animations.load(Ordering::Relaxed) as u32),
                None => "null".to_owned(),
            }.encode_utf16());
            crate::native_log_output::record_utf16(crate::native_log_output::SYSTEM, 2,
                &self.tag.to_utf16_vec(), &message);
        }
        let Some(params) = params else { return Ok(None); };
        if params.window_animations.load(Ordering::Relaxed) == 0 { return Ok(None); }
        let package = params.package_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let resource = if params.window_type.load(Ordering::Relaxed) == 3 {
            self.default_window_animation_style_res_id
        } else { params.window_animations.load(Ordering::Relaxed) };
        let package = if resource as u32 & 0xff00_0000 == 0x0100_0000 || package.is_none() {
            "android".to_owned()
        } else {
            String::from_utf16(package.as_deref().expect("nonnull original package"))
                .map_err(|_| crate::native_context_impl::resource_context_boundary(
                    "AttributeCache package with unpaired non-Unicode Android String"))?
        };
        if self.debug {
            let message: Vec<u16> = format!("Loading animations: picked package={package}")
                .to_utf16_vec();
            crate::native_log_output::record_utf16(crate::native_log_output::SYSTEM, 2,
                &self.tag.to_utf16_vec(), &message);
        }
        self.cached_animation_resource(&package, resource, attr, transit)
    }

    fn cached_animation_resource(&self, package: &str, style: i32, attr: usize, transit: i32)
        -> Result<Option<SelectedAnimationResource>, native_handler_runtime::CallbackFailure> {
        let selected = crate::native_attribute_cache::get_with_context(package, style as u32,
            &styleables::WINDOWANIMATION, -2, |context, array| {
                // Original context=ent.context precedes TypedArray.getResourceId.
                let context = context.clone();
                let resource_id = array.get_resource_id_classified(attr, 0)?;
                Ok(SelectedAnimationResource { resource_id, context })
            })?;
        Ok(selected.and_then(|mut selected| {
            selected.resource_id = translucent_animation_resource(selected.resource_id, transit);
            valid_animation_resource(selected.resource_id).then_some(selected)
        }))
    }

    /// Executes static initialization, instance field initializers, then the
    /// Java constructor body in source order using the same Context Theme.
    pub fn new(context: NativeApplicationContext, debug: bool, tag: &str)
        -> Result<Self, TransitionAnimationError> {
        Lazy::force(&TOUCH_RESPONSE_INTERPOLATOR);
        let interpolator = LogDecelerateInterpolator::new(100, 0);
        let touch_response_interpolator = Interpolator::cubic(0.3, 0.0, 0.1, 1.0)
            .map_err(TransitionAnimationError::Path)?;
        let clip_horizontal_interpolator = Interpolator::cubic(0.0, 0.0, 0.4, 1.0)
            .map_err(TransitionAnimationError::Path)?;
        let tmp_from_clip_rect = Rect::default();
        let tmp_to_clip_rect = Rect::default();
        let tmp_rect = Rect::default();

        let loader_context = TransitionInterpolatorContext(&context);
        let decelerate_interpolator = load_interpolator(&loader_context, resources::DECELERATE_CUBIC)
            .map_err(TransitionAnimationError::Interpolator)?;
        let fast_out_linear_in_interpolator =
            load_interpolator(&loader_context, resources::FAST_OUT_LINEAR_IN)
                .map_err(TransitionAnimationError::Interpolator)?;
        let linear_out_slow_in_interpolator =
            load_interpolator(&loader_context, resources::LINEAR_OUT_SLOW_IN)
                .map_err(TransitionAnimationError::Interpolator)?;
        let thumbnail_fade_in_interpolator = Arc::new(ThumbnailFadeInInterpolator(
            fast_out_linear_in_interpolator.clone()));
        let thumbnail_fade_out_interpolator = Arc::new(ThumbnailFadeOutInterpolator(
            linear_out_slow_in_interpolator.clone()));

        let density = context.context_density()
            .map_err(resource_failure)?;
        let clip_reveal_translation_y = (8.0_f32 * density) as i32;
        let config_short_anim_time = context.context_integer_classified(resources::CONFIG_SHORTANIMTIME)
            .map_err(resource_failure)?;
        let grid_layout_recents_enabled =
            native_system_properties::get_boolean("ro.recents.grid", false)
                .map_err(|error| TransitionAnimationError::System(error.to_string()))?;
        let low_ram_recents_enabled = is_low_ram_device_static()
            .map_err(TransitionAnimationError::System)?;
        let theme = context.get_theme_classified().map_err(TransitionAnimationError::Original)?;
        let mut window_style = theme.obtain_styled_attributes_null_classified(&styleables::WINDOW, 0, 0)
            .map_err(TransitionAnimationError::Original)?;
        let default_window_animation_style_res_id = window_style
            .get_resource_id_classified(styleables::WINDOW_WINDOWANIMATIONSTYLE, 0)
            .map_err(TransitionAnimationError::Original)?;
        window_style.recycle_classified().map_err(TransitionAnimationError::Original)?;
        Ok(Self { context, tag: tag.to_owned(), interpolator, touch_response_interpolator,
            clip_horizontal_interpolator, decelerate_interpolator,
            fast_out_linear_in_interpolator, linear_out_slow_in_interpolator,
            thumbnail_fade_in_interpolator, thumbnail_fade_out_interpolator,
            tmp_from_clip_rect, tmp_to_clip_rect, tmp_rect, clip_reveal_translation_y,
            config_short_anim_time, default_window_animation_style_res_id, debug,
            grid_layout_recents_enabled, low_ram_recents_enabled })
    }
}

fn resource_failure(mut error:native_system_resources_client::ResourceReadError)->TransitionAnimationError{
    let failure=match error.original.take(){
        Some(original)=>native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None=>native_handler_runtime::CallbackFailure::new(error),
    };
    TransitionAnimationError::Original(failure)
}

// API: C:com.android.internal.policy.TransitionAnimation#<init>(android.content.Context,boolean,String)
unsafe extern "C" fn retain_sdk_animation(data:*const std::ffi::c_void){
    Arc::increment_strong_count(data.cast::<std::sync::Mutex<TransitionAnimation>>());
}
// API: C:com.android.internal.policy.TransitionAnimation#<init>(android.content.Context,boolean,String)
unsafe extern "C" fn release_sdk_animation(data:*const std::ffi::c_void){
    drop(Arc::from_raw(data.cast::<std::sync::Mutex<TransitionAnimation>>()));
}
/// Original shared constructor, not an APP copy of policy/interpolator state.
/// # Safety
/// Context/tag/output are synchronous loans from this same Framework SDK issuer.
// API: C:com.android.internal.policy.TransitionAnimation#<init>(android.content.Context,boolean,String)
#[no_mangle]
pub unsafe extern "C" fn native_transition_animation_sdk_new(context:*const std::ffi::c_void,
    debug:bool,tag:native_application_abi::ResourceStringView,output:*mut native_application_abi::Reference)->*mut std::ffi::c_void{
    let result=(||{
        let context=context.cast::<NativeApplicationContext>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        let tag=std::str::from_utf8_unchecked(if tag.len==0{&[]}else{std::slice::from_raw_parts(tag.bytes,tag.len)});
        let value=TransitionAnimation::new(context,debug,tag).map_err(TransitionAnimationError::into_callback_failure)?;
        output.write(unsafe { native_application_abi::Reference::from_class_parts(Arc::into_raw(Arc::new(std::sync::Mutex::new(value))).cast(),
            retain_sdk_animation,release_sdk_animation, native_application_abi::ReferenceClass::TRANSITION_ANIMATION) });
        Ok::<_,native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),native_handler_runtime::CallbackFailure::into_owned_handle)
}

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// # Safety
/// Context is the actual issuing Framework Context; outputs are paired writable values.
// API: M:android.view.animation.AnimationUtils#loadAnimation(android.content.Context,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_animation_sdk_load_resource(context: *const c_void,
    resource: u32, out: *mut Reference, present: *mut bool) -> *mut c_void {
    let result = (|| -> Result<(), CallbackFailure> {
        let context = context.cast::<NativeApplicationContext>()
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let animation = TransitionAnimation::load_animation_from_context(context, resource as i32)?;
        present.write(animation.is_some());
        if let Some(animation) = animation {
            out.write(crate::native_view_animation::animation_sdk::loaded_reference(animation));
        }
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// All pointers are synchronous loans. The output receives the exact loaded animation if present.
// API: M:com.android.internal.policy.TransitionAnimation#loadDefaultAnimationAttr(int,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_transition_animation_sdk_load_default(value: *const Reference,
    attr: i32, translucent: bool, out: *mut Reference, present: *mut bool) -> *mut c_void {
    let result = (|| -> Result<(), CallbackFailure> {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(native_application_abi::ReferenceClass::TRANSITION_ANIMATION) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        let owner = value.as_ptr().cast::<std::sync::Mutex<TransitionAnimation>>()
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let animation = owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .load_default_animation_attr(attr, translucent)?;
        present.write(animation.is_some());
        if let Some(animation) = animation {
            out.write(crate::native_view_animation::animation_sdk::loaded_reference(animation));
        }
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
