// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/animation/AnimatorInflater.java
//   Copyright (C) 2010 The Android Open Source Project

//! AnimatorInflater XML construction and original Animator dispatch. Targets remain
//! weak and unset until AnimatedVectorDrawable's original local-animator preparation.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use crate::native_interpolator_owner::SharedInterpolator;
use crate::native_value_animator::object_animator::{ObjectAnimator, Owner as ObjectAnimatorOwner};
use crate::native_value_animator::value_animator::ValueAnimator;
use crate::native_path_parser::{self, PathData, PathParserError};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Resources, Theme, XmlResourceParser,
    ClassifiedXmlResourceError, styleables as r};
#[cfg(native_framework_libcore)]
use crate::native_system_resources::XmlTypedArray as Array;
#[cfg(not(native_framework_libcore))]
use native_system_resources_client::{ThemedTypedArray, UnthemedTypedArray};
use std::sync::{Arc, Mutex, Weak};
use std::any::Any;

/// Original PVH/Property declared type, not a reflected class-name inference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueType { /// Primitive float/Float.
    Float, /// Primitive int/Integer.
    Int, /// Original PathParser.PathData object.
    Path }
impl ValueType {
    fn class_text(self) -> &'static str { match self {
        Self::Float => "float", Self::Int => "int", Self::Path => "class android.util.PathParser$PathData" } }
}

/// Immutable metadata for a built-in View or VectorDrawable property. Construction assigns it to
/// the PVH; actual ObjectAnimator frames call its original owner's typed setter.
pub trait AnimatorProperty: std::fmt::Debug + Send + Sync {
    /// Exact original declared property value class.
    fn value_type(&self) -> ValueType;
    /// Reads a missing starting keyframe from the actual typed target.
    fn get_value(&self, _target: &(dyn Any + Send + Sync)) -> Result<PropertyValue, CallbackFailure> {
        Err(unported("ObjectAnimator typed starting-value getter is not paired"))
    }
    /// Applies the evaluated value to the same original target allocation.
    fn set_value(&self, target: &(dyn Any + Send + Sync), value: PropertyValue)
        -> Result<(), CallbackFailure>;
}

#[derive(Clone, Debug)]
enum Values { Floats(PrimitiveValues<f32>), Ints(PrimitiveValues<i32>),
    FloatKeyframes(Vec<Keyframe<f32>>), IntKeyframes(Vec<Keyframe<i32>>),
    Path { data: Arc<Vec<f32>>, axis: usize, kind: ValueType },
    Morph { start: Option<PathValue>, end: PathValue, read_start: bool } }

#[derive(Clone, Debug)]
enum PrimitiveValues<T> {
    Empty,
    TargetStart { endpoints: [T; 2], initialized: bool },
    Endpoints([T; 2]),
    Sequence(Box<[T]>),
}

impl<T: Copy + Default> PrimitiveValues<T> {
    fn copy_values(values: &[T]) -> Result<Self, CallbackFailure> {
        Ok(match values {
            [] => Self::Empty,
            &[end] => Self::target_start(end),
            &[start, end] => Self::Endpoints([start, end]),
            _ => {
                let mut owned = Vec::new();
                owned.try_reserve_exact(values.len())
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                owned.extend_from_slice(values);
                Self::Sequence(owned.into_boxed_slice())
            }
        })
    }

    fn target_start(end: T) -> Self {
        Self::TargetStart { endpoints: [T::default(), end], initialized: false }
    }

    fn from_attributes(start: Option<T>, end: Option<T>) -> Self {
        match (start, end) {
            (Some(start), Some(end)) => Self::Endpoints([start, end]),
            (Some(value), None) | (None, Some(value)) => Self::target_start(value),
            (None, None) => Self::Empty,
        }
    }

    fn set_start(&mut self, start: T) {
        match self {
            Self::TargetStart { endpoints, initialized } => {
                endpoints[0] = start;
                *initialized = true;
            }
            Self::Endpoints(endpoints) => endpoints[0] = start,
            Self::Sequence(values) => values[0] = start,
            Self::Empty => {}
        }
    }

    fn samples(&self) -> &[T] {
        match self {
            Self::Empty => &[],
            Self::TargetStart { endpoints, initialized: false } => &endpoints[1..],
            Self::TargetStart { endpoints, initialized: true } | Self::Endpoints(endpoints) => endpoints,
            Self::Sequence(values) => values,
        }
    }
}

/// One original PathData object, serialized while its native vectors are borrowed.
pub type PathValue = Arc<Mutex<PathData>>;

/// Primitive keyframe values/fractions and their original per-interval interpolators.
/// Missing values stay missing until ObjectAnimator's actual target initialization.
#[derive(Clone)]
struct Keyframe<T> {
    fraction: f32,
    value: Option<T>,
    value_set_on_start: bool,
    interpolator: Option<SharedInterpolator>,
}
impl<T: std::fmt::Debug> std::fmt::Debug for Keyframe<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keyframe").field("fraction", &self.fraction)
            .field("value", &self.value).field("value_set_on_start", &self.value_set_on_start)
            .field("has_interpolator", &self.interpolator.is_some()).finish()
    }
}
impl<T> Keyframe<T> {
    fn missing(fraction: f32) -> Self {
        Self { fraction, value: None, value_set_on_start: false, interpolator: None }
    }

    fn needs_target_value(&self) -> bool {
        self.value.is_none() || self.value_set_on_start
    }

    fn initialize_from_target(&mut self, value: T) {
        if self.needs_target_value() {
            self.value = Some(value);
            self.value_set_on_start = true;
        }
    }
}

fn evaluate_keyframes<T: Copy + Default>(frames: &[Keyframe<T>], fraction: f32,
    evaluate: impl FnOnce(f32, T, T) -> T) -> T {
    let outside = fraction <= 0.0 || fraction >= 1.0;
    let end = if fraction <= 0.0 { 1 }
        else if fraction >= 1.0 { frames.len() - 1 }
        else if let Some(end) = (1..frames.len()).find(|&index| fraction < frames[index].fraction) {
            end
        } else {
            return frames.last().expect("normalized keyframes").value.unwrap_or_default();
        };
    let previous = &frames[end - 1];
    let next = &frames[end];
    let interpolate = |value| next.interpolator.as_ref()
        .map_or(value, |interpolator| interpolator.get_interpolation(value));
    // The boundary interpolator receives the input fraction. For an interior interval
    // it receives the normalized fraction between the two adjacent keyframes.
    let fraction = if outside { interpolate(fraction) } else { fraction };
    let interval = (fraction - previous.fraction) / (next.fraction - previous.fraction);
    let interval = if outside { interval } else { interpolate(interval) };
    evaluate(interval, previous.value.unwrap_or_default(), next.value.unwrap_or_default())
}

