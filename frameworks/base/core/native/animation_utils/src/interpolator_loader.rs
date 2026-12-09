// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/animation/AnimationUtils.java
// Copyright (C) 2007 The Android Open Source Project

//! AnimationUtils.loadInterpolator on the actual virtual Context Resources and nullable Theme.

#[cfg(not(native_framework_libcore))]
extern crate self as native_animation_utils_interpolator_client;
#[cfg(not(native_framework_libcore))]
extern crate native_typed_value_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_view_animation;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::{Interpolator, PathInterpolatorError};
use crate::native_interpolator_owner::SharedInterpolator;
use native_resources_read_abi::ResourceReadError;
use native_system_resources_client::{styleables, ClassifiedXmlResourceError, Resources, Theme,
    ThemedTypedArray, UnthemedTypedArray, XmlResourceParser};

#[cfg(target_os = "android")]
mod animation_loader;
#[cfg(target_os = "android")]
pub use animation_loader::{load_animation, AnimationContext};

/// The two original virtual Context calls; implementations delegate to their same real Context.
/// Their current typed failures retain the same object, but this finite loader does not prove
/// the original catch membership of arbitrary overriding Context getters.
pub trait InterpolatorContext {
    /// Each call reads the actual Context.getResources result, including a legal nullable override.
    fn interpolator_resources(&self) -> Result<Option<Resources>, CallbackFailure>;
    /// Context.getTheme is evaluated after the second Resources call, even when that returned null.
    fn interpolator_theme(&self) -> Result<Option<Theme>, CallbackFailure>;
}

/// Typed failures remain the producer's original object; unported interpolator kinds stay explicit.
#[derive(Debug)]
pub enum LoadInterpolatorError {
    /// Same uncaught Context/Resources/TypedArray Throwable or original AnimationUtils wrapper.
    Original(CallbackFailure),
    /// Pre-existing String-only Context/Theme boundary, without guessed Throwable membership.
    Unclassified(String),
    /// Original PathInterpolator validation result; unknown allocation remains a Native limitation.
    InvalidPath(PathInterpolatorError),
    /// A reached original interpolator implementation that is not yet ported.
    Unfinished(String),
}
impl std::fmt::Display for LoadInterpolatorError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Original(error) => error.fmt(output),
            Self::InvalidPath(error) => error.fmt(output),
            Self::Unclassified(message) | Self::Unfinished(message) => output.write_str(message),
        }
    }
}
impl std::error::Error for LoadInterpolatorError {}
impl LoadInterpolatorError {
    /// Transfers the same producer failure; only the original typed path codes
    /// construct their original IllegalArgumentException, never a text classification.
    pub fn into_failure(self) -> CallbackFailure {
        match self {
            Self::Original(original) => original,
            Self::InvalidPath(error) if (1..=3).contains(&error.0) =>
                native_throwable_sdk::illegal_argument_message(Some(
                    &error.to_string().to_utf16_vec())),
            other => CallbackFailure::new(other),
        }
    }
}

/// Preserve the real Resources producer's typed exception for adjacent AnimationUtils loaders.
pub fn resource_failure(mut error: ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

fn native_diagnostic(message: String) -> CallbackFailure {
    CallbackFailure::new(LoadInterpolatorError::Unclassified(message))
}

/// Original concrete InflateException, not a guessed classification of an opaque failure.
pub fn inflate_failure(message: &str) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let data = unsafe { leaf::native_throwable_leaf_create(
        native_throwable_text_abi::Description::utf8("android.view.InflateException", Some(message))
            .with_catch_membership(native_throwable_text_abi::CatchMembership::InflateException)
            .with_parcel_exception_code(0),
        native_stack_trace_capture()) };
    unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data,
            retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
            readout: BorrowedException { context: data, operations: LocalExceptionReadout { print_no_args: None,
                describe: Some(leaf::native_throwable_leaf_describe_utf8),
                print_stack: Some(leaf::native_throwable_leaf_print),
                leaf_view: Some(leaf::native_throwable_leaf_view),
                root_view: None, get_cause: None, runtime_exception: true,
                java_error: false, thread_death: false, unknown_host: false, dead_system: false,
            } },
        }, failure: std::ptr::null_mut(),
    }) }
}

