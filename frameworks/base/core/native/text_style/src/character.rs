// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::native_text_style::{CharacterStyle, MetricAffectingSpan};
use native_handler_runtime::CallbackFailure;
use crate::native_text_paint::TextPaint;
use native_typeface_client::Typeface;
use std::sync::Arc;
use crate::native_spannable::{Span, SpanObject};

macro_rules! metric_span {
    ($($class:ty),+ $(,)?) => { $(
        impl crate::native_spannable::SpanObject for $class {
            fn as_any(&self) -> &dyn std::any::Any { self }
            fn character_style(&self) -> Option<&dyn CharacterStyle> { Some(self) }
            fn metric_affecting_span(&self) -> Option<&dyn MetricAffectingSpan> { Some(self) }
            fn update_layout(&self) -> bool { true }
            fn update_appearance(&self) -> bool { true }
            fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> {
                <Self as CharacterStyle>::parcelable_span(self)
            }
        }
    )+ };
}
macro_rules! appearance_span {
    ($($class:ty),+ $(,)?) => { $(
        impl crate::native_spannable::SpanObject for $class {
            fn as_any(&self) -> &dyn std::any::Any { self }
            fn character_style(&self) -> Option<&dyn CharacterStyle> { Some(self) }
            fn update_appearance(&self) -> bool { true }
            fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> {
                <Self as CharacterStyle>::parcelable_span(self)
            }
        }
    )+ };
}

/// Original StyleSpan: styles accumulate, and fake flags are only set when needed.
pub struct StyleSpan { style: i32, adjustment: i32 }
impl StyleSpan {
    /// Original two-field constructor, without validation of annotated style values.
    pub fn new(style: i32, adjustment: i32) -> Arc<Self> {
        Arc::new(Self { style, adjustment })
    }
    /// Original one-argument overload uses FONT_WEIGHT_ADJUSTMENT_UNDEFINED.
    pub fn from_style(style: i32) -> Arc<Self> { Self::new(style, i32::MAX) }
    /// Original getStyle.
    pub fn style(&self) -> i32 { self.style }
    /// Original getFontWeightAdjustment.
    pub fn font_weight_adjustment(&self) -> i32 { self.adjustment }
    fn apply(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        let old = paint.paint.typeface();
        let wanted = old.as_ref().map_or(0, Typeface::style) | self.style;
        let mut face = match old.as_ref() {
            None => Typeface::default_from_style(wanted)?,
            Some(old) => Typeface::create_from_typeface(Some(old), wanted)?,
        };
        if self.style & 1 != 0 && self.adjustment != 0 && self.adjustment != i32::MAX {
            let weight = face.weight().wrapping_add(self.adjustment).clamp(1, 1000);
            face = Typeface::create_with_weight(Some(&face), weight, wanted & 2 != 0)?;
        }
        let fake = wanted & !face.style();
        if fake & 1 != 0 { paint.paint.set_fake_bold_text(true); }
        if fake & 2 != 0 { paint.paint.set_text_skew_x(-0.25); }
        paint.paint.set_typeface(Some(&face)).map(|_| ())
    }
}
impl CharacterStyle for StyleSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        self.apply(paint)
    }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}
impl MetricAffectingSpan for StyleSpan {
    fn update_measure_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        self.apply(paint)
    }
    fn as_character_style(&self) -> &dyn CharacterStyle { self }
}

