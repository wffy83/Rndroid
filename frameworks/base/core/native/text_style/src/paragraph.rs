// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original paragraph span objects; drawing mutates the caller's same Paint/Canvas.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_text_style::{Alignment, AlignmentSpan, LeadingMarginSpan, LineBackgroundSpan,
    LineHeightSpan, LeadingMarginDraw, LineBackgroundDraw, StyleText, TabStopSpan};
use crate::native_graphics_paint::{set_style, style};
use native_handler_runtime::CallbackFailure;
use crate::native_render_node::canvas::DrawingCanvas;
use crate::native_spannable::SpanObject;
use crate::native_text_paint::TextPaintReference;
use std::sync::Arc;

/// Original AlignmentSpan.Standard, including constructor-null Alignment.
pub struct AlignmentStandard { alignment: Option<Alignment> }
impl AlignmentStandard {
    /// Original assignment-only enum constructor.
    pub fn new(alignment: Option<Alignment>) -> Arc<Self> { Arc::new(Self { alignment }) }
}
impl AlignmentSpan for AlignmentStandard {
    fn alignment(&self) -> Result<Option<Alignment>, CallbackFailure> { Ok(self.alignment) }
}
impl SpanObject for AlignmentStandard {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn alignment_span(&self) -> Option<&dyn AlignmentSpan> { Some(self) }
    fn paragraph_style(&self) -> bool { true }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}

/// Original TabStopSpan.Standard; its range annotation adds no runtime guard.
pub struct TabStopStandard { offset: i32 }
impl TabStopStandard {
    /// Original field assignment, including negative offsets.
    pub fn new(offset: i32) -> Arc<Self> { Arc::new(Self { offset }) }
}
impl TabStopSpan for TabStopStandard {
    fn tab_stop(&self) -> Result<i32, CallbackFailure> { Ok(self.offset) }
}
impl SpanObject for TabStopStandard {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn tab_stop_span(&self) -> Option<&dyn TabStopSpan> { Some(self) }
    fn paragraph_style(&self) -> bool { true }
}