/// Original AnimationUtils parser-error wrapper, retaining the same cause.
pub fn not_found(id: u32, original: CallbackFailure) -> LoadInterpolatorError {
    use native_throwable_print_abi::{caused, BorrowedException, Cause, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let original = native_binder_failure_sdk::callback_failure_local_exception(original);
    let operations = unsafe { *original.readout().cast::<LocalExceptionReadout>() };
    let (context, _, _, release) = original.into_raw_parts();
    let cause = Cause { context, release: Some(release), describe: operations.describe,
        print_stack: operations.print_stack, readout: BorrowedException { context, operations } };
    // Original AnimationUtils catch constructs NFE before parser.close in its finally slot.
    let root = unsafe { caused::native_throwable_caused_create(
        native_throwable_text_abi::Description::utf8("android.content.res.Resources$NotFoundException",
            Some(&format!("Can't load animation resource ID #0x{id:x}")))
            .with_catch_membership(native_throwable_text_abi::CatchMembership::ResourcesNotFound)
            .with_parcel_exception_code(0),
        native_stack_trace_capture(), cause) };
    LoadInterpolatorError::Original(unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data: root,
            retain: caused::native_throwable_caused_retain, release: caused::native_throwable_caused_release,
            readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
                describe: Some(caused::native_throwable_caused_describe_utf8),
                print_stack: Some(caused::native_throwable_caused_print),
                leaf_view: None, root_view: Some(caused::native_throwable_caused_root_view),
                get_cause: Some(caused::native_throwable_caused_get_cause),
                runtime_exception: true, java_error: false, thread_death: false,
                unknown_host: false, dead_system: false,
            } },
        }, failure: std::ptr::null_mut(),
    }) })
}

enum Array { Themed(ThemedTypedArray), Unthemed(UnthemedTypedArray) }
impl Array {
    fn obtain(resources: Option<&Resources>, theme: Option<&Theme>, parser: &mut XmlResourceParser,
        attributes: &[u32]) -> Result<Self, LoadInterpolatorError> {
        if let Some(theme) = theme {
            #[cfg(target_os = "android")]
            { theme.obtain_styled_attributes_xml_classified(parser, attributes, 0, 0)
                .map(Self::Themed).map_err(LoadInterpolatorError::Original) }
            #[cfg(not(target_os = "android"))]
            { theme.obtain_styled_attributes_xml(parser, attributes, 0, 0).map(Self::Themed)
                .map_err(|error| LoadInterpolatorError::Original(native_diagnostic(error))) }
        } else {
            let resources = resources.ok_or_else(|| LoadInterpolatorError::Original(
                native_throwable_sdk::null_pointer_failure()))?;
            resources.obtain_attributes(parser, attributes).map(Self::Unthemed)
                .map_err(LoadInterpolatorError::Original)
        }
    }
    fn float(&self, index: usize, fallback: f32) -> Result<f32, LoadInterpolatorError> {
        match self {
            Self::Themed(array) => array.get_float_classified(index, fallback),
            Self::Unthemed(array) => array.get_float_classified(index, fallback),
        }.map_err(LoadInterpolatorError::Original)
    }
    fn has_value(&self, index: usize) -> Result<bool, LoadInterpolatorError> {
        match self {
            Self::Themed(array) => array.has_value_classified(index),
            Self::Unthemed(array) => array.has_value(index),
        }.map_err(LoadInterpolatorError::Original)
    }
    fn string(&self, index: usize) -> Result<Option<String>, LoadInterpolatorError> {
        #[cfg(target_os = "android")]
        { match self {
            Self::Themed(array) => array.get_string_classified(index),
            Self::Unthemed(array) => array.get_string_classified(index),
        }.map_err(LoadInterpolatorError::Original) }
        #[cfg(not(target_os = "android"))]
        {
        match self {
            Self::Themed(array) => array.get_string(index),
            Self::Unthemed(array) => array.get_string(index),
        }.map_err(|error| LoadInterpolatorError::Original(native_diagnostic(error)))
        }
    }
    fn configurations(&self) -> Result<u32, LoadInterpolatorError> {
        match self {
            Self::Themed(array) => array.get_changing_configurations().map_err(native_diagnostic),
            Self::Unthemed(array) => array.get_changing_configurations(),
        }.map_err(LoadInterpolatorError::Original)
    }
    fn recycle(&mut self) -> Result<(), LoadInterpolatorError> {
        match self {
            Self::Themed(array) => array.recycle_classified(),
            Self::Unthemed(array) => array.recycle_classified(),
        }.map_err(LoadInterpolatorError::Original)
    }
}

fn parse_parameter(resources: Option<&Resources>, theme: Option<&Theme>, parser: &mut XmlResourceParser,
    attributes: &[u32], index: usize, fallback: f32, constructor: fn(f32) -> SharedInterpolator)
    -> Result<SharedInterpolator, LoadInterpolatorError> {
    let mut array = Array::obtain(resources, theme, parser, attributes)?;
    let interpolator = constructor(array.float(index, fallback)?);
    interpolator.set_changing_configurations(array.configurations()?);
    array.recycle()?;
    Ok(interpolator)
}