/// Original TypefaceSpan keeps either the nullable family or same Typeface object.
pub struct TypefaceSpan { family: Option<Arc<Vec<u16>>>, typeface: Option<Typeface> }
impl TypefaceSpan {
    /// Original String constructor, including its actual null-family no-op semantics.
    pub fn from_family(family: Option<Arc<Vec<u16>>>) -> Arc<Self> {
        Arc::new(Self { family, typeface: None })
    }
    /// Original Typeface overload; its annotation does not add a null check.
    pub fn from_typeface(typeface: Option<Typeface>) -> Arc<Self> {
        Arc::new(Self { family: None, typeface })
    }
    /// Original getFamily.
    pub fn family(&self) -> Option<&[u16]> { self.family.as_ref().map(|family| family.as_slice()) }
    /// Same original String allocation for the public getFamily result.
    pub fn family_value(&self) -> Option<Arc<Vec<u16>>> { self.family.clone() }
    /// Original getTypeface retains the same original object.
    pub fn typeface(&self) -> Option<Typeface> { self.typeface.clone() }
    fn apply(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        if let Some(face) = self.typeface.as_ref() { return paint.paint.set_typeface(Some(face)).map(|_| ()); }
        if let Some(family) = self.family.as_ref() {
            let style = paint.paint.typeface().as_ref().map_or(0, Typeface::style);
            let face = Typeface::create(Some(family), style)?;
            let fake = style & !face.style();
            if fake & 1 != 0 { paint.paint.set_fake_bold_text(true); }
            if fake & 2 != 0 { paint.paint.set_text_skew_x(-0.25); }
            paint.paint.set_typeface(Some(&face))?;
        }
        Ok(())
    }
}
impl CharacterStyle for TypefaceSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint) }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}
impl MetricAffectingSpan for TypefaceSpan {
    fn update_measure_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint) }
    fn as_character_style(&self) -> &dyn CharacterStyle { self }
}

/// Original RelativeSizeSpan, including unvalidated negative/NaN proportions.
pub struct RelativeSizeSpan { proportion: f32 }
impl RelativeSizeSpan {
    /// Original field assignment.
    pub fn new(proportion: f32) -> Arc<Self> { Arc::new(Self { proportion }) }
    /// Original getSizeChange.
    pub fn size_change(&self) -> f32 { self.proportion }
    fn apply(&self, paint: &mut TextPaint) {
        paint.paint.set_text_size(paint.paint.text_size() * self.proportion);
    }
}
impl CharacterStyle for RelativeSizeSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint); Ok(()) }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}
impl MetricAffectingSpan for RelativeSizeSpan {
    fn update_measure_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint); Ok(()) }
    fn as_character_style(&self) -> &dyn CharacterStyle { self }
}

/// Original AbsoluteSizeSpan, with actual TextPaint.density only when dip is true.
pub struct AbsoluteSizeSpan { size: i32, dip: bool }
impl AbsoluteSizeSpan {
    /// Original two-argument constructor.
    pub fn new(size: i32, dip: bool) -> Arc<Self> { Arc::new(Self { size, dip }) }
    /// Original getSize.
    pub fn size(&self) -> i32 { self.size }
    /// Original getDip.
    pub fn dip(&self) -> bool { self.dip }
    fn apply(&self, paint: &mut TextPaint) {
        let size = self.size as f32;
        paint.paint.set_text_size(if self.dip { size * paint.density } else { size });
    }
}
impl CharacterStyle for AbsoluteSizeSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint); Ok(()) }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}
impl MetricAffectingSpan for AbsoluteSizeSpan {
    fn update_measure_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint); Ok(()) }
    fn as_character_style(&self) -> &dyn CharacterStyle { self }
}

/// Original ForegroundColorSpan.
pub struct ForegroundColorSpan { color: u32 }
impl ForegroundColorSpan {
    /// Original int color field assignment.
    pub fn new(color: u32) -> Arc<Self> { Arc::new(Self { color }) }
    /// Original getForegroundColor.
    pub fn foreground_color(&self) -> u32 { self.color }
}
impl CharacterStyle for ForegroundColorSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        paint.paint.set_color(self.color); Ok(())
    }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}
/// Original BackgroundColorSpan writes TextPaint.bgColor, not Paint.color.
pub struct BackgroundColorSpan { color: u32 }
impl BackgroundColorSpan {
    /// Original int color field assignment.
    pub fn new(color: u32) -> Arc<Self> { Arc::new(Self { color }) }
    /// Original getBackgroundColor.
    pub fn background_color(&self) -> u32 { self.color }
}
impl CharacterStyle for BackgroundColorSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        paint.background_color = self.color; Ok(())
    }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}

metric_span!(StyleSpan, TypefaceSpan, RelativeSizeSpan, AbsoluteSizeSpan);
appearance_span!(ForegroundColorSpan, BackgroundColorSpan);