/// Original LeadingMarginSpan.Standard, whose actual draw body is empty.
pub struct LeadingMarginStandard { first: i32, rest: i32 }
impl LeadingMarginStandard {
    /// Original independent first/rest field assignments.
    pub fn new(first: i32, rest: i32) -> Arc<Self> { Arc::new(Self { first, rest }) }
    /// Original one-argument overload uses the same margin for every line.
    pub fn every(margin: i32) -> Arc<Self> { Self::new(margin, margin) }
}
impl LeadingMarginSpan for LeadingMarginStandard {
    fn leading_margin(&self, first: bool) -> Result<i32, CallbackFailure> {
        Ok(if first { self.first } else { self.rest })
    }
    unsafe fn draw_leading_margin(&self, _canvas: &DrawingCanvas<'_>, _paint: Option<&TextPaintReference>,
        _arguments: LeadingMarginDraw<'_>)
        -> Result<(), CallbackFailure> { Ok(()) }
}
impl SpanObject for LeadingMarginStandard {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn leading_margin_span(&self) -> Option<&dyn LeadingMarginSpan> { Some(self) }
    fn paragraph_style(&self) -> bool { true }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}

/// Original BulletSpan fields, including separate wantColor from integer color.
pub struct BulletSpan { gap: i32, radius: i32, color: u32, want_color: bool }
impl BulletSpan {
    /// Original gap-only constructor: the caller's actual Paint color is kept.
    pub fn new(gap: i32) -> Arc<Self> { Self::from_fields(gap, false, 0, 4) }
    /// Original no-argument overload.
    pub fn standard() -> Arc<Self> { Self::new(2) }
    /// Original two-argument color overload, with default radius four.
    pub fn with_color(gap: i32, color: u32) -> Arc<Self> { Self::with_radius(gap, color, 4) }
    /// Original annotation-only radius constructor; no new nonnegative check.
    pub fn with_radius(gap: i32, color: u32, radius: i32) -> Arc<Self> {
        Self::from_fields(gap, true, color, radius)
    }
    /// Original parcel field order/value representation, without constructor revalidation.
    pub fn from_fields(gap: i32, want_color: bool, color: u32, radius: i32) -> Arc<Self> {
        Arc::new(Self { gap, radius, color, want_color })
    }
    /// Original getGapWidth.
    pub fn gap_width(&self) -> i32 { self.gap }
    /// Original getBulletRadius.
    pub fn bullet_radius(&self) -> i32 { self.radius }
    /// Original getColor.
    pub fn color(&self) -> u32 { self.color }
    /// Original parcel field, not inferred from a nonzero color value.
    pub fn wants_color(&self) -> bool { self.want_color }
}
impl LeadingMarginSpan for BulletSpan {
    fn leading_margin(&self, _first: bool) -> Result<i32, CallbackFailure> {
        Ok(self.radius.wrapping_mul(2).wrapping_add(self.gap))
    }
    unsafe fn draw_leading_margin(&self, canvas: &DrawingCanvas<'_>, paint: Option<&TextPaintReference>,
        arguments: LeadingMarginDraw<'_>)
        -> Result<(), CallbackFailure> {
        // Original explicit (Spanned) cast, then getSpanStart(this); neither a
        // plain sequence nor another equal-valued Bullet is an interchangeable span.
        let spans = arguments.text.style_spans().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        if spans.span_start_by_identity(self as *const Self as usize)? != arguments.range[0] { return Ok(()); }
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let old_style = paint.with_fields(|fields| style(fields.paint.as_borrowed_native_handle()));
        let old_color = if self.want_color {
            paint.with_fields(|fields| {
                let old = fields.paint.color(); fields.paint.set_color(self.color); old
            })
        } else { 0 };
        paint.with_fields(|fields| set_style(fields.paint.as_native_handle(), 0));
        let [x, direction] = arguments.horizontal;
        let [top, _baseline, mut bottom] = arguments.vertical;
        if let Some(layout) = arguments.layout {
            bottom = bottom.wrapping_sub(layout.line_extra(layout.line_for_offset(arguments.range[0])?)?);
        }
        let y = top.wrapping_add(bottom) as f32 / 2.0;
        let x = x.wrapping_add(direction.wrapping_mul(self.radius)) as f32;
        canvas.draw_circle_with_owner_paint(x, y, self.radius as f32, paint.paint_handle())?;
        // Java does not use finally here: failed draw leaves these actual prefix writes.
        if self.want_color { paint.with_fields(|fields| fields.paint.set_color(old_color)); }
        paint.with_fields(|fields| set_style(fields.paint.as_native_handle(), old_style));
        Ok(())
    }
}
impl SpanObject for BulletSpan {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn leading_margin_span(&self) -> Option<&dyn LeadingMarginSpan> { Some(self) }
    fn paragraph_style(&self) -> bool { true }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}

/// Original LineHeightSpan.Standard, which also implements WrapTogetherSpan.
pub struct LineHeightStandard { height: i32 }
impl LineHeightStandard {
    /// Original Preconditions check formats under the one Core FORMAT locale.
    pub fn new(height: i32) -> Result<Arc<Self>, CallbackFailure> {
        if height <= 0 {
            let message = native_core_oj::native_formatter_string_argument::format_default_integers(
                &"Height: %d must be positive".to_utf16_vec(), &[Some(height)])?;
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        Ok(Self::from_parcel_height(height))
    }
    /// Original Parcel constructor reads the field without repeating Preconditions.
    pub fn from_parcel_height(height: i32) -> Arc<Self> { Arc::new(Self { height }) }
    /// Original getHeight.
    pub fn height(&self) -> i32 { self.height }
}
impl LineHeightSpan for LineHeightStandard {
    fn choose_height(&self, _text: &dyn StyleText, _range: [i32; 2], _vertical: [i32; 2],
        metrics: &crate::native_graphics_paint::FontMetricsIntReference, _paint: Option<&TextPaintReference>) -> Result<(), CallbackFailure> {
        // Only original field operations and the pure Math.round leaf occur
        // under this short borrow, never a virtual or drawing callback.
        unsafe { metrics.with_fields(|metrics| {
            let original_height = metrics.descent.wrapping_sub(metrics.ascent);
            if original_height <= 0 { return; }
            let ratio = self.height as f32 / original_height as f32;
            metrics.descent = crate::native_java_math_sdk::round_float(metrics.descent as f32 * ratio);
            metrics.ascent = metrics.descent.wrapping_sub(self.height);
        }); }
        Ok(())
    }
}
impl SpanObject for LineHeightStandard {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn line_height_span(&self) -> Option<&dyn LineHeightSpan> { Some(self) }
    fn paragraph_style(&self) -> bool { true }
    fn wrap_together(&self) -> bool { true }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}

/// Original LineBackgroundSpan.Standard paints one rectangle with the same Paint.
pub struct LineBackgroundStandard { color: u32 }
impl LineBackgroundStandard {
    /// Original constructor field assignment.
    pub fn new(color: u32) -> Arc<Self> { Arc::new(Self { color }) }
    /// Original getColor.
    pub fn color(&self) -> u32 { self.color }
}
impl LineBackgroundSpan for LineBackgroundStandard {
    unsafe fn draw_background(&self, canvas: &DrawingCanvas<'_>, paint: Option<&TextPaintReference>,
        arguments: LineBackgroundDraw<'_>) -> Result<(), CallbackFailure> {
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let old_color = paint.with_fields(|fields| fields.paint.color());
        paint.with_fields(|fields| fields.paint.set_color(self.color));
        let [left, right] = arguments.horizontal;
        let [top, _baseline, bottom] = arguments.vertical;
        canvas.draw_rect_with_owner_paint(left as f32, top as f32, right as f32, bottom as f32, paint.paint_handle())?;
        paint.with_fields(|fields| fields.paint.set_color(old_color));
        Ok(())
    }
}
impl SpanObject for LineBackgroundStandard {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn line_background_span(&self) -> Option<&dyn LineBackgroundSpan> { Some(self) }
    fn paragraph_style(&self) -> bool { true }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}

impl AlignmentStandard {
    /// Original Layout.Alignment.valueOf on the nullable Parcel.readString result.
    pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let name = crate::native_text_style::parcel::read_string(crate::native_text_style::parcel::source(source)?)?
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
                &"Name is null".to_utf16_vec())))?;
        let alignment = if name.as_slice() == alignment_name(Alignment::Normal) { Alignment::Normal }
            else if name.as_slice() == alignment_name(Alignment::Opposite) { Alignment::Opposite }
            else if name.as_slice() == alignment_name(Alignment::Center) { Alignment::Center }
            else if name.as_slice() == alignment_name(Alignment::Left) { Alignment::Left }
            else if name.as_slice() == alignment_name(Alignment::Right) { Alignment::Right }
            else {
                let mut message = "No enum constant android.text.Layout.Alignment.".to_utf16_vec();
                message.extend_from_slice(&name);
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            };
        Ok(Self::new(Some(alignment)))
    }
    /// Original Parcelable.describeContents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl crate::native_text_style::ParcelableSpan for AlignmentStandard {
    fn simple_class_name(&self) -> &str { "Standard" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(1) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        // Java evaluates mAlignment.name() before invoking dest.writeString.
        let alignment = self.alignment.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let name = alignment_name(alignment);
        crate::native_text_style::parcel::write_string(crate::native_text_style::parcel::destination(parcel)?, Some(name))
    }
}
fn alignment_name(alignment: Alignment) -> &'static [u16] {
    const NORMAL: [u16; 12] = enum_name(b"ALIGN_NORMAL");
    const OPPOSITE: [u16; 14] = enum_name(b"ALIGN_OPPOSITE");
    const CENTER: [u16; 12] = enum_name(b"ALIGN_CENTER");
    const LEFT: [u16; 10] = enum_name(b"ALIGN_LEFT");
    const RIGHT: [u16; 11] = enum_name(b"ALIGN_RIGHT");
    match alignment { Alignment::Normal => &NORMAL, Alignment::Opposite => &OPPOSITE,
        Alignment::Center => &CENTER, Alignment::Left => &LEFT, Alignment::Right => &RIGHT }
}
const fn enum_name<const N: usize>(value: &[u8; N]) -> [u16; N] {
    let mut result = [0; N];
    let mut index = 0;
    while index < N { result[index] = value[index] as u16; index += 1; }
    result
}