fn parse_anticipate_overshoot(resources: Option<&Resources>, theme: Option<&Theme>, parser: &mut XmlResourceParser)
    -> Result<SharedInterpolator, LoadInterpolatorError> {
    let mut array = Array::obtain(resources, theme, parser, &styleables::ANTICIPATEOVERSHOOTINTERPOLATOR)?;
    let tension = array.float(styleables::ANTICIPATEOVERSHOOTINTERPOLATOR_TENSION, 2.0)?;
    let extra = array.float(styleables::ANTICIPATEOVERSHOOTINTERPOLATOR_EXTRATENSION, 1.5)?;
    let interpolator = crate::native_interpolator_owner::shared_anticipate_overshoot(tension, extra);
    interpolator.set_changing_configurations(array.configurations()?);
    array.recycle()?;
    Ok(interpolator)
}

fn parse_path(resources: Option<&Resources>, theme: Option<&Theme>, parser: &mut XmlResourceParser, id: u32)
    -> Result<SharedInterpolator, LoadInterpolatorError> {
    let mut array = Array::obtain(resources, theme, parser, &styleables::PATHINTERPOLATOR)?;
    if array.has_value(styleables::PATHINTERPOLATOR_PATHDATA)? {
        let path_data = array.string(styleables::PATHINTERPOLATOR_PATHDATA)?;
        let path = crate::native_path_parser::create_path_from_path_data(
            path_data.as_deref().map(str::to_utf16_vec).as_deref())
            .map_err(|error| LoadInterpolatorError::Original(error.into_failure()))?;
        let interpolator = crate::native_interpolator_owner::shared_path(&path)
            .map_err(LoadInterpolatorError::InvalidPath)?;
        interpolator.set_changing_configurations(array.configurations()?);
        array.recycle()?;
        return Ok(interpolator);
    }
    if !array.has_value(styleables::PATHINTERPOLATOR_CONTROLX1)? {
        return Err(not_found(id, inflate_failure("pathInterpolator requires the controlX1 attribute")));
    }
    if !array.has_value(styleables::PATHINTERPOLATOR_CONTROLY1)? {
        return Err(not_found(id, inflate_failure("pathInterpolator requires the controlY1 attribute")));
    }
    let x1 = array.float(styleables::PATHINTERPOLATOR_CONTROLX1, 0.0)?;
    let y1 = array.float(styleables::PATHINTERPOLATOR_CONTROLY1, 0.0)?;
    let has_x2 = array.has_value(styleables::PATHINTERPOLATOR_CONTROLX2)?;
    let has_y2 = array.has_value(styleables::PATHINTERPOLATOR_CONTROLY2)?;
    if has_x2 != has_y2 {
        return Err(not_found(id, inflate_failure(
            "pathInterpolator requires both controlX2 and controlY2 for cubic Beziers.")));
    }
    let interpolator = if !has_x2 {
        crate::native_interpolator_owner::shared_quadratic(x1, y1)
    } else { crate::native_interpolator_owner::shared_cubic(x1, y1,
        array.float(styleables::PATHINTERPOLATOR_CONTROLX2, 0.0)?,
        array.float(styleables::PATHINTERPOLATOR_CONTROLY2, 0.0)?) }
        .map_err(LoadInterpolatorError::InvalidPath)?;
    interpolator.set_changing_configurations(array.configurations()?);
    array.recycle()?;
    Ok(interpolator)
}