#[derive(Clone, Debug)]
pub(in crate::native_value_animator) struct PropertyValuesHolder {
    pub(in crate::native_value_animator) name: Option<String>,
    values: Values,
    pub(in crate::native_value_animator) property: Option<&'static dyn AnimatorProperty>,
    // The original PVH's calculated value: read by getAnimatedValue and by
    // setAnimatedValue after update listeners, never a second 0..1 evaluator.
    animated_value: PropertyValue,
    argb_evaluator: bool,
}
impl PropertyValuesHolder {
    pub(in crate::native_value_animator) fn calculate_value(&mut self, fraction: f32) -> Result<(), CallbackFailure> {
        self.animated_value = self.value_at_fraction(fraction)?;
        Ok(())
    }
    pub(in crate::native_value_animator) fn animated_value(&self) -> PropertyValue { self.animated_value.clone() }
    pub(in crate::native_value_animator) fn property_name_units(&self)->Option<Vec<u16>>{
        self.name.as_ref().map(|name|name.to_utf16_vec())
    }
    pub(in crate::native_value_animator) fn matches_name(&self,units:Option<&[u16]>)->bool{match (self.name.as_ref(),units){
        (None,None)=>true,(Some(name),Some(units))=>name.encode_utf16().eq(units.iter().copied()),_=>false,
    }}
    /// Same original missing FloatKeyframe value, refreshed on each initialization.
    pub(in crate::native_value_animator) fn setup_float_start(&mut self, start: f32) {
        match &mut self.values {
            Values::Floats(values) => values.set_start(start),
            Values::FloatKeyframes(values) => {
                for value in values { value.initialize_from_target(start); }
            }
            _ => (),
        }
    }
    pub(in crate::native_value_animator) fn needs_target_start(&self)->bool{match &self.values{
        Values::Floats(values)=>matches!(values, PrimitiveValues::TargetStart { .. }),
        Values::Ints(values)=>matches!(values, PrimitiveValues::TargetStart { .. }),
        Values::FloatKeyframes(values) => values.iter().any(Keyframe::needs_target_value),
        Values::IntKeyframes(values) => values.iter().any(Keyframe::needs_target_value),
        Values::Morph { read_start, .. } => *read_start,
        _=>false,
    }}
    /// Same missing IntKeyframe value, refreshed at original initialization.
    pub(in crate::native_value_animator) fn setup_int_start(&mut self, start: i32) {
        match &mut self.values {
            Values::Ints(values) => values.set_start(start),
            Values::IntKeyframes(values) => {
                for value in values { value.initialize_from_target(start); }
            }
            _ => (),
        }
    }
    pub(in crate::native_value_animator) fn setup_path_start(&mut self, value: PathValue) {
        if let Values::Morph { start, .. } = &mut self.values { *start = Some(value); }
    }
    pub(in crate::native_value_animator) fn target_value(&self)
        -> Result<(&'static dyn AnimatorProperty, PropertyValue), CallbackFailure> {
        let property = self.property.ok_or_else(|| unported(
            "ObjectAnimator reflective property setter is not paired"))?;
        Ok((property, self.animated_value()))
    }
    pub(in crate::native_value_animator) fn value_at_fraction(&self, fraction: f32) -> Result<PropertyValue, CallbackFailure> {
        fn interval(length: usize, fraction: f32) -> (usize, usize, f32) {
            let last = (length - 1) as f32;
            let start = if fraction <= 0.0 { 0 } else if fraction >= 1.0 { length - 2 }
                else { (1..length).find(|index| fraction < *index as f32 / last)
                    .map_or(length - 2, |index| index - 1) };
            let end = start + 1;
            (start, end, (fraction - start as f32 / last) / (end as f32 / last - start as f32 / last))
        }
        match &self.values {
            Values::Floats(values) => {
                let values = values.samples();
                if values.is_empty() { return Err(unported("empty primitive float keyframes are not paired")); }
                if values.len() == 1 { return Ok(PropertyValue::Float(fraction * values[0])); }
                let (start, end, within) = interval(values.len(), fraction);
                Ok(PropertyValue::Float(values[start] + within * (values[end] - values[start])))
            }
            Values::Ints(values) => {
                let values = values.samples();
                if values.is_empty() { return Err(unported("empty primitive int keyframes are not paired")); }
                if values.len() == 1 {
                    return Ok(PropertyValue::Int(self.evaluate_int(fraction, 0, values[0])));
                }
                let (start, end, within) = interval(values.len(), fraction);
                Ok(PropertyValue::Int(self.evaluate_int(within, values[start], values[end])))
            }
            Values::FloatKeyframes(values) => Ok(PropertyValue::Float(evaluate_keyframes(values,
                fraction, |within, start, end| start + within * (end - start)))),
            Values::IntKeyframes(values) => Ok(PropertyValue::Int(evaluate_keyframes(values,
                fraction, |within, start, end| self.evaluate_int(within, start, end)))),
            Values::Path { data, axis, kind } => {
                let count = data.len() / 3;
                let point = if fraction == 0.0 { data[*axis] }
                    else if fraction == 1.0 { data[(count - 1) * 3 + axis] }
                    else {
                        let (start, end) = if fraction < 0.0 { (0, 1) }
                            else if fraction > 1.0 { (count - 2, count - 1) }
                            else {
                                let mut low = 0_i32;
                                let mut high = count as i32 - 1;
                                let mut exact = None;
                                while low <= high {
                                    let mid = (low + high) / 2;
                                    let middle = data[mid as usize * 3];
                                    if fraction < middle { high = mid - 1; }
                                    else if fraction > middle { low = mid + 1; }
                                    else { exact = Some(mid as usize); break; }
                                }
                                if let Some(index) = exact {
                                    let value = data[index * 3 + axis];
                                    return Ok(match kind { ValueType::Float => PropertyValue::Float(value),
                                        ValueType::Int => PropertyValue::Int((value + 0.5).floor() as i32),
                                        ValueType::Path => return Err(unported("PathData evaluator is not paired")) });
                                }
                                (high as usize, low as usize)
                            };
                        let within = (fraction - data[start * 3]) / (data[end * 3] - data[start * 3]);
                        let start_value = data[start * 3 + axis];
                        start_value + (data[end * 3 + axis] - start_value) * within
                    };
                Ok(match kind { ValueType::Float => PropertyValue::Float(point),
                    ValueType::Int => PropertyValue::Int((point + 0.5).floor() as i32),
                    ValueType::Path => return Err(unported("PathData evaluator is not paired")) })
            },
            Values::Morph { start, end, .. } => {
                let start = start.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let PropertyValue::Path(output) = &self.animated_value else { unreachable!() };
                let compatible = {
                    let from = start.lock().unwrap();
                    let to = end.lock().unwrap();
                    native_path_parser::interpolate_path_data(&output.lock().unwrap(), &from, &to, fraction)
                };
                if !compatible {
                    return Err(native_throwable_sdk::illegal_argument_message(Some(
                        &"Can't interpolate between two incompatible pathData".to_utf16_vec())));
                }
                Ok(PropertyValue::Path(output.clone()))
            }
        }
    }

    fn evaluate_int(&self, fraction: f32, start: i32, end: i32) -> i32 {
        if self.argb_evaluator { return evaluate_argb(fraction, start, end); }
        // IntKeyframeSet truncates the interpolated delta before adding it.
        start.wrapping_add((fraction * end.wrapping_sub(start) as f32) as i32)
    }
    pub(in crate::native_value_animator) fn floats(name: Option<String>, values: &[f32]) -> Result<Self, CallbackFailure> {
        Ok(Self::float_values(name, PrimitiveValues::copy_values(values)?))
    }
    fn float_values(name: Option<String>, values: PrimitiveValues<f32>) -> Self {
        Self { name, values: Values::Floats(values), property: None, argb_evaluator: false,
            animated_value: PropertyValue::Float(0.0) }
    }
    pub(in crate::native_value_animator) fn ints(name: Option<String>, values: &[i32]) -> Result<Self, CallbackFailure> {
        Ok(Self::int_values(name, PrimitiveValues::copy_values(values)?))
    }
    fn int_values(name: Option<String>, values: PrimitiveValues<i32>) -> Self {
        Self { name, values: Values::Ints(values), property: None, argb_evaluator: false,
            animated_value: PropertyValue::Int(0) }
    }
    pub(in crate::native_value_animator) fn replace_int_keyframes(&mut self, mut value: Self) -> Self {
        value.name = self.name.take();
        value.property = self.property;
        value.argb_evaluator = self.argb_evaluator;
        if let PropertyValue::Int(previous) = self.animated_value {
            value.animated_value = PropertyValue::Int(previous);
        }
        std::mem::replace(self, value)
    }
    pub(in crate::native_value_animator) fn argb(values: &[i32]) -> Result<Self, CallbackFailure> {
        let mut holder = Self::ints(None, values)?;
        holder.argb_evaluator = true;
        Ok(holder)
    }

    pub(in crate::native_value_animator) fn value_type(&self) -> ValueType { match &self.values {
        Values::Floats(_) | Values::FloatKeyframes(_) => ValueType::Float,
        Values::Ints(_) | Values::IntKeyframes(_) => ValueType::Int,
        Values::Path { kind, .. } => *kind, Values::Morph { .. } => ValueType::Path } }
}

// Original framework ArgbEvaluator, including gamma conversion and Math.round.
fn evaluate_argb(fraction: f32, start: i32, end: i32) -> i32 {
    let component = |value: i32, shift: u32| ((value as u32 >> shift) & 255) as f32 / 255.0;
    let interpolate = |start: f32, end: f32| start + fraction * (end - start);
    let round = |value: f32| (f64::from(value) + 0.5).floor() as i32;
    let mut color = round(interpolate(component(start, 24), component(end, 24)) * 255.0) << 24;
    for shift in [16, 8, 0] {
        let start = f64::from(component(start, shift)).powf(2.2) as f32;
        let end = f64::from(component(end, shift)).powf(2.2) as f32;
        let channel = f64::from(interpolate(start, end)).powf(1.0 / 2.2) as f32;
        color |= round(channel * 255.0) << shift;
    }
    color
}

#[derive(Clone)]
enum Kind {
    Value(Arc<crate::native_value_animator::value_animator::ValueAnimator>),
    Object(Arc<ObjectAnimatorOwner>),
    Set(Arc<Mutex<crate::native_value_animator::animator_set::AnimatorSet>>),
}

/// Original constructed Animator object. Cloning this handle retains the same object; the
/// distinct original Animator.clone operation is performed only by its ConstantState.
#[derive(Clone)]
pub struct Animator {
    kind: Kind,
    constant_state: Option<Arc<AnimatorConstantState>>,
    state_list_source: Option<Arc<super::state_list_animator::StateListAnimator>>,
}