impl BulletSpan {
    /// Original four-int Parcel field sequence, including any negative radius.
    pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = crate::native_text_style::parcel::source(source)?;
        let gap = native_binder_death::proxy::read_int(source);
        let want_color = native_binder_death::proxy::read_int(source) != 0;
        let color = native_binder_death::proxy::read_int(source) as u32;
        let radius = native_binder_death::proxy::read_int(source);
        Ok(Self::from_fields(gap, want_color, color, radius))
    }
    /// Original Parcelable.describeContents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl crate::native_text_style::ParcelableSpan for BulletSpan {
    fn simple_class_name(&self) -> &str { "BulletSpan" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(8) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        let parcel = crate::native_text_style::parcel::destination(parcel)?;
        crate::native_text_style::parcel::write_int(parcel, self.gap)?;
        crate::native_text_style::parcel::write_int(parcel, i32::from(self.want_color))?;
        crate::native_text_style::parcel::write_int(parcel, self.color as i32)?;
        crate::native_text_style::parcel::write_int(parcel, self.radius)
    }
}
impl LeadingMarginStandard {
    /// Original independent first/rest Parcel fields.
    pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = crate::native_text_style::parcel::source(source)?;
        let first = native_binder_death::proxy::read_int(source);
        let rest = native_binder_death::proxy::read_int(source);
        Ok(Self::new(first, rest))
    }
    /// Original Parcelable.describeContents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl crate::native_text_style::ParcelableSpan for LeadingMarginStandard {
    fn simple_class_name(&self) -> &str { "Standard" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(10) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        let parcel = crate::native_text_style::parcel::destination(parcel)?;
        crate::native_text_style::parcel::write_int(parcel, self.first)?;
        crate::native_text_style::parcel::write_int(parcel, self.rest)
    }
}
impl LineBackgroundStandard {
    /// Original one-int Parcel constructor.
    pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Self::new(native_binder_death::proxy::read_int(crate::native_text_style::parcel::source(source)?) as u32))
    }
    /// Original Parcelable.describeContents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl crate::native_text_style::ParcelableSpan for LineBackgroundStandard {
    fn simple_class_name(&self) -> &str { "Standard" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(27) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        crate::native_text_style::parcel::write_int(crate::native_text_style::parcel::destination(parcel)?, self.color as i32)
    }
}
impl LineHeightStandard {
    /// Original Parcel constructor does not repeat the positive-height check.
    pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Self::from_parcel_height(native_binder_death::proxy::read_int(crate::native_text_style::parcel::source(source)?)))
    }
    /// Original Parcelable.describeContents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl crate::native_text_style::ParcelableSpan for LineHeightStandard {
    fn simple_class_name(&self) -> &str { "Standard" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(28) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        crate::native_text_style::parcel::write_int(crate::native_text_style::parcel::destination(parcel)?, self.height)
    }
}