fn read_interpolator(resources: Option<&Resources>, theme: Option<&Theme>,
    parser: &mut XmlResourceParser, id: u32) -> Result<Option<SharedInterpolator>, LoadInterpolatorError> {
    let start_depth = 0; // getAnimation returns the original fresh, unadvanced XmlBlock cursor.
    let mut interpolator = None;
    loop {
        let event = parser.next_event_typed().map_err(|error| match error {
            ClassifiedXmlResourceError::Parser(original) => not_found(id, resource_failure(original)),
            ClassifiedXmlResourceError::Resource(original) =>
                LoadInterpolatorError::Original(resource_failure(original)),
        })?;
        if event.event_type == 1 || (event.event_type == 3 && event.depth <= start_depth) { break; }
        if event.event_type != 2 { continue; }
        interpolator = Some(match event.name.as_deref() {
            Some("decelerateInterpolator") => parse_parameter(resources, theme, parser,
                &styleables::DECELERATEINTERPOLATOR, styleables::DECELERATEINTERPOLATOR_FACTOR, 1.0,
                crate::native_interpolator_owner::shared_decelerate)?,
            Some("accelerateInterpolator") => parse_parameter(resources, theme, parser,
                &styleables::ACCELERATEINTERPOLATOR, styleables::ACCELERATEINTERPOLATOR_FACTOR, 1.0,
                crate::native_interpolator_owner::shared_accelerate)?,
            Some("cycleInterpolator") => parse_parameter(resources, theme, parser,
                &styleables::CYCLEINTERPOLATOR, styleables::CYCLEINTERPOLATOR_CYCLES, 1.0,
                crate::native_interpolator_owner::shared_cycle)?,
            Some("anticipateInterpolator") => parse_parameter(resources, theme, parser,
                &styleables::ANTICIPATEINTERPOLATOR, styleables::ANTICIPATEINTERPOLATOR_TENSION, 2.0,
                crate::native_interpolator_owner::shared_anticipate)?,
            Some("overshootInterpolator") => parse_parameter(resources, theme, parser,
                &styleables::OVERSHOOTINTERPOLATOR, styleables::OVERSHOOTINTERPOLATOR_TENSION, 2.0,
                crate::native_interpolator_owner::shared_overshoot)?,
            Some("anticipateOvershootInterpolator") => parse_anticipate_overshoot(resources, theme, parser)?,
            Some("pathInterpolator") => parse_path(resources, theme, parser, id)?,
            Some("linearInterpolator") => crate::native_interpolator_owner::shared_linear(),
            Some("accelerateDecelerateInterpolator") => crate::native_interpolator_owner::shared_accelerate_decelerate(),
            Some("bounceInterpolator") => crate::native_interpolator_owner::shared_bounce(),
            Some(name) => return Err(not_found(id, inflate_failure(&format!("Unknown interpolator name: {name}")))),
            None => return Err(LoadInterpolatorError::Original(native_throwable_sdk::null_pointer_failure())),
        });
    }
    Ok(interpolator)
}

/// Actual virtual Context entry; keeps the two Resources calls, then Theme, and closes the same
/// parser in the original finally slot on success, conversion, constructor or parser failure.
/// The selected parser and local InflateException producers have the original NFE wrapping;
/// arbitrary Context getter exceptions remain an explicit catch-classification limitation.
pub fn load_interpolator(context: &dyn InterpolatorContext, id: u32)
    -> Result<Option<Interpolator>, LoadInterpolatorError> {
    load_original_interpolator(context, id).map(|value| value.map(SharedInterpolator::into_api_owned))
}

fn load_original_interpolator(context: &dyn InterpolatorContext, id: u32)
    -> Result<Option<SharedInterpolator>, LoadInterpolatorError> {
    let first = context.interpolator_resources().map_err(LoadInterpolatorError::Original)?
        .ok_or_else(|| LoadInterpolatorError::Original(native_throwable_sdk::null_pointer_failure()))?;
    let mut parser = first.animation(id).map_err(|error| LoadInterpolatorError::Original(resource_failure(error)))?;
    let result = (|| {
        let resources = context.interpolator_resources().map_err(LoadInterpolatorError::Original)?;
        let theme = context.interpolator_theme().map_err(LoadInterpolatorError::Original)?;
        read_interpolator(resources.as_ref(), theme.as_ref(), &mut parser, id)
    })();
    parser.close();
    result
}

/// Same parser/constructor body for platform Animation, preserving the original
/// interpolator Arc through success, failure and final release without C hops.
pub fn load_shared_interpolator(context: &dyn InterpolatorContext, id: u32)
    -> Result<Option<SharedInterpolator>, CallbackFailure> {
    load_original_interpolator(context, id).map_err(LoadInterpolatorError::into_failure)
}

/// Same actual operation for the typed Activity/Decor caller, preserving its original CF.
pub fn load_interpolator_classified(context: &dyn InterpolatorContext, id: u32)
    -> Result<Option<Interpolator>, CallbackFailure> {
    load_interpolator(context, id).map_err(LoadInterpolatorError::into_failure)
}

/// Original Resources/Theme overload used by AnimatorInflater, without the Context overload's
/// two virtual getter calls. The one XML body and its finally close are shared unchanged.
pub fn load_interpolator_for_resources(resources: &Resources, theme: Option<&Theme>, id: u32)
    -> Result<Option<SharedInterpolator>, CallbackFailure> {
    let mut parser = resources.animation(id).map_err(resource_failure)?;
    let result = read_interpolator(Some(resources), theme, &mut parser, id);
    parser.close();
    result.map_err(LoadInterpolatorError::into_failure)
}