/// Original PVH readout, without a reflected Java Class or boxed number.
#[derive(Clone, Debug)]
pub enum PropertyValue {
    /// Primitive float/Float value.
    Float(f32),
    /// Primitive int/Integer value.
    Int(i32),
    /// Original reusable output of the PathDataEvaluator.
    Path(PathValue),
}
/// Original PropertyValuesHolder.PropertyValues at one actual getPropertyValues call.
pub struct PropertyValues {
    /// Same property name, including null.
    pub name: Option<String>,
    /// Original declared value type.
    pub value_type: ValueType,
    /// Original keyframes.getValue(0).
    pub start: PropertyValue,
    /// Original keyframes.getValue(1).
    pub end: PropertyValue,
    /// Original live PVH data source for path or more than two keyframes.
    pub source: Option<PropertyDataSource>,
}
/// Same original PVH/object lease used by the synchronous RT sample preparation.
pub struct PropertyDataSource { animator: Animator, index: usize }
impl PropertyDataSource {
    /// Queries the same live keyframes at the actual sampling point.
    pub fn value_at_fraction(&self, fraction: f32) -> Result<PropertyValue, CallbackFailure> {
        let Kind::Object(object) = &self.animator.kind else { unreachable!() };
        object.lock().unwrap().values[self.index].value_at_fraction(fraction)
    }
}
/// Actual ObjectAnimator timing/parameters; interpolator clones retain its same owner.
pub struct ObjectParameters {
    /// Original nullable ObjectAnimator.getPropertyName.
    pub property_name: Option<String>,
    /// Original duration before duration-scale conversion.
    pub duration: i64,
    /// Original start delay.
    pub start_delay: i64,
    /// Original repeat count.
    pub repeat_count: i32,
    /// Original repeat mode.
    pub repeat_mode: i32,
    /// Same retained interpolator.
    pub interpolator: SharedInterpolator,
}
impl std::fmt::Debug for Animator {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let allocation = match &self.kind {
            Kind::Value(value) => Arc::as_ptr(value).cast::<()>(),
            Kind::Object(object) => Arc::as_ptr(object).cast::<()>(),
            Kind::Set(set) => Arc::as_ptr(set).cast::<()>(),
        };
        out.debug_struct("Animator").field("allocation", &allocation).finish()
    }
}
impl Animator {
    fn new(kind: Kind) -> Self {
        Self { kind, constant_state: None, state_list_source: None }
    }

    pub(in crate::native_value_animator) fn from_value(value: Arc<crate::native_value_animator::value_animator::ValueAnimator>) -> Self {
        Self::new(Kind::Value(value))
    }