/// Original UnderlineSpan; changes only Paint's existing underline flag.
pub struct UnderlineSpan;
impl UnderlineSpan {
    /// Original no-field constructor.
    pub fn new() -> Arc<Self> { Arc::new(Self) }
}
impl CharacterStyle for UnderlineSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        let flags = unsafe { crate::native_graphics_paint::flags(paint.paint.as_borrowed_native_handle()) };
        unsafe { crate::native_graphics_paint::set_flags(paint.paint.as_native_handle(), flags | 8) };
        Ok(())
    }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}

/// Original StrikethroughSpan; unrelated flags remain unchanged.
pub struct StrikethroughSpan;
impl StrikethroughSpan {
    /// Original no-field constructor.
    pub fn new() -> Arc<Self> { Arc::new(Self) }
}
impl CharacterStyle for StrikethroughSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        let flags = unsafe { crate::native_graphics_paint::flags(paint.paint.as_borrowed_native_handle()) };
        unsafe { crate::native_graphics_paint::set_flags(paint.paint.as_native_handle(), flags | 16) };
        Ok(())
    }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}

/// Original SuperscriptSpan uses float ascent before its Java int cast.
pub struct SuperscriptSpan;
impl SuperscriptSpan {
    /// Original no-field constructor.
    pub fn new() -> Arc<Self> { Arc::new(Self) }
    fn apply(&self, paint: &mut TextPaint) {
        let shift = unsafe { crate::native_graphics_paint::ascent(paint.paint.as_native_handle()) } / 2.0;
        paint.baseline_shift = paint.baseline_shift.wrapping_add(shift as i32);
    }
}
impl CharacterStyle for SuperscriptSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint); Ok(()) }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}
impl MetricAffectingSpan for SuperscriptSpan {
    fn update_measure_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint); Ok(()) }
    fn as_character_style(&self) -> &dyn CharacterStyle { self }
}

/// Original SubscriptSpan subtracts the same half-ascent, without rounding metrics.
pub struct SubscriptSpan;
impl SubscriptSpan {
    /// Original no-field constructor.
    pub fn new() -> Arc<Self> { Arc::new(Self) }
    fn apply(&self, paint: &mut TextPaint) {
        let shift = unsafe { crate::native_graphics_paint::ascent(paint.paint.as_native_handle()) } / 2.0;
        paint.baseline_shift = paint.baseline_shift.wrapping_sub(shift as i32);
    }
}
impl CharacterStyle for SubscriptSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint); Ok(()) }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}
impl MetricAffectingSpan for SubscriptSpan {
    fn update_measure_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint); Ok(()) }
    fn as_character_style(&self) -> &dyn CharacterStyle { self }
}

/// Original ScaleXSpan keeps its unvalidated proportion and multiplies actual Paint state.
pub struct ScaleXSpan { proportion: f32 }
impl ScaleXSpan {
    /// Original assignment-only constructor, including negative/NaN values.
    pub fn new(proportion: f32) -> Arc<Self> { Arc::new(Self { proportion }) }
    /// Original getScaleX.
    pub fn scale_x(&self) -> f32 { self.proportion }
    fn apply(&self, paint: &mut TextPaint) {
        let scale = unsafe { crate::native_graphics_paint::text_scale_x(paint.paint.as_borrowed_native_handle()) };
        paint.paint.set_text_scale_x(scale * self.proportion);
    }
}
impl CharacterStyle for ScaleXSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint); Ok(()) }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}
impl MetricAffectingSpan for ScaleXSpan {
    fn update_measure_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply(paint); Ok(()) }
    fn as_character_style(&self) -> &dyn CharacterStyle { self }
}

appearance_span!(UnderlineSpan, StrikethroughSpan);
metric_span!(SuperscriptSpan, SubscriptSpan, ScaleXSpan);

/// Original CharacterStyle.wrap chooses the original passthrough class, not the inner identity.
/// # Safety
/// A non-null input has the original CharacterStyle type fact from its real publisher.
pub unsafe fn wrap(style: Option<Span>) -> Arc<dyn SpanObject> {
    if style.as_ref().map_or(false, |style| style.object().metric_affecting_span().is_some()) {
        Arc::new(MetricPassthrough { style: style.expect("original non-null metric style") })
    } else { Arc::new(CharacterPassthrough { style }) }
}