/// Original QuoteSpan's independent color, stripe-width and gap-width fields.
pub struct QuoteSpan { color: u32, stripe_width: i32, gap_width: i32 }
impl QuoteSpan {
    /// Original three-value constructor. Its range annotations add no guard.
    pub fn new(color: u32, stripe_width: i32, gap_width: i32) -> Arc<Self> {
        Arc::new(Self { color, stripe_width, gap_width })
    }
    /// Original no-argument constructor delegates to blue/two/two.
    pub fn standard() -> Arc<Self> { Self::new(0xff00_00ff, 2, 2) }
    /// Original one-color overload retains the default two/two geometry.
    pub fn with_color(color: u32) -> Arc<Self> { Self::new(color, 2, 2) }
    /// Original getColor.
    pub fn color(&self) -> u32 { self.color }
    /// Original getStripeWidth.
    pub fn stripe_width(&self) -> i32 { self.stripe_width }
    /// Original getGapWidth.
    pub fn gap_width(&self) -> i32 { self.gap_width }
    /// Original three consecutive Parcel.readInt calls, without revalidation.
    pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = crate::native_text_style::parcel::source(source)?;
        let color = native_binder_death::proxy::read_int(source) as u32;
        let stripe = native_binder_death::proxy::read_int(source);
        let gap = native_binder_death::proxy::read_int(source);
        Ok(Self::new(color, stripe, gap))
    }
    /// Original Parcelable.describeContents.
    pub fn describe_contents(&self) -> i32 { 0 }
}
impl LeadingMarginSpan for QuoteSpan {
    fn leading_margin(&self, _first: bool) -> Result<i32, CallbackFailure> {
        Ok(self.stripe_width.wrapping_add(self.gap_width))
    }
    unsafe fn draw_leading_margin(&self, canvas: &DrawingCanvas<'_>, paint: Option<&TextPaintReference>,
        arguments: LeadingMarginDraw<'_>) -> Result<(), CallbackFailure> {
        let paint = paint.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let old_style = paint.with_fields(|fields| style(fields.paint.as_borrowed_native_handle()));
        let old_color = paint.with_fields(|fields| fields.paint.color());
        paint.with_fields(|fields| set_style(fields.paint.as_native_handle(), 0));
        paint.with_fields(|fields| fields.paint.set_color(self.color));
        let [x, direction] = arguments.horizontal;
        let [top, _baseline, bottom] = arguments.vertical;
        canvas.draw_rect_with_owner_paint(x as f32, top as f32,
            x.wrapping_add(direction.wrapping_mul(self.stripe_width)) as f32, bottom as f32, paint.paint_handle())?;
        // Original normal-only restores: style precedes color, and a draw
        // failure retains the actual FILL/color prefix rather than finally undoing it.
        paint.with_fields(|fields| set_style(fields.paint.as_native_handle(), old_style));
        paint.with_fields(|fields| fields.paint.set_color(old_color));
        Ok(())
    }
}
impl crate::native_text_style::ParcelableSpan for QuoteSpan {
    fn simple_class_name(&self) -> &str { "QuoteSpan" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(9) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        _flags: i32) -> Result<(), CallbackFailure> {
        let parcel = crate::native_text_style::parcel::destination(parcel)?;
        crate::native_text_style::parcel::write_int(parcel, self.color as i32)?;
        crate::native_text_style::parcel::write_int(parcel, self.stripe_width)?;
        crate::native_text_style::parcel::write_int(parcel, self.gap_width)
    }
}
impl SpanObject for QuoteSpan {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn leading_margin_span(&self) -> Option<&dyn LeadingMarginSpan> { Some(self) }
    fn paragraph_style(&self) -> bool { true }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}