    pub(in crate::native_value_animator) fn from_object(object: Arc<crate::native_value_animator::object_animator::Owner>) -> Self {
        Self::new(Kind::Object(object))
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn float_target(
        target: Arc<dyn Any + Send + Sync>, name: &'static str,
        property: &'static dyn AnimatorProperty, [start, end]: [f32; 2],
        listener: Arc<dyn crate::native_value_animator::AnimatorListener>,
    ) -> Self {
        let mut animator = ObjectAnimator::new();
        animator.property_name = Some(name.to_owned());
        animator.target = Some(Arc::downgrade(&target));
        animator.base.add_listener(listener);
        let mut holder = PropertyValuesHolder::float_values(Some(name.to_owned()),
            PrimitiveValues::Endpoints([start, end]));
        holder.property = Some(property);
        animator.values.push(holder);
        Self::from_object(ObjectAnimator::bind(animator))
    }

    pub(in crate::native_value_animator) fn start_rooted(&self,source:&native_application_abi::SourceLease)->Result<(),CallbackFailure>{
        struct LoadedRoot{_animator:Animator,_source:native_application_abi::SourceLease}
        let source=native_application_abi::SourceLease::Rust(Arc::new(LoadedRoot{
            _animator:self.clone(),_source:source.clone()}));
        let result=match &self.kind{
            Kind::Value(value) => value.start(&source),
            Kind::Object(object)=>crate::native_value_animator::object_animator::start_original(object,source.clone()),
            Kind::Set(set)=>crate::native_value_animator::animator_set::AnimatorSet::start_rooted(set,true,&source),
        };
        result
    }
    pub(in crate::native_value_animator) fn start_with_source(&self,source:&native_application_abi::SourceLease)->Result<(),CallbackFailure>{
        self.start_rooted(source)
    }
    pub(in crate::native_value_animator) fn with_state_list_source(&self,parent:Arc<crate::native_value_animator::state_list_animator::StateListAnimator>)->Self{
        Self {
            kind: self.kind.clone(),
            constant_state: self.constant_state.clone(),
            state_list_source: Some(parent),
        }
    }
    pub(in crate::native_value_animator) fn into_state_list_member(mut self,parent:&Arc<crate::native_value_animator::state_list_animator::StateListAnimator>)
        ->Result<Self,CallbackFailure>{
        if let Some(source)=&self.state_list_source{
            if !Arc::ptr_eq(source,parent){return Err(unported(
                "cross-StateListAnimator child alias ownership is outside this XML owner path"));}
        }
        self.state_list_source=None;
        Ok(self)
    }
    fn protect<T>(&self,result:Result<T,CallbackFailure>)->Result<T,CallbackFailure>{
        result
    }
    pub(in crate::native_value_animator) fn object_base(&self) -> Option<Arc<crate::native_value_animator::value_animator::ValueAnimator>> {
        match &self.kind { Kind::Object(object) => Some(object.lock().unwrap().base.clone()),
            Kind::Value(value) => Some(value.clone()),
            Kind::Set(_) => None }
    }
    pub(in crate::native_value_animator) fn is_initialized(&self) -> bool {
        match &self.kind { Kind::Value(_) | Kind::Object(_) => self.object_base().unwrap().is_initialized(),
            Kind::Set(set) => set.lock().unwrap().initialized() }
    }
    pub(in crate::native_value_animator) fn is_empty_set(&self) -> bool {
        match &self.kind { Kind::Value(_) | Kind::Object(_) => false,
            Kind::Set(set) => { let (delay, children) = {
                let set = set.lock().unwrap(); (set.start_delay(), set.children()) };
                delay == 0 && children.iter().all(Self::is_empty_set) } }
    }
    /// Starts this same Animator; AnimatorSet alone owns its children's frame pulses.
    pub fn start(&self) -> Result<(), CallbackFailure> { self.start_pulsing(true) }
    pub(in crate::native_value_animator) fn start_pulsing(&self, pulse: bool) -> Result<(), CallbackFailure> {
        let source=native_application_abi::SourceLease::Rust(Arc::new(self.clone()));
        let result=match &self.kind {
            Kind::Value(value) => {
                if pulse { value.start(&source) } else { value.start_without_pulsing(&source) }
            },
            Kind::Object(object) => crate::native_value_animator::object_animator::start_original_pulsing(object,source,pulse),
            Kind::Set(set) => crate::native_value_animator::animator_set::AnimatorSet::start_rooted(set,pulse,&source),
        };
        self.protect(result)
    }
    /// Original forward end, retaining the final property values.
    pub fn end(&self) -> Result<(), CallbackFailure> {
        let result=match &self.kind { Kind::Value(_) | Kind::Object(_) => self.object_base().unwrap().end(),
            Kind::Set(set) => crate::native_value_animator::animator_set::AnimatorSet::end(set) };
        self.protect(result)
    }
    /// Original cancellation, without applying an end value.
    pub fn cancel(&self) -> Result<(), CallbackFailure> {
        let result=match &self.kind { Kind::Value(_) | Kind::Object(_) => self.object_base().unwrap().cancel(),
            Kind::Set(set) => crate::native_value_animator::animator_set::AnimatorSet::cancel(set) };
        self.protect(result)
    }
    /// Original started state, including start delay.
    pub fn is_started(&self) -> bool {
        match &self.kind { Kind::Value(_) | Kind::Object(_) => self.object_base().unwrap().is_started(),
            Kind::Set(set) => crate::native_value_animator::animator_set::AnimatorSet::is_started(set) }
    }
    /// Original running state, excluding the set's start delay.
    pub fn is_running(&self) -> bool {
        match &self.kind { Kind::Value(_) | Kind::Object(_) => self.object_base().unwrap().is_running(),
            Kind::Set(set) => crate::native_value_animator::animator_set::AnimatorSet::is_running(set) }
    }
    /// Original pause of this same object.
    pub fn pause(&self) -> Result<(), CallbackFailure> {
        let result:Result<(),CallbackFailure>={
        use crate::native_animator::Animator as _;
        match &self.kind { Kind::Value(_) | Kind::Object(_) => self.object_base().unwrap().pause(),
            Kind::Set(set) => crate::native_value_animator::animator_set::AnimatorSet::pause(set) }
        };
        self.protect(result)
    }
    /// Original resume on the same Looper/AnimationHandler.
    pub fn resume(&self) -> Result<(), CallbackFailure> {
        let result:Result<(),CallbackFailure>={
        use crate::native_animator::Animator as _;
        match &self.kind {
            Kind::Value(value) => value.resume(Some(
                &native_application_abi::SourceLease::Rust(Arc::new(self.clone())))),
            Kind::Object(object) => { let base = object.lock().unwrap().base.clone();
                base.resume(Some(&native_application_abi::SourceLease::Rust(Arc::new(self.clone())))) },
            Kind::Set(set) => crate::native_value_animator::animator_set::AnimatorSet::resume_rooted(set,Some(&native_application_abi::SourceLease::Rust(Arc::new(self.clone())))),
        }
        };
        self.protect(result)
    }
    pub(in crate::native_value_animator) fn pulse(&self, time: i64) -> Result<bool, CallbackFailure> {
        match &self.kind { Kind::Value(_) | Kind::Object(_) => self.object_base().unwrap().pulse_animation_frame(time),
            Kind::Set(set) => crate::native_value_animator::animator_set::AnimatorSet::pulse(set, time) }
    }
    pub(in crate::native_value_animator) fn skip_end(&self, reverse: bool) -> Result<(), CallbackFailure> {
        match &self.kind { Kind::Value(_) | Kind::Object(_) => self.object_base().unwrap().skip_to_end_value(reverse),
            Kind::Set(set) => crate::native_value_animator::animator_set::AnimatorSet::skip_end(set, reverse) }
    }
    pub(in crate::native_value_animator) fn add_end_listener(&self, listener: Arc<crate::native_value_animator::animator_set::AnimationEndListener>) {
        match &self.kind { Kind::Value(_) | Kind::Object(_) => self.object_base().unwrap().add_listener(listener),
            Kind::Set(set) => set.lock().unwrap().add_end_listener(listener) }
    }
    pub(in crate::native_value_animator) fn remove_end_listener(&self, listener: &Arc<crate::native_value_animator::animator_set::AnimationEndListener>) {
        match &self.kind {
            Kind::Value(_) | Kind::Object(_) => { let listener: Arc<dyn crate::native_value_animator::value_animator::AnimatorListener> = listener.clone();
                self.object_base().unwrap().remove_listener(&listener); },
            Kind::Set(set) => set.lock().unwrap().remove_end_listener(listener),
        }
    }
    pub(in crate::native_value_animator) fn add_state_list_listener(&self,listener:Arc<crate::native_value_animator::state_list_animator::Listener>){
        match &self.kind{Kind::Value(_) | Kind::Object(_)=>self.object_base().unwrap().add_listener(listener),
            Kind::Set(set)=>set.lock().unwrap().add_state_list_listener(listener)}
    }
    pub(in crate::native_value_animator) fn remove_state_list_listener(&self,listener:&Arc<crate::native_value_animator::state_list_animator::Listener>){
        match &self.kind{Kind::Value(_) | Kind::Object(_)=>{let listener:Arc<dyn crate::native_value_animator::value_animator::AnimatorListener>=listener.clone();
            self.object_base().unwrap().remove_listener(&listener);},
            Kind::Set(set)=>set.lock().unwrap().remove_state_list_listener(listener)}
    }
    pub(in crate::native_value_animator) fn set_state_list_target(&self,target:Option<Arc<dyn crate::native_value_animator::state_list_animator::StateListAnimatorTarget>>)
        ->Result<(),CallbackFailure>{
        match &self.kind{
            Kind::Value(_) => Ok(()),
            Kind::Object(object)=>ObjectAnimator::set_state_list_target(object,target),
            Kind::Set(set)=>{let children=set.lock().unwrap().children();
                for child in children{child.set_state_list_target(target.clone())?;}Ok(())}
        }
    }
    pub(crate) fn has_base(&self, base: &Arc<crate::native_value_animator::value_animator::ValueAnimator>) -> bool {
        self.object_base().map_or(false, |own| Arc::ptr_eq(&own, base))
    }
    pub(in crate::native_value_animator) fn has_set(&self, other: &Arc<Mutex<crate::native_value_animator::animator_set::AnimatorSet>>) -> bool {
        matches!(&self.kind, Kind::Set(set) if Arc::ptr_eq(set, other))
    }
    /// Original AnimatorSet constructor used by AVD.ensureAnimatorSet.
    pub fn new_set() -> Result<Self, CallbackFailure> {
        Ok(Self::new(Kind::Set(crate::native_value_animator::animator_set::AnimatorSet::new()?)))
    }
    /// Original Animator.clone, distinct from copying this handle/reference.
    pub fn clone_unstarted(&self) -> Self { self.copy_unstarted() }
    /// Original AnimatorSet.play(first).with(next) over the same child allocations.
    pub fn play_together(&self, children: &[Animator]) {
        let Kind::Set(set) = &self.kind else { unreachable!() };
        if !children.is_empty() { set.lock().unwrap().arrange(children, 0); }
    }
    /// Original Builder.with on this same first AnimatorSet node.
    pub fn play_with(&self, first: &Animator, next: &Animator) {
        let Kind::Set(set) = &self.kind else { unreachable!() };
        set.lock().unwrap().play_with(first, next);
    }
    /// Original recursively applied setTarget; ObjectAnimator keeps the same weak allocation.
    pub fn set_target(&self, target: Option<Arc<dyn Any + Send + Sync>>) -> Result<(), CallbackFailure> {
        let result:Result<(),CallbackFailure>=(||{
        match &self.kind {
            Kind::Value(_) => Ok(()),
            Kind::Object(object) => ObjectAnimator::set_target(object, target.as_ref()),
            Kind::Set(set) => {
                let children = set.lock().unwrap().children();
                for child in children { child.set_target(target.clone())?; }
                Ok(())
            },
        }
        })();
        self.protect(result)
    }
    /// Actual weak ObjectAnimator target promotion; no foreign layout/type guessing.
    pub fn object_target(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        match &self.kind {
            Kind::Object(object) => object.lock().unwrap().target.as_ref().and_then(Weak::upgrade),
            Kind::Value(_) | Kind::Set(_) => None,
        }
    }
    /// Original getChildAnimations shallow list copy; None distinguishes ObjectAnimator.
    pub fn child_animations(&self) -> Option<Vec<Animator>> {
        match &self.kind { Kind::Set(set) => {
            let children=set.lock().unwrap().children();
            Some(children.into_iter().map(|child|match &self.state_list_source{
                Some(parent)=>child.with_state_list_source(parent.clone()),None=>child}).collect())
        }, Kind::Value(_) | Kind::Object(_) => None }
    }
    /// Original shouldPlayTogether after the same timing/dependency update.
    pub fn should_play_together(&self) -> Result<bool, CallbackFailure> {
        let Kind::Set(set) = &self.kind else { unreachable!() };
        set.lock().unwrap().should_play_together()
    }
    /// Original total duration; infinite repeat retains the -1 sentinel.
    pub fn total_duration(&self) -> Result<i64, CallbackFailure> {
        match &self.kind {
            Kind::Set(set) => set.lock().unwrap().get_total_duration(),
            Kind::Value(value) => Ok(value.total_duration()),
            Kind::Object(object) => Ok(object.lock().unwrap().base.total_duration()),
        }
    }
    pub(in crate::native_value_animator) fn start_delay(&self) -> i64 {
        match &self.kind { Kind::Set(set) => set.lock().unwrap().start_delay(),
            Kind::Value(value) => value.start_delay(),
            Kind::Object(object) => object.lock().unwrap().base.start_delay() }
    }
    pub(in crate::native_value_animator) fn set_duration(&self, duration: i64) -> Result<(), CallbackFailure> {
        if duration < 0 { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Animators cannot have negative duration: {duration}").to_utf16_vec()))); }
        match &self.kind { Kind::Set(set) => set.lock().unwrap().set_duration(duration),
            Kind::Value(value) => value.set_duration(duration)?,
            Kind::Object(object) => object.lock().unwrap().base.set_duration(duration)? }
        Ok(())
    }
    /// Original getValues array length for the actual ObjectAnimator.
    pub fn property_count(&self) -> usize {
        let Kind::Object(object) = &self.kind else { unreachable!() };
        object.lock().unwrap().values.len()
    }
    /// Original primitive/motion-path getPropertyValues and live source, not an RT-owned clone.
    pub fn property_values(&self, index: usize) -> Result<PropertyValues, CallbackFailure> {
        let Kind::Object(object) = &self.kind else { unreachable!() };
        let object = object.lock().unwrap();
        let value = &object.values[index];
        if let Values::Morph { start, end, .. } = &value.values {
            let start = start.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // RenderThread copies the original endpoints, never the reusable UI evaluator output.
            return Ok(PropertyValues { name: value.name.clone(), value_type: ValueType::Path,
                start: PropertyValue::Path(start.clone()), end: PropertyValue::Path(end.clone()), source: None });
        }
        let source = match &value.values { Values::Floats(values) => matches!(values, PrimitiveValues::Sequence(_)),
            Values::Ints(values) => matches!(values, PrimitiveValues::Sequence(_)),
            Values::FloatKeyframes(values)=>values.len()>2||values.iter().any(|value|value.interpolator.is_some()),
            Values::IntKeyframes(values)=>values.len()>2||values.iter().any(|value|value.interpolator.is_some()),
            Values::Path { .. } => true, Values::Morph { .. } => unreachable!() };
        Ok(PropertyValues { name: value.name.clone(), value_type: value.value_type(),
            start: value.value_at_fraction(0.0)?, end: value.value_at_fraction(1.0)?,
            source: source.then(|| PropertyDataSource { animator: self.clone(), index }) })
    }
    /// Original ObjectAnimator getters used by AVD's createNativeChildAnimator.
    pub fn object_parameters(&self) -> ObjectParameters {
        let Kind::Object(object) = &self.kind else { unreachable!() };
        let object = object.lock().unwrap();
        ObjectParameters { property_name: object.property_name.clone(), duration: object.base.duration(),
            start_delay: object.base.start_delay(), repeat_count: object.base.repeat_count(), repeat_mode: object.base.repeat_mode(),
            interpolator: object.base.interpolator() }
    }
    /// Original same-object identity for AnimatedVectorDrawable.mTargetNameMap.
    pub fn same_object(&self, other: &Self) -> bool {
        match (&self.kind, &other.kind) {
            (Kind::Value(a), Kind::Value(b)) => Arc::ptr_eq(a, b),
            (Kind::Object(a), Kind::Object(b)) => Arc::ptr_eq(a, b),
            (Kind::Set(a), Kind::Set(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    /// Same cached clone/object through a public Animator API lease. The
    /// envelope preserves this clone's original ConstantState reference too.
    pub fn api_reference(&self)->native_application_abi::Reference{
        unsafe { native_application_abi::Reference::from_class_parts(Arc::into_raw(Arc::new(self.clone())).cast(),
            retain_api,release_api, API_REFERENCE_CLASS.identity()) }
    }
    pub(in crate::native_value_animator) unsafe fn set_declared_float_target(&self,target:Option<&crate::native_value_animator::object_abi::FloatProperty<'_>>)
        ->Result<(),CallbackFailure>{
        match &self.kind{
            Kind::Value(_) => Ok(()),
            Kind::Object(object)=>ObjectAnimator::set_declared_float_target(object,target),
            Kind::Set(set)=>{let children=set.lock().unwrap().children();
                for child in children{child.set_declared_float_target(target)?;}Ok(())},
        }
    }
    pub(in crate::native_value_animator) fn copy_unstarted(&self) -> Self {
        let kind = match &self.kind {
            Kind::Value(value) => Kind::Value(value.clone_unstarted()),
            Kind::Object(object) => Kind::Object(ObjectAnimator::bind(
                object.lock().unwrap().clone_unstarted())),
            Kind::Set(set) => Kind::Set(set.lock().unwrap().copy_unstarted()),
        };
        Self {
            kind,
            constant_state: self.constant_state.clone(),
            state_list_source: self.state_list_source.clone(),
        }
    }
    /// Original AnimatedVectorDrawable.updateAnimatorProperty traversal, with target/property
    /// lookup supplied by that same VectorDrawable owner at the original per-holder read point.
    pub fn update_vector_properties(&self,
        lookup: &mut dyn FnMut(Option<&str>) -> Option<&'static dyn AnimatorProperty>,
        ignore_invalid: bool) -> Result<(), CallbackFailure> {
        match &self.kind {
            Kind::Set(set) => {
                let children = set.lock().unwrap().children();
                for child in children { child.update_vector_properties(lookup, ignore_invalid)?; }
            },
            Kind::Value(_) => (),
            Kind::Object(object) => {
                let count = object.lock().unwrap().values.len();
                for index in 0..count {
                    let (name, actual) = { let object = object.lock().unwrap();
                        (object.values[index].name.clone(), object.values[index].value_type()) };
                    // No ObjectAnimator field lock spans the original Vector owner call.
                    if let Some(property) = lookup(name.as_deref()) {
                        let expected = property.value_type();
                        if expected == actual { object.lock().unwrap().values[index].property = Some(property); }
                        else if !ignore_invalid {
                            return Err(runtime(&format!("Wrong valueType for Property: {}.  Expected type: {}. Actual type defined in resources: {}",
                                name.as_deref().unwrap_or("null"), expected.class_text(), actual.class_text())));
                        }
                    }
                }
            }
        }
        Ok(())
    }
    /// Original configuration mask, including the AnimatorSet child list.
    pub fn changing_configurations(&self) -> u32 { match &self.kind {
        Kind::Value(value) => value.changing_configurations(),
        Kind::Object(object) => object.lock().unwrap().changing_configurations,
        Kind::Set(set) => set.lock().unwrap().configurations() } }
    fn append_configurations(&self, flags: u32) {
        match &self.kind {
            Kind::Value(value) => value.append_configurations(flags),
            Kind::Object(object) => object.lock().unwrap().changing_configurations |= flags,
            Kind::Set(set) => set.lock().unwrap().changing_configurations |= flags,
        }
    }
}

// API: M:android.animation.AnimatorInflater#loadAnimator(android.content.Context,int)
unsafe extern "C" fn retain_api(data:*const std::ffi::c_void){Arc::increment_strong_count(data.cast::<Animator>());}
// API: M:android.animation.AnimatorInflater#loadAnimator(android.content.Context,int)
unsafe extern "C" fn release_api(data:*const std::ffi::c_void){drop(Arc::from_raw(data.cast::<Animator>()));}
pub(in crate::native_value_animator) unsafe fn from_api_reference(value:&native_application_abi::Reference)->Option<Animator>{
    if !value.has_class(API_REFERENCE_CLASS.identity()){return None;}
    Some((*value.as_ptr().cast::<Animator>()).clone())
}
/// The original Animator.setTarget(Object) with a finite same-class declaration,
/// not an APP evaluator or a replacement ObjectAnimator allocation.
/// # Safety
/// Same issued Animator/weak target/code; callbacks are non-unwinding on the
/// constructing Looper. The original caller keeps its complete source to RETURN.
// API: M:android.animation.Animator#setTarget(Object)
#[no_mangle]
pub unsafe extern "C" fn native_animator_sdk_set_float_target(value:*const native_application_abi::Reference,
    target:*const crate::native_value_animator::object_abi::FloatProperty<'_>)->*mut std::ffi::c_void{
    let result=(||{
        let input=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let animator=from_api_reference(input).ok_or_else(||unported("Animator target reference has an unpaired issuer"))?;
        animator.set_declared_float_target(target.as_ref())
    })();
    result
        .err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original Animator.ConstantState prototype. The prototype has no owning back-edge; each
/// returned clone retains this exact state, preserving weak-cache lifetime without a Rust cycle.
pub struct AnimatorConstantState { prototype: Animator, changes: u32 }
impl AnimatorConstantState {
    /// Original ConstantState.newInstance performs deep Animator.clone, not a shared animator.
    pub fn new_instance(self: &Arc<Self>) -> Animator {
        let mut value = self.prototype.copy_unstarted();
        value.constant_state = Some(self.clone());
        value
    }
    /// ConfigurationBoundResourceCache's original invalidation input.
    pub fn changing_configurations(&self) -> u32 { self.changes }
}

/// One original ResourcesImpl Animator cache, owned by that ResourcesImpl rather than Drawable.
pub type AnimatorCache = native_framework_resources::themed_resource_cache::ThemedResourceCache<
    Vec<(u32, bool)>, Weak<AnimatorConstantState>>;

/// Narrow same-platform original Resources/Theme overload. The real Resources owner captures
/// its cache and retains its two SDK object views; no alternate resource state is held here.
pub trait AnimatorResourceAccess {
    /// Same original ResourcesImpl.getAnimatorCache receiver.
    fn animator_cache(&self) -> Arc<AnimatorCache>;
    /// Original current Theme key (null stays the null-themed group).
    fn theme_key(&self) -> Option<Vec<(u32, bool)>>;
    /// Same original Resources object, not its Impl or copied paths.
    fn resources(&self) -> Resources;
    /// Same nullable original Theme object.
    fn theme(&self) -> Option<Theme>;
    /// Original Resources.getValue changing configurations under AnimatorInflater.sTmpTypedValue.
    fn changing_configurations(&self, id: u32) -> Result<u32, CallbackFailure>;
}

/// Original ResourcesImpl's separate StateListAnimator weak ConstantState cache.
pub type StateListAnimatorCache = native_framework_resources::themed_resource_cache::ThemedResourceCache<
    Vec<(u32,bool)>, Weak<crate::native_value_animator::state_list_animator::StateListAnimatorConstantState>>;
/// Same Resources/Theme context and original raw AttributeSet metadata.
pub trait StateListAnimatorResourceAccess: AnimatorResourceAccess {
    /// Same ResourcesImpl.getStateListAnimatorCache receiver, captured before Theme.
    fn state_list_animator_cache(&self)->Arc<StateListAnimatorCache>;
    /// Actual same XmlBlock.Parser attributes, including remapped name resource IDs.
    fn state_list_attributes(&self,parser:&XmlResourceParser)
        ->Result<Vec<native_framework_resources::CompiledXmlAttribute>,CallbackFailure>;
}
#[derive(Clone,Copy)]
struct ParseResource { id:u32, state_list:bool }

/// Original loadStateListAnimator cache hit/miss, parser close, and fresh clone return.
/// No target, Looper or AnimationHandler is created during resource construction.
pub fn load_state_list_animator(access:&dyn StateListAnimatorResourceAccess,id:u32)
    ->Result<Option<Arc<crate::native_value_animator::state_list_animator::StateListAnimator>>,CallbackFailure>{
    use crate::native_value_animator::state_list_animator::{StateListAnimator,StateListAnimatorConstantState};
    let cache=access.state_list_animator_cache();let theme_key=access.theme_key();
    if let Some(state)=cache.get(i64::from(id as i32),theme_key.as_ref(),Weak::upgrade){
        return state.new_instance().map(Some);
    }
    let generation=cache.generation();let resources=access.resources();let theme=access.theme();
    let mut parser=resources.animation(id).map_err(resource_failure)?;
    let result=(||{
        let animator=StateListAnimator::new();
        let context=ParseResource{id,state_list:true};
        loop{
            let event=next_value_event(&mut parser,context)?;
            if event.event_type==1||event.event_type==3{break;}
            if event.event_type!=2||event.name.as_deref()!=Some("item"){continue;}
            let attributes = access.state_list_attributes(&parser)?;
            let mut specs = Vec::with_capacity(attributes.len());
            let mut child=None;
            for attribute in attributes{
                let name=attribute.name_resource_id;
                if name==0x010101cd { // original android.R.attr.animation
                    let id=if attribute.data_type==1{attribute.data}else{0};
                    child=load_animator(access,id,1.0)?;
                }else{
                    let name=name as i32;
                    specs.push(if attribute.boolean_value(false){name}else{name.wrapping_neg()});
                }
            }
            if child.is_none(){child=parse(&resources,theme.as_ref(),&mut parser,1.0,None,0,event.depth,context)?;}
            let child = child.ok_or_else(|| fresh_exception(native_throwable_text_abi::Description::utf8(
                "android.content.res.Resources$NotFoundException", Some("animation state item must have a valid animation")),
                native_throwable_text_abi::CatchMembership::Other, None))?;
            animator.add_state(Arc::new(Mutex::new(specs)),child)?;
        }
        animator.append_changing_configurations(access.changing_configurations(id)?);
        let state=StateListAnimatorConstantState::new(animator);
        let current_theme_key=access.theme_key();
        cache.put(i64::from(id as i32),current_theme_key.as_ref(),generation,true,||Arc::downgrade(&state));
        state.new_instance().map(Some)
    })();
    parser.close();
    result
}

/// Original loadAnimator(Resources,Theme,id,pathErrorScale), through the one same-Impl cache.
/// Loads set and ObjectAnimator resources, including path morphs, scalar values and motion paths.
pub fn load_animator<A: AnimatorResourceAccess + ?Sized>(access: &A, id: u32, scale: f32)
    -> Result<Option<Animator>, CallbackFailure> {
    let cache = access.animator_cache();
    let theme_key = access.theme_key();
    if let Some(state) = cache.get(i64::from(id as i32), theme_key.as_ref(), Weak::upgrade) {
        return Ok(Some(state.new_instance()));
    }
    let generation = cache.generation();
    let resources = access.resources();
    let theme = access.theme();
    let mut parser = resources.animation(id).map_err(resource_failure)?;
    let result = (|| {
        let mut animator = parse(&resources, theme.as_ref(), &mut parser, scale, None, 0, 0, ParseResource { id, state_list:false })?;
        if let Some(animator) = animator.as_mut() {
            animator.append_configurations(access.changing_configurations(id)?);
            let state = Arc::new(AnimatorConstantState {
                changes: animator.changing_configurations(), prototype: animator.clone() });
            cache.put(i64::from(id as i32), theme_key.as_ref(), generation, true, || Arc::downgrade(&state));
            *animator = state.new_instance();
        }
        Ok(animator)
    })();
    // The original same Cursor closes after all success/error conversions, not by cache Drop.
    parser.close();
    result
}

// Keep AnimatorInflater's original recursive inputs at the same parsing boundary.
#[allow(clippy::too_many_arguments)]
fn parse(resources: &Resources, theme: Option<&Theme>, parser: &mut XmlResourceParser,
    scale: f32, parent: Option<&Arc<Mutex<crate::native_value_animator::animator_set::AnimatorSet>>>,
    ordering: i32, depth: i32, id: ParseResource)
    -> Result<Option<Animator>, CallbackFailure> {
    let mut animator:Option<Animator> = None;
    let mut children = Vec::new();
    loop {
        let event = parser.next_event_typed().map_err(|error| match error {
            ClassifiedXmlResourceError::Parser(original) => parser_not_found(id, resource_failure(original)),
            ClassifiedXmlResourceError::Resource(original) => resource_failure(original),
        })?;
        if event.event_type == 1 || (event.event_type == 3 && event.depth <= depth) { break; }
        if event.event_type != 2 { continue; }
        if event.name.as_deref()==Some("propertyValuesHolder"){
            let values=load_values(resources,theme,parser,id)?;
            if let (Some(values), Some(animator)) = (values, animator.as_ref()) {
                match &animator.kind {
                    Kind::Value(value) => value.set_value_holders(values),
                    Kind::Object(object) => {
                        let (base, retired) = {
                            let mut object = object.lock().unwrap();
                            (object.base.clone(), std::mem::replace(&mut object.values, values))
                        };
                        base.reset_initialized();
                        drop(retired);
                    }
                    Kind::Set(_) => (),
                }
            }
            continue;
        }
        let value = match event.name.as_deref() {
            Some("objectAnimator") => object(resources, theme, parser, scale)?,
            Some("animator") => value_animator(resources, theme, parser)?,
            Some("set") => {
                let set = crate::native_value_animator::animator_set::AnimatorSet::new()?;
                let array = Array::obtain(resources, theme, parser, &r::ANIMATORSET)?;
                let configurations = array.configurations()?;
                set.lock().unwrap().changing_configurations |= configurations;
                let ordering = array.int(r::ANIMATORSET_ORDERING, 0)?;
                parse(resources, theme, parser, scale, Some(&set), ordering, event.depth, id)?;
                drop(array);
                Animator::new(Kind::Set(set))
            }
            Some(name) => return Err(runtime(&format!("Unknown animator name: {name}"))),
            None => return Err(native_throwable_sdk::null_pointer_failure()),
        };
        if parent.is_some() { children.push(value.clone()); }
        animator = Some(value);
    }
    if let Some(parent) = parent {
        // The original nullable child list is not constructed until a non-PVH child exists.
        if !children.is_empty() { parent.lock().unwrap().arrange(&children, ordering); }
    }
    Ok(animator)
}

fn next_value_event(parser:&mut XmlResourceParser,id:ParseResource)
    ->Result<native_system_resources_client::XmlResourceEvent,CallbackFailure>{
    parser.next_event_typed().map_err(|error|match error{
        ClassifiedXmlResourceError::Parser(original)=>parser_not_found(id,resource_failure(original)),
        ClassifiedXmlResourceError::Resource(original)=>resource_failure(original),
    })
}
fn value_holder(array: &Array, name: Option<String>, value_type: i32, from: usize, to: usize)
    -> Result<Option<PropertyValuesHolder>, CallbackFailure> {
    let types = [array.peek_type(from)?, array.peek_type(to)?];
    if types.iter().all(Option::is_none) { return Ok(None); }
    let value_type = if value_type == 4 { infer_value_type(types) } else { value_type };
    let mut holder = match value_type {
        0 => {
            let [start, end] = types;
            let start = start.map(|kind| array.float_value(from, kind)).transpose()?;
            let end = end.map(|kind| array.float_value(to, kind)).transpose()?;
            PropertyValuesHolder::float_values(name, PrimitiveValues::from_attributes(start, end))
        }
        2 => {
            let from = array.string_units(from)?;
            let to = array.string_units(to)?;
            let parse = |value| PathData::parse(Some(value)).map_err(PathParserError::into_failure);
            let from_data = from.as_deref().map(parse).transpose()?;
            let to_data = to.as_deref().map(parse).transpose()?;
            let (start, end) = match (from_data, to_data) {
                (Some(start), Some(end)) => {
                    if !native_path_parser::can_morph(&start, &end) {
                        let mut message = " Can't morph from ".to_utf16_vec();
                        message.extend(from.unwrap());
                        message.extend(" to ".encode_utf16());
                        message.extend(to.unwrap());
                        return Err(inflate(&message));
                    }
                    (Some(Arc::new(Mutex::new(start))), end)
                }
                (Some(end), None) | (None, Some(end)) => (None, end),
                (None, None) => return Ok(None),
            };
            let read_start = start.is_none();
            let evaluator = PathData::new().map_err(PathParserError::into_failure)?;
            return Ok(Some(PropertyValuesHolder { name, values: Values::Morph {
                start, end: Arc::new(Mutex::new(end)), read_start,
            }, property: None, animated_value: PropertyValue::Path(Arc::new(Mutex::new(evaluator))),
                argb_evaluator: false }));
        }
        _ => {
            let [start, end] = types;
            let start = start.map(|kind| array.int_value(from, kind)).transpose()?;
            let end = end.map(|kind| array.int_value(to, kind)).transpose()?;
            PropertyValuesHolder::int_values(name, PrimitiveValues::from_attributes(start, end))
        }
    };
    holder.argb_evaluator = value_type == 3;
    Ok(Some(holder))
}

fn infer_value_type<const N: usize>(types: [Option<u32>; N]) -> i32 {
    if types.into_iter().flatten().any(|kind| (28..=31).contains(&kind)) { 3 } else { 0 }
}

// loadPvh leaves its closing tag current. loadValues advances to the next holder.
fn load_values(resources: &Resources, theme: Option<&Theme>, parser: &mut XmlResourceParser,
    id: ParseResource) -> Result<Option<Vec<PropertyValuesHolder>>, CallbackFailure> {
    let mut holders = Vec::new();
    let mut holder_start = true;
    loop {
        if holder_start {
            let array = Array::obtain(resources, theme, parser, &r::PROPERTYVALUESHOLDER)?;
            let name = array.string(r::PROPERTYVALUESHOLDER_PROPERTYNAME)?;
            let value_type = array.int(r::PROPERTYVALUESHOLDER_VALUETYPE, 4)?;
            let holder = match load_pvh(resources, theme, parser, name.clone(), value_type, id)? {
                Some(holder) => Some(holder),
                None => value_holder(&array, name, value_type, r::PROPERTYVALUESHOLDER_VALUEFROM,
                    r::PROPERTYVALUESHOLDER_VALUETO)?,
            };
            if let Some(holder) = holder { holders.push(holder); }
            drop(array);
        }
        let event = next_value_event(parser, id)?;
        if event.event_type == 3 || event.event_type == 1 { break; }
        holder_start = event.event_type == 2 && event.name.as_deref() == Some("propertyValuesHolder");
    }
    Ok((!holders.is_empty()).then_some(holders))
}

fn load_pvh(resources: &Resources, theme: Option<&Theme>, parser: &mut XmlResourceParser,
    name: Option<String>, mut value_type: i32, id: ParseResource)
    -> Result<Option<PropertyValuesHolder>, CallbackFailure> {
    let mut floats = Vec::new();
    let mut ints = Vec::new();
    loop {
        let event = next_value_event(parser, id)?;
        if event.event_type == 3 || event.event_type == 1 { break; }
        if event.name.as_deref() != Some("keyframe") { continue; }
        if value_type == 4 {
            let inference = Array::obtain(resources, theme, parser, &r::KEYFRAME)?;
            value_type = infer_value_type([inference.peek_type(r::KEYFRAME_VALUE)?]);
        }
        let array = Array::obtain(resources, theme, parser, &r::KEYFRAME)?;
        let fraction = array.float(r::KEYFRAME_FRACTION, -1.0)?;
        let present = array.peek_type(r::KEYFRAME_VALUE)?.is_some();
        let float = (present && value_type == 0)
            .then(|| array.float(r::KEYFRAME_VALUE, 0.0)).transpose()?;
        let int = (present && matches!(value_type, 1 | 3))
            .then(|| array.int(r::KEYFRAME_VALUE, 0)).transpose()?;
        let has_frame = !present || float.is_some() || int.is_some();
        let interpolator_id = array.resource_id(r::KEYFRAME_INTERPOLATOR, 0)?;
        let interpolator = if interpolator_id > 0 {
            let result = crate::native_animation_utils_interpolator_client::load_interpolator_for_resources(
                resources, theme, interpolator_id as u32)?;
            // AOSP calls setInterpolator on its nullable frame for an unsupported explicit type.
            if !has_frame { return Err(native_throwable_sdk::null_pointer_failure()); }
            result
        } else {
            None
        };
        drop(array);
        if has_frame {
            if value_type == 0 {
                floats.push(Keyframe { fraction, value: float, value_set_on_start: false, interpolator });
            } else {
                ints.push(Keyframe { fraction, value: int, value_set_on_start: false, interpolator });
            }
        }
        // Consume this keyframe's closing tag before looking for the next sibling.
        next_value_event(parser, id)?;
    }
    let (values, animated_value) = if !floats.is_empty() {
        normalize_keyframes(&mut floats);
        (Values::FloatKeyframes(floats), PropertyValue::Float(0.0))
    } else if !ints.is_empty() {
        normalize_keyframes(&mut ints);
        (Values::IntKeyframes(ints), PropertyValue::Int(0))
    } else {
        return Ok(None);
    };
    Ok(Some(PropertyValuesHolder {
        name, values, property: None, animated_value, argb_evaluator: value_type == 3,
    }))
}

fn normalize_keyframes<T>(frames: &mut Vec<Keyframe<T>>) {
    let last = frames.last_mut().expect("nonempty keyframes");
    if last.fraction < 0.0 {
        last.fraction = 1.0;
    } else if last.fraction < 1.0 {
        frames.push(Keyframe::missing(1.0));
    }
    if frames[0].fraction < 0.0 {
        frames[0].fraction = 0.0;
    } else if frames[0].fraction != 0.0 {
        frames.insert(0, Keyframe::missing(0.0));
    }
    let count = frames.len();
    for index in 0..count {
        if frames[index].fraction < 0.0 {
            if index == 0 { frames[index].fraction = 0.0; }
            else if index == count - 1 { frames[index].fraction = 1.0; }
            else {
                let end = (index + 1..count - 1).find(|&at| frames[at].fraction >= 0.0)
                    .unwrap_or(count - 1) - 1;
                let gap = frames[end + 1].fraction - frames[index - 1].fraction;
                let increment = gap / (end - index + 2) as f32;
                for at in index..=end {
                    frames[at].fraction = frames[at - 1].fraction + increment;
                }
            }
        }
    }
}

fn animator_parameters(base: &ValueAnimator, array: &Array,
    set_holder: impl FnOnce(PropertyValuesHolder)) -> Result<i32, CallbackFailure> {
    let duration = array.int(r::ANIMATOR_DURATION, 300)? as i64;
    let delay = array.int(r::ANIMATOR_STARTOFFSET, 0)? as i64;
    let mut value_type = array.int(r::ANIMATOR_VALUETYPE, 4)?;
    if value_type == 4 {
        value_type = infer_value_type([array.peek_type(r::ANIMATOR_VALUEFROM)?,
            array.peek_type(r::ANIMATOR_VALUETO)?]);
    }
    if let Some(holder) = value_holder(array, Some(String::new()), value_type,
        r::ANIMATOR_VALUEFROM, r::ANIMATOR_VALUETO)? {
        set_holder(holder);
    }
    base.set_duration(duration)?;
    base.set_start_delay(delay);
    if array.has_value(r::ANIMATOR_REPEATCOUNT)? { base.set_repeat_count(array.int(r::ANIMATOR_REPEATCOUNT, 0)?); }
    if array.has_value(r::ANIMATOR_REPEATMODE)? { base.set_repeat_mode(array.int(r::ANIMATOR_REPEATMODE, 1)?); }
    Ok(value_type)
}

fn animator_interpolator(resources: &Resources, theme: Option<&Theme>, array: &Array,
    base: &ValueAnimator) -> Result<u32, CallbackFailure> {
    let id = array.resource_id(r::ANIMATOR_INTERPOLATOR, 0)?;
    if id <= 0 { return Ok(0); }
    let interpolator = crate::native_animation_utils_interpolator_client::load_interpolator_for_resources(
        resources, theme, id as u32)?;
    let changes = interpolator.as_ref().map_or(0, |value| value.changing_configurations());
    base.set_shared_interpolator(interpolator);
    Ok(changes)
}

fn value_animator(resources: &Resources, theme: Option<&Theme>, parser: &mut XmlResourceParser)
    -> Result<Animator, CallbackFailure> {
    // The plain constructor creates its ValueAnimator after obtaining the attributes.
    let array = Array::obtain(resources, theme, parser, &r::ANIMATOR)?;
    let value = ValueAnimator::new();
    value.append_configurations(array.configurations()?);
    animator_parameters(&value, &array, |holder| value.set_value_holder(holder))?;
    value.append_configurations(animator_interpolator(resources, theme, &array, &value)?);
    drop(array);
    Ok(Animator::from_value(value))
}

fn object(resources: &Resources, theme: Option<&Theme>, parser: &mut XmlResourceParser,
    scale: f32) -> Result<Animator, CallbackFailure> {
    // new ObjectAnimator, including ValueAnimator class initialization, is before both arrays.
    let mut animator = ObjectAnimator::new();
    let array = Array::obtain(resources, theme, parser, &r::ANIMATOR)?;
    let properties = Array::obtain(resources, theme, parser, &r::PROPERTYANIMATOR)?;
    animator.changing_configurations |= properties.configurations()?;
    animator.changing_configurations |= array.configurations()?;
    let value_type = animator_parameters(&animator.base, &array, |holder| animator.values.push(holder))?;
    let path_data = properties.string_units(r::PROPERTYANIMATOR_PATHDATA)?;
    if let Some(path_data) = path_data {
        let x = properties.string(r::PROPERTYANIMATOR_PROPERTYXNAME)?;
        let y = properties.string(r::PROPERTYANIMATOR_PROPERTYYNAME)?;
        if x.is_none() && y.is_none() {
            let mut message = parser.position_description()?.unwrap_or_else(|| "null".to_utf16_vec());
            message.extend(" propertyXName or propertyYName is needed for PathData".encode_utf16());
            return Err(inflate(&message));
        }
        let path = crate::native_path_parser::create_path_from_path_data(Some(&path_data))
            .map_err(crate::native_path_parser::PathParserError::into_failure)?;
        if path.is_empty() { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"The path must not be null or empty".to_utf16_vec()))); }
        let data = Arc::new(path.approximate(0.5 * scale));
        animator.values.clear(); // original setValues replaces the previous scalar holders.
        let kind = if value_type == 0 { ValueType::Float } else { ValueType::Int };
        for (name, axis) in [(x, 1), (y, 2)] {
            if let Some(name) = name { animator.values.push(PropertyValuesHolder {
                name: Some(name), values: Values::Path { data: data.clone(), axis, kind }, property: None,
                animated_value: match kind { ValueType::Int => PropertyValue::Int(0),
                    _ => PropertyValue::Float(0.0) }, argb_evaluator: false }); }
        }
    } else {
        animator.property_name = properties.string(r::PROPERTYANIMATOR_PROPERTYNAME)?;
        if let Some(holder) = animator.values.first_mut() {
            holder.name = animator.property_name.clone();
        }
    }
    animator.changing_configurations |= animator_interpolator(resources, theme, &array, &animator.base)?;
    drop(array);
    drop(properties);
    Ok(Animator::from_object(ObjectAnimator::bind(animator)))
}

#[cfg(not(native_framework_libcore))]
enum Array { Themed(ThemedTypedArray), Unthemed(UnthemedTypedArray) }
#[cfg(not(native_framework_libcore))]
impl Array {
    fn obtain(resources: &Resources, theme: Option<&Theme>, parser: &mut XmlResourceParser,
        attrs: &[u32]) -> Result<Self, CallbackFailure> {
        if let Some(theme) = theme { theme.obtain_styled_attributes_xml_classified(parser, attrs, 0, 0)
            .map(Self::Themed) }
        else { resources.obtain_attributes(parser, attrs).map(Self::Unthemed) }
    }
    fn configurations(&self) -> Result<u32, CallbackFailure> { match self {
        Self::Themed(array) => array.get_changing_configurations_classified(),
        Self::Unthemed(array) => array.get_changing_configurations() } }
    fn int(&self, index: usize, fallback: i32) -> Result<i32, CallbackFailure> { match self {
        Self::Themed(array) => array.get_int(index, fallback),
        Self::Unthemed(array) => array.get_int_classified(index, fallback) } }
    fn has_value(&self, index: usize) -> Result<bool, CallbackFailure> { match self {
        Self::Themed(array) => array.has_value_classified(index),
        Self::Unthemed(array) => array.has_value(index) } }
    fn peek_type(&self, index: usize) -> Result<Option<u32>, CallbackFailure> { match self {
        Self::Themed(array) => if array.peek_value_is_some(index)? { array.get_type(index).map(Some) } else { Ok(None) },
        Self::Unthemed(array) => array.get_type_classified(index).map(|kind| (kind != 0).then_some(kind as u32)) } }
    fn float_value(&self, index: usize, kind: u32) -> Result<f32, CallbackFailure> { match self {
        Self::Themed(array) => if kind == 5 { array.get_dimension_classified(index, 0.0) }
            else { array.get_float_classified(index, 0.0) },
        Self::Unthemed(array) => if kind == 5 { Err(unported("unthemed AnimatorInflater dimension holder is not attached")) }
            else { array.get_float_classified(index, 0.0) } } }
    fn float(&self,index:usize,fallback:f32)->Result<f32,CallbackFailure>{match self{
        Self::Themed(array)=>array.get_float_classified(index,fallback),
        Self::Unthemed(array)=>array.get_float_classified(index,fallback),
    }}
    fn int_value(&self, index: usize, kind: u32) -> Result<i32, CallbackFailure> {
        if kind == 5 { return self.float_value(index, kind).map(|value| value as i32); }
        if (28..=31).contains(&kind) {
            return match self {
                Self::Themed(array) => array.get_color(index, 0),
                Self::Unthemed(array) => array.peek_value_data(index).map(Option::unwrap_or_default),
            };
        }
        self.int(index, 0)
    }
    fn string(&self, index: usize) -> Result<Option<String>, CallbackFailure> { match self {
        Self::Themed(array) => array.get_string_classified(index),
        Self::Unthemed(array) => array.get_string_classified(index) } }
    fn string_units(&self, index: usize) -> Result<Option<Vec<u16>>, CallbackFailure> {
        match self {
            Self::Themed(array) => array.get_string_units_classified(index),
            Self::Unthemed(array) => array.get_string_units_classified(index),
        }
    }
    fn resource_id(&self, index: usize, fallback: i32) -> Result<i32, CallbackFailure> { match self {
        Self::Themed(array) => array.get_resource_id_classified(index, fallback),
        Self::Unthemed(array) => array.get_resource_id_classified(index, fallback) } }
}

fn resource_failure(mut error: native_resources_read_abi::ResourceReadError) -> CallbackFailure {
    match error.original.take() { Some(original) => native_binder_failure_sdk::status_to_callback_failure(
        binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error) }
}
#[derive(Debug)]
struct Unported(String);
impl std::fmt::Display for Unported { fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.write_str(&self.0) } }
impl std::error::Error for Unported {}
fn unported(message: &str) -> CallbackFailure { diagnostic(message.to_owned()) }
fn diagnostic(message: String) -> CallbackFailure { CallbackFailure::new(Unported(message)) }
fn runtime(message: &str) -> CallbackFailure { native_throwable_sdk::runtime_exception_message(Some(
    &message.to_utf16_vec())) }
fn inflate(message: &[u16]) -> CallbackFailure {
    fresh_exception(native_throwable_text_abi::Description::utf16("android.view.InflateException", Some(message)),
        native_throwable_text_abi::CatchMembership::InflateException, None)
}
fn parser_not_found(resource: ParseResource, original: CallbackFailure) -> CallbackFailure {
    let id=resource.id;
    let kind=if resource.state_list {"state list animator"}else{"animation"};
    let cause = native_throwable_sdk::retained_cause(&original)
        .expect("classified BAD_DOCUMENT has the resident original XmlPullParserException");
    let description = native_throwable_text_abi::Description::utf8("android.content.res.Resources$NotFoundException",
        Some(&format!("Can't load {kind} resource ID #0x{id:x}")));
    fresh_exception(description, native_throwable_text_abi::CatchMembership::Other, Some(cause))
}
fn fresh_exception(description: native_throwable_text_abi::Description,
    membership: native_throwable_text_abi::CatchMembership, cause: Option<native_throwable_print_abi::Cause>) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, caused, BorrowedException, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let description = description.with_catch_membership(membership).with_parcel_exception_code(0);
    let (data, retain, release, readout) = unsafe { if let Some(cause) = cause {
        let data = caused::native_throwable_caused_create(description, native_stack_trace_capture(), cause);
        (data, caused::native_throwable_caused_retain as unsafe extern "C" fn(*mut std::ffi::c_void),
            caused::native_throwable_caused_release as unsafe extern "C" fn(*mut std::ffi::c_void),
            LocalExceptionReadout { print_no_args: None, describe: Some(caused::native_throwable_caused_describe_utf8),
                print_stack: Some(caused::native_throwable_caused_print), leaf_view: None,
                root_view: Some(caused::native_throwable_caused_root_view), get_cause: Some(caused::native_throwable_caused_get_cause),
                runtime_exception: true, java_error: false, thread_death: false, unknown_host: false, dead_system: false })
    } else {
        let data = leaf::native_throwable_leaf_create(description, native_stack_trace_capture());
        (data, leaf::native_throwable_leaf_retain as unsafe extern "C" fn(*mut std::ffi::c_void),
            leaf::native_throwable_leaf_release as unsafe extern "C" fn(*mut std::ffi::c_void),
            LocalExceptionReadout { print_no_args: None, describe: Some(leaf::native_throwable_leaf_describe_utf8),
                print_stack: Some(leaf::native_throwable_leaf_print), leaf_view: Some(leaf::native_throwable_leaf_view),
                root_view: None, get_cause: None, runtime_exception: true, java_error: false,
                thread_death: false, unknown_host: false, dead_system: false })
    } };
    unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data, retain, release,
            readout: BorrowedException { context: data, operations: readout } }, failure: std::ptr::null_mut() }) }
}

static API_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