struct CharacterPassthrough { style: Option<Span> }
impl CharacterStyle for CharacterPassthrough {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        let style = self.style.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        style.rooted()?.call(|style| style.character_style().expect("original CharacterStyle parameter")
            .update_draw_state(paint))
    }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> {
        let style = self.style.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        style.rooted()?.call(|_| style.object().character_style()
            .expect("original CharacterStyle parameter").underlying())
    }
}
impl SpanObject for CharacterPassthrough {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn character_style(&self) -> Option<&dyn CharacterStyle> { Some(self) }
    fn source_binding(&self) -> Option<&native_application_abi::SourceBinding> {
        self.style.as_ref().and_then(|style| style.object().source_binding())
    }
    fn has_source_root(&self) -> bool {
        self.style.as_ref().map_or(false, |style| style.object().has_source_root())
    }
    fn source_root(&self) -> Result<Option<native_application_abi::fields::CallbackSource>, CallbackFailure> {
        self.style.as_ref().map(|style| style.object().source_root()).transpose().map(Option::flatten)
    }
    // Original CharacterStyle.Passthrough does not implement UpdateAppearance.
}
struct MetricPassthrough { style: Span }
impl CharacterStyle for MetricPassthrough {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        self.style.rooted()?.call(|style| style.metric_affecting_span().expect("original metric parameter")
            .update_draw_state(paint))
    }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> {
        self.style.rooted()?.call(|_| self.style.object().metric_affecting_span()
            .expect("original metric parameter").underlying())
    }
}
impl MetricAffectingSpan for MetricPassthrough {
    fn update_measure_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        self.style.rooted()?.call(|style| style.metric_affecting_span().expect("original metric parameter")
            .update_measure_state(paint))
    }
    fn as_character_style(&self) -> &dyn CharacterStyle { self }
}
impl SpanObject for MetricPassthrough {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn character_style(&self) -> Option<&dyn CharacterStyle> { Some(self) }
    fn metric_affecting_span(&self) -> Option<&dyn MetricAffectingSpan> { Some(self) }
    fn update_layout(&self) -> bool { true }
    fn update_appearance(&self) -> bool { true }
    fn source_binding(&self) -> Option<&native_application_abi::SourceBinding> {
        self.style.object().source_binding()
    }
    fn has_source_root(&self) -> bool { self.style.object().has_source_root() }
    fn source_root(&self) -> Result<Option<native_application_abi::fields::CallbackSource>, CallbackFailure> {
        self.style.object().source_root()
    }
}

macro_rules! int_parcel_span {
    ($class:ident, $kind:expr, $get:ident) => {
        impl $class {
            /// Original Parcel constructor, including its mature short-read behavior.
            pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
                -> Result<Arc<Self>, CallbackFailure> {
                Ok(Self::new(native_binder_death::proxy::read_int(crate::native_text_style::parcel::source(source)?) as u32))
            }
            /// Original Parcelable.describeContents contains no descriptor fields.
            pub fn describe_contents(&self) -> i32 { 0 }
        }
        impl crate::native_text_style::ParcelableSpan for $class {
            fn simple_class_name(&self) -> &str { stringify!($class) }
            fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok($kind) }
            fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
                _flags: i32) -> Result<(), CallbackFailure> {
                crate::native_text_style::parcel::write_int(crate::native_text_style::parcel::destination(parcel)?, self.$get() as i32)
            }
        }
    };
}
macro_rules! float_parcel_span {
    ($class:ident, $kind:expr, $get:ident) => {
        impl $class {
            /// Original Parcel constructor, including its mature short-read behavior.
            pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
                -> Result<Arc<Self>, CallbackFailure> {
                Ok(Self::new(native_binder_death::proxy::read_float(crate::native_text_style::parcel::source(source)?)))
            }
            /// Original Parcelable.describeContents contains no descriptor fields.
            pub fn describe_contents(&self) -> i32 { 0 }
        }
        impl crate::native_text_style::ParcelableSpan for $class {
            fn simple_class_name(&self) -> &str { stringify!($class) }
            fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok($kind) }
            fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
                _flags: i32) -> Result<(), CallbackFailure> {
                crate::native_text_style::parcel::write_float(crate::native_text_style::parcel::destination(parcel)?, self.$get())
            }
        }
    };
}
macro_rules! empty_parcel_span {
    ($class:ident, $kind:expr) => {
        impl $class {
            /// Original no-field Parcel constructor does not dereference even a null source.
            pub fn from_parcel(_source: Option<&binder::binder_impl::BorrowedParcel<'_>>) -> Arc<Self> { Self::new() }
            /// Original Parcelable.describeContents contains no descriptor fields.
            pub fn describe_contents(&self) -> i32 { 0 }
        }
        impl crate::native_text_style::ParcelableSpan for $class {
            fn simple_class_name(&self) -> &str { stringify!($class) }
            fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok($kind) }
            fn write_to_parcel_internal(&self, _parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
                _flags: i32) -> Result<(), CallbackFailure> { Ok(()) }
        }
    };
}
int_parcel_span!(ForegroundColorSpan, 2, foreground_color);
float_parcel_span!(RelativeSizeSpan, 3, size_change);
float_parcel_span!(ScaleXSpan, 4, scale_x);
empty_parcel_span!(StrikethroughSpan, 5);
empty_parcel_span!(UnderlineSpan, 6);
int_parcel_span!(BackgroundColorSpan, 12, background_color);
empty_parcel_span!(SuperscriptSpan, 14);
empty_parcel_span!(SubscriptSpan, 15);

