// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.text.style class facets, borrowing the actual text and layout.
//! This leaf contains no buffer implementation, cache or copied CharSequence.
//! Drawing signatures are INTERNAL Layout/MeasuredParagraph/TextLine borrows:
//! the caller supplies its actual live non-null Canvas/Paint/Text/metrics.
//! They are not the complete public nullable SDK argument surface (in particular
//! LeadingMarginSpan.Standard's original empty public body also accepts null).

#[cfg(not(native_framework_libcore))]
extern crate self as native_text_style_interfaces;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_render_node;
#[cfg(not(native_framework_libcore))]
extern crate native_text_paint;

use crate::native_graphics_paint::{FontMetricsIntReference, Paint};
use native_handler_runtime::CallbackFailure;
use crate::native_render_node::canvas::DrawingCanvas;
use crate::native_text_paint::{TextPaint, TextPaintReference};

/// Only the original CharSequence reads required by style callbacks.
pub trait StyleText: Send + Sync {
    /// Same original sequence length.
    fn len(&self) -> Result<i32, CallbackFailure>;
    /// Same virtual character read, with the original owner's errors.
    fn char_at(&self, offset: i32) -> Result<u16, CallbackFailure>;
    /// Same original Spanned facet, if present.
    fn style_spans(&self) -> Option<&dyn StyleSpanned>;
    /// Original CharSequence emptiness, not a different text allocation.
    fn is_empty(&self) -> Result<bool, CallbackFailure> { Ok(self.len()? == 0) }
}
/// Read-only original Spanned queries needed by paragraph-span drawing.
pub trait StyleSpanned: Send + Sync {
    /// The span identity is the actual SpanObject allocation, never its value/hash.
    fn span_start_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure>;
    /// Original endpoint for that same object.
    fn span_end_by_identity(&self, identity: usize) -> Result<i32, CallbackFailure>;
}
/// Actual Layout queries used by leading-margin spans; no replacement layout.
pub trait StyleLayout: Send + Sync {
    /// Original getLineForOffset on this layout's current text.
    fn line_for_offset(&self, offset: i32) -> Result<i32, CallbackFailure>;
    /// Original getLineTop.
    fn line_top(&self, line: i32) -> Result<i32, CallbackFailure>;
    /// Original getLineBottom overload with includeLineSpacing.
    fn line_bottom(&self, line: i32, include_spacing: bool) -> Result<i32, CallbackFailure>;
    /// Original line-spacing extra queried by BulletSpan.
    fn line_extra(&self, line: i32) -> Result<i32, CallbackFailure>;
}
/// Original Layout.Alignment, shared as a value rather than another Layout owner.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    /// ALIGN_NORMAL.
    Normal,
    /// ALIGN_OPPOSITE.
    Opposite,
    /// ALIGN_CENTER.
    Center,
    /// ALIGN_LEFT.
    Left,
    /// ALIGN_RIGHT.
    Right,
}
/// Original CharacterStyle, dispatched on the actual span allocation.
pub trait CharacterStyle: Send + Sync {
    /// Original updateDrawState.
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure>;
    /// Original nullable virtual getUnderlying; a passthrough preserves the
    /// actual inner result, including a custom override's legitimate null.
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure>;
    /// Original instanceof ParcelableSpan, after getUnderlying was evaluated.
    /// This is a class facet, not a copied span or a type-id registry.
    fn parcelable_span(&self) -> Option<&dyn ParcelableSpan> { None }
}
/// Original ClickableSpan capability on the same span allocation.
pub trait ClickableSpan: CharacterStyle {
    /// Explicit superclass projection for Rust versions without trait upcasting.
    fn as_character_style(&self) -> &dyn CharacterStyle;
    /// Original virtual getId, including failures from custom overrides.
    fn id(&self) -> Result<i32, CallbackFailure>;
    /// Original onClick's actual View reference, not a Context ABI cast.
    /// The caller retains that whole View/APP/source for the callback and error.
    fn on_click(&self, widget: Option<&native_application_abi::Reference>)
        -> Result<(), CallbackFailure>;
}
/// Original framework-only android.text.ParcelableSpan. The real Parcel and
/// its native cursor/write-error owner remain shared with other consumers.
pub trait ParcelableSpan: Send + Sync {
    /// Actual leaf class metadata used by TextUtils's original invalid-id log.
    /// This is not a classloader, reflective identity or a reconstructed leaf.
    fn simple_class_name(&self) -> &str;
    /// Original internal span type identifier, including virtual failure.
    fn span_type_id(&self) -> Result<i32, CallbackFailure>;
    /// Original writeToParcelInternal. A null Parcel is dereferenced by the
    /// actual leaf body, not rejected before an empty-body implementation.
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        flags: i32) -> Result<(), CallbackFailure>;
}
/// Original MetricAffectingSpan, with explicit superclass projection for Rust 1.68.
pub trait MetricAffectingSpan: CharacterStyle {
    /// Original updateMeasureState.
    fn update_measure_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure>;
    /// Same object projected onto CharacterStyle, not an adapter allocation.
    fn as_character_style(&self) -> &dyn CharacterStyle;
}
/// Original ReplacementSpan's explicit size and drawing callbacks.
pub trait ReplacementSpan: MetricAffectingSpan {
    /// Same object projected onto its actual MetricAffectingSpan superclass.
    fn as_metric_affecting_span(&self) -> &dyn MetricAffectingSpan;
    /// Original getSize; no default width or synthesized metrics.
    fn size(&self, paint: &mut Paint, text: Option<&dyn StyleText>, range: [i32; 2],
        metrics: Option<&FontMetricsIntReference>) -> Result<i32, CallbackFailure>;
    /// Original draw, borrowing the same software/recording Canvas and Paint.
    /// # Safety
    /// Actual Canvas/hierarchy owner serializes drawing through this same borrowed peer.
    unsafe fn draw(&self, canvas: &DrawingCanvas<'_>, text: Option<&dyn StyleText>, range: [i32; 2],
        x: f32, vertical: [i32; 3], paint: &mut Paint) -> Result<(), CallbackFailure>;
}
/// Original AlignmentSpan's nullable enum value.
pub trait AlignmentSpan: Send + Sync {
    /// No caller-side replacement of a null Alignment.
    fn alignment(&self) -> Result<Option<Alignment>, CallbackFailure>;
}
/// Borrowed original LeadingMarginSpan.drawLeadingMargin argument family.
/// No text/layout snapshot or independently owned drawing state.
pub struct LeadingMarginDraw<'a> {
    /// Original x/direction pair.
    pub horizontal: [i32; 2],
    /// Original top/baseline/bottom triple.
    pub vertical: [i32; 3],
    /// Same original CharSequence object.
    pub text: &'a dyn StyleText,
    /// Original start/end values.
    pub range: [i32; 2],
    /// Original first-line flag.
    pub first: bool,
    /// Same nullable original Layout.
    pub layout: Option<&'a dyn StyleLayout>,
}
/// Original LeadingMarginSpan and its optional LeadingMarginSpan2 projection.
pub trait LeadingMarginSpan: Send + Sync {
    /// Actual LeadingMarginSpan2 class capability; this must not invoke the
    /// possibly overridden/throwing getLeadingMarginLineCount callback.
    fn is_span2(&self) -> bool { false }
    /// Original getLeadingMargin(first).
    fn leading_margin(&self, first: bool) -> Result<i32, CallbackFailure>;
    /// Some means this same object implements LeadingMarginSpan2.
    fn leading_margin_line_count(&self) -> Result<Option<i32>, CallbackFailure> { Ok(None) }
    /// Original drawLeadingMargin arguments, with primitive ranges folded only.
    /// # Safety
    /// Actual Canvas/hierarchy owner serializes this same peer/Paint through draw/return.
    unsafe fn draw_leading_margin(&self, canvas: &DrawingCanvas<'_>, paint: Option<&TextPaintReference>,
        arguments: LeadingMarginDraw<'_>) -> Result<(), CallbackFailure>;
}
/// Original LineHeightSpan, including its optional WithDensity overload.
pub trait LineHeightSpan: Send + Sync {
    /// Whether the same object actually implements WithDensity.
    fn with_density(&self) -> bool { false }
    /// Original overload dispatch on this actual class. The density Paint can
    /// be null; the same FMI reference remains reentrant across the callback.
    fn choose_height(&self, text: &dyn StyleText, range: [i32; 2], vertical: [i32; 2],
        metrics: &FontMetricsIntReference, paint: Option<&TextPaintReference>) -> Result<(), CallbackFailure>;
}
/// Original TabStopSpan.
pub trait TabStopSpan: Send + Sync {
    /// Original getTabStop, including negative values admitted by its constructor.
    fn tab_stop(&self) -> Result<i32, CallbackFailure>;
}
/// Borrowed original LineBackgroundSpan.drawBackground argument family.
pub struct LineBackgroundDraw<'a> {
    /// Original left/right pair.
    pub horizontal: [i32; 2],
    /// Original top/baseline/bottom triple.
    pub vertical: [i32; 3],
    /// Same original CharSequence object.
    pub text: &'a dyn StyleText,
    /// Original start/end values.
    pub range: [i32; 2],
    /// Original line number, not a separate Layout query.
    pub line_number: i32,
}
/// Original LineBackgroundSpan, borrowing the caller's actual Canvas and Paint.
pub trait LineBackgroundSpan: Send + Sync {
    /// Original drawBackground arguments; no independent drawing state.
    /// # Safety
    /// Actual Canvas/hierarchy owner serializes this same peer/Paint through draw/return.
    unsafe fn draw_background(&self, canvas: &DrawingCanvas<'_>, paint: Option<&TextPaintReference>,
        arguments: LineBackgroundDraw<'_>) -> Result<(), CallbackFailure>;
}