impl StyleSpan {
    /// Original two successive Parcel.readInt calls, with no annotated range check.
    pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = crate::native_text_style::parcel::source(source)?;
        let style = native_binder_death::proxy::read_int(source);
        let adjustment = native_binder_death::proxy::read_int(source);
        Ok(Self::new(style, adjustment))
    }
    /// Original Parcelable.describeContents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl crate::native_text_style::ParcelableSpan for StyleSpan {
    fn simple_class_name(&self) -> &str { "StyleSpan" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(7) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        let parcel = crate::native_text_style::parcel::destination(parcel)?;
        crate::native_text_style::parcel::write_int(parcel, self.style)?;
        crate::native_text_style::parcel::write_int(parcel, self.adjustment)
    }
}
impl AbsoluteSizeSpan {
    /// Original readInt size, then dip from a nonzero readInt; no revalidation.
    pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = crate::native_text_style::parcel::source(source)?;
        let size = native_binder_death::proxy::read_int(source);
        let dip = native_binder_death::proxy::read_int(source) != 0;
        Ok(Self::new(size, dip))
    }
    /// Original Parcelable.describeContents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl crate::native_text_style::ParcelableSpan for AbsoluteSizeSpan {
    fn simple_class_name(&self) -> &str { "AbsoluteSizeSpan" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(16) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        let parcel = crate::native_text_style::parcel::destination(parcel)?;
        crate::native_text_style::parcel::write_int(parcel, self.size)?;
        crate::native_text_style::parcel::write_int(parcel, i32::from(self.dip))
    }
}

impl TypefaceSpan {
    /// Original Parcel reads the family String first, then the shared (pid,id)
    /// Typeface storage. The two nullable fields are independent in a Parcel.
    pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = crate::native_text_style::parcel::source(source)?;
        let family = crate::native_text_style::parcel::read_string(source)?.map(Arc::new);
        let face = crate::native_graphics_typeface::leaky_storage::read(Some(source))?;
        let typeface = face.map(|face| unsafe {
            Typeface::from_owned_reference(crate::native_graphics_typeface::reference(face))
        });
        Ok(Arc::new(Self { family, typeface }))
    }
    /// Original Parcelable.describeContents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl crate::native_text_style::ParcelableSpan for TypefaceSpan {
    fn simple_class_name(&self) -> &str { "TypefaceSpan" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(13) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        let parcel = crate::native_text_style::parcel::destination(parcel)?;
        crate::native_text_style::parcel::write_string(parcel, self.family())?;
        unsafe { crate::native_graphics_typeface::leaky_storage::write(
            self.typeface.as_ref().map(Typeface::as_reference), Some(parcel)) }
    }
}
