// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.text character/span buffers, not a Java object hierarchy.
//! Native facets expose the same allocation, text, markup and callback contracts.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_spannable;
#[cfg(not(native_framework_libcore))]
extern crate native_canvas;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_text_style_interfaces;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod roots;
pub mod sdk;
pub mod string_abi;
mod strings;
mod builder;
mod annotation;
mod truncate_at;
pub use annotation::Annotation;
pub use truncate_at::TruncateAt;
pub mod selection;
pub mod text_utils;
pub mod text_object;
pub use builder::SpannableStringBuilder;
pub use strings::{PlainText, SpannedString, SpannableString, SpannableFactory,
    SpannableFactoryObject, string_or_spanned_string};
pub use roots::{TextLease, FilterArrayLease,};
use native_application_abi::{SourceBinding, fields::{CallbackBorrow, CallbackSource}};
/// Typed current-consumer support shared by the original text/layout owners.
pub use native_application_abi::SourceLease;
use native_handler_runtime::CallbackFailure;
/// Immutable UTF-16 values shared by the actual native text owners.
pub use native_core_oj::native_java_lang_string::value::SharedUtf16;
use std::{any::{Any, TypeId}, sync::{Arc, Mutex, Weak}};
use crate::native_text_style_interfaces::{StyleText, CharacterStyle, MetricAffectingSpan,
    ReplacementSpan, AlignmentSpan, LeadingMarginSpan, LineHeightSpan, TabStopSpan,
    LineBackgroundSpan, ClickableSpan};
pub use crate::native_text_style_interfaces::ParcelableSpan;

/// Same fixed-length original char[] storage. Arc/Mutex are language carriers,
/// not a new Android object, text owner, snapshot or mutable-array registry.
pub type CharacterArray = Arc<Mutex<Box<[u16]>>>;

mod paint_text;
pub use paint_text::PaintTextBorrow;

/// Original UTF-16 start/end family; bounds are checked at the original operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextRange {
    /// Original inclusive UTF-16 start.
    pub start: i32,
    /// Original exclusive UTF-16 end.
    pub end: i32,
}
/// Original TextWatcher arguments, not a whole-text replacement snapshot.
#[derive(Clone, Copy, Debug)]
pub struct TextChange {
    /// Original changed range start.
    pub start: i32,
    /// Original number of removed UTF-16 units.
    pub before: i32,
    /// Original number of inserted UTF-16 units.
    pub after: i32,
}
/// Original SpanWatcher old/new interval arguments.
#[derive(Clone, Copy, Debug)]
pub struct SpanChange {
    /// Original range before the committed change.
    pub old: TextRange,
    /// Original range after the committed change.
    pub new: TextRange,
}
/// Actual Native span capability/type query. No classloader or hierarchy registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    /// Original Object.class, including a null Object span.
    All,
    /// Original NoCopySpan class fact.
    NoCopy,
    /// Original TextWatcher class fact.
    TextWatcher,
    /// Original SpanWatcher class fact.
    SpanWatcher,
    /// Original CharacterStyle capability.
    Character,
    /// Original ClickableSpan class capability, including URLSpan.
    Clickable,
    /// Original MetricAffectingSpan capability.
    MetricAffecting,
    /// Original ReplacementSpan capability.
    Replacement,
    /// Original AlignmentSpan capability.
    Alignment,
    /// Original LeadingMarginSpan capability.
    LeadingMargin,
    /// Original LineHeightSpan capability.
    LineHeight,
    /// Original TabStopSpan capability.
    TabStop,
    /// Original LineBackgroundSpan capability.
    LineBackground,
    /// Original ParagraphStyle interface, including its declared subinterfaces.
    ParagraphStyle,
    /// Original WrapTogetherSpan fact; no virtual margin count is evaluated.
    WrapTogether,
    /// Original UpdateAppearance marker; not all CharacterStyles implement it.
    UpdateAppearance,
    /// Original UpdateLayout marker.
    UpdateLayout,
    /// Original ParcelableSpan interface on the same actual span allocation.
    Parcelable,
    /// Original SuggestionSpan class fact, without spell-checker service state.
    Suggestion,
    /// Exact concrete Native class, not a replacement Java inheritance registry.
    Type(TypeId),
}
impl SpanKind {
    /// Same concrete Native span class; interfaces have their actual facets below.
    pub fn of<T: Any>() -> Self { Self::Type(TypeId::of::<T>()) }
}

/// Same actual Text/Spanned/Editable object; Java inheritance shape is folded.
pub trait Text: Send + Sync {
    /// Actual concrete allocation's Native type projection.
    fn as_any(&self) -> &dyn Any;
    /// Actual original sequence allocation, never a Native projection envelope.
    fn object_identity(&self) -> usize { self as *const Self as *const () as usize }
    /// Same actual text borrowed by the original android.text.style callbacks.
    fn as_style_text(&self) -> &dyn StyleText;
    /// Original OffsetMapping class capability, not an InsertMode producer or
    /// a fabricated false mapping implementation.
    fn offset_mapping(&self) -> Option<&dyn crate::native_text_method_offset::OffsetMapping> { None }
    /// Original virtual UTF-16 length, preserving its actual callback failure.
    fn len(&self) -> Result<i32, CallbackFailure>;
    /// Original virtual charAt, not a whole-text snapshot.
    fn char_at(&self, index: i32) -> Result<u16, CallbackFailure>;
    /// Original getChars into the caller's same bounded output borrow.
    fn get_chars(&self, range: TextRange, destination: &mut [u16], offset: i32)
        -> Result<(), CallbackFailure>;
    /// TextUtils.getChars into the SAME original shared destination array. A
    /// real GetChars implementation overrides this operation; a CharSequence
    /// without GetChars uses the original charAt/store loop. No destination
    /// monitor crosses charAt, and writes before an exception remain visible.
    fn get_chars_into(&self, range: TextRange, destination: &CharacterArray, mut offset: i32)
        -> Result<(), CallbackFailure> {
        for index in range.start..range.end {
            let value = self.char_at(index)?;
            let mut destination = destination.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if offset < 0 || offset as usize >= destination.len() {
                return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={}; index={offset}", destination.len()).to_utf16_vec())));
            }
            destination[offset as usize] = value;
            offset = offset.wrapping_add(1);
        }
        Ok(())
    }
    /// Original GetChars/String bulk capability; a language carrier with only
    /// CharSequence.charAt does not acquire a fabricated GetChars interface.
    fn bulk_chars(&self) -> bool { false }
    /// Original GraphicsOperations class facet; no second text/Canvas allocation.
    fn graphics_operations(&self) -> Option<&dyn crate::native_canvas::text::CanvasGraphicsOperations> { None }
    /// Actual original PrecomputedText class projection, not a snapshot or a
    /// wrapper's underlying class. Only that actual concrete class overrides it.
    fn precomputed_text(&self) -> Option<&dyn crate::native_canvas::CanvasPrecomputedText> { None }
    /// Original toString contents; returns a real UTF-16 copy where required.
    fn to_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original toString result. Immutable strings/internal markup override this
    /// to return their SAME original String allocation; builders create a String.
    fn string_value(&self) -> Result<Arc<Vec<u16>>, CallbackFailure> {
        self.to_utf16().map(Arc::new)
    }
    /// Original returned subsequence, rooted BEFORE the method returns and kept
    /// as a temporary/outward lease until its consumer commits a resident field.
    fn sub_sequence(&self, range: TextRange) -> Result<TextLease, CallbackFailure>;
    /// Actual original Spanned class projection on this same object.
    fn spanned(&self) -> Option<&dyn Spanned> { None }
    /// Actual original Spannable class projection on this same object.
    fn spannable(&self) -> Option<&dyn Spannable> { None }
    /// Actual original Editable class projection on this same object.
    fn editable(&self) -> Option<&dyn Editable> { None }
    /// Original emptiness query via the same virtual length operation.
    fn is_empty(&self) -> Result<bool, CallbackFailure> { self.len().map(|length| length == 0) }
}
/// Original markup queries over the same Text allocation.
pub trait Spanned: Text {
    /// Same inherited text receiver, never another allocation.
    fn as_text(&self) -> &dyn Text;
    /// Resident original span query; outward users acquire the whole snapshot.
    fn get_spans(&self, range: TextRange, kind: Option<SpanKind>, insertion_order: bool)
        -> Result<Vec<Span>, CallbackFailure>;
    /// Accept every actual span before callbacks can mutate the original table.
    fn get_spans_rooted(&self, range: TextRange, kind: Option<SpanKind>, insertion_order: bool)
        -> Result<Vec<SpanLease>, CallbackFailure> {
        self.get_spans(range, kind, insertion_order).and_then(rooted_span_snapshot)
    }
    /// Original live getSpanStart, including actual custom getter failures.
    fn span_start(&self, what: &Span) -> Result<i32, CallbackFailure>;
    /// Original live getSpanEnd.
    fn span_end(&self, what: &Span) -> Result<i32, CallbackFailure>;
    /// Original live getSpanFlags.
    fn span_flags(&self, what: &Span) -> Result<i32, CallbackFailure>;
    /// Original nextSpanTransition; a null kind means all classes.
    fn next_span_transition(&self, start: i32, limit: i32, kind: Option<SpanKind>)
        -> Result<i32, CallbackFailure>;
}
/// Original mutable markup, with callback dispatch after the field commit.
pub trait Spannable: Spanned {
    /// Same inherited Spanned receiver.
    fn as_spanned(&self) -> &dyn Spanned;
    /// Original span mutation and subsequent watcher dispatch.
    fn set_span(&self, what: Span, range: TextRange, flags: i32) -> Result<(), CallbackFailure>;
    /// Original identity-based removal and its original notification flags.
    fn remove_span(&self, what: &Span, flags: i32) -> Result<(), CallbackFailure>;
}
/// Original Editable methods; no second editor-local buffer or text engine.
pub trait Editable: Spannable {
    /// Same inherited mutable-markup receiver.
    fn as_spannable(&self) -> &dyn Spannable;
    /// Original filtered replacement; no callback runs under buffer field locks.
    fn replace(&self, range: TextRange, source: &dyn Text, source_range: TextRange)
        -> Result<(), CallbackFailure>;
    /// Original clear through replace, preserving its callbacks and failures.
    fn clear(&self) -> Result<(), CallbackFailure>;
    /// Original reverse span clearing and callback partial state.
    fn clear_spans(&self) -> Result<(), CallbackFailure>;
    /// Original same filter-array assignment; null elements remain valid entries.
    /// The buffer owns the actual immutable filter array.
    fn set_filters(&self, filters: Option<Arc<[Option<Arc<dyn InputFilter>>]>>) -> Result<(), CallbackFailure>;
    /// Original escaping same-array getter with all inner callback roots.
    fn filters(&self) -> Result<FilterArrayLease, CallbackFailure>;
    /// Original live watcher-recursion depth field.
    fn text_watcher_depth(&self) -> i32;
}
/// Original filter callback; None accepts the original source, including valid deletion.
pub trait InputFilter: Send + Sync {
    /// Original LengthFilter instanceof/getMax fact of this SAME filter.
    fn length_filter_maximum(&self)->Option<i32>{None}
    /// Original nullable replacement; a returned actual text remains rooted
    /// across later filters, length/getChars and the full replacement callback.
    fn filter(&self, source: &dyn Text, source_range: TextRange, destination: &dyn Spanned,
        destination_range: TextRange) -> Result<Option<TextLease>, CallbackFailure>;
    /// Same accepted filter entry and its original captured receiver receipts.
    /// Source-free leaves and original foreign callbacks retain their original body.
    fn filter_in_borrow(&self, source: &dyn Text, source_range: TextRange,
        destination: &dyn Spanned, destination_range: TextRange, _borrow: &CallbackBorrow<'_>)
        -> Result<Option<TextLease>, CallbackFailure> {
        self.filter(source, source_range, destination, destination_range)
    }
    /// Existing foreign callback binding, held inward without a strong cycle.
    fn source_binding(&self) -> Option<&SourceBinding> { None }
    /// Pure original inner/source metadata, never an acquire or business getter.
    fn has_source_root(&self) -> bool { self.source_binding().is_some() }
    /// Acquire before callback/escape admission. Frame-local inner objects use
    /// the same View owner's pure Rust weak issuer; Foreign bindings retain the
    /// existing APP ABI and failure/root contract unchanged.
    fn source_root(&self) -> Result<Option<CallbackSource>, CallbackFailure> {
        acquire(self.source_binding()).map(|source| source.map(|source| {
            // SAFETY: this original independent binding owns its declared source;
            // no opaque foreign source is decoded into a Native View receiver.
            unsafe { CallbackSource::new(source, Vec::new()) }
        }))
    }
}
/// Original callbacks, with the original live buffer, not cloned text contents.
pub trait TextWatcher: Send + Sync {
    /// Original beforeTextChanged callback before text mutation.
    fn before_text_changed(&self, text: &dyn Text, change: TextChange) -> Result<(), CallbackFailure>;
    /// Original onTextChanged callback after the committed change.
    fn on_text_changed(&self, text: &dyn Text, change: TextChange) -> Result<(), CallbackFailure>;
    /// Original afterTextChanged callback on the actual live Editable.
    fn after_text_changed(&self, text: &dyn Editable) -> Result<(), CallbackFailure>;
    /// Original before-change body under this same accepted callback entry.
    fn before_text_changed_in_borrow(&self, text: &dyn Text, change: TextChange,
        _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> { self.before_text_changed(text, change) }
    /// Original changed body under this same accepted callback entry.
    fn on_text_changed_in_borrow(&self, text: &dyn Text, change: TextChange,
        _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> { self.on_text_changed(text, change) }
    /// Original after-change body under this same accepted callback entry.
    fn after_text_changed_in_borrow(&self, text: &dyn Editable,
        _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> { self.after_text_changed(text) }
}
/// Original markup callback family; allocation and range updates are already committed.
pub trait SpanWatcher: Send + Sync {
    /// Original addition callback after the span table commit.
    fn on_span_added(&self, text: &dyn Spannable, what: &Span, range: TextRange)
        -> Result<(), CallbackFailure>;
    /// Original removal callback retaining the same removed span.
    fn on_span_removed(&self, text: &dyn Spannable, what: &Span, range: TextRange)
        -> Result<(), CallbackFailure>;
    /// Original moved-span callback with both real ranges.
    fn on_span_changed(&self, text: &dyn Spannable, what: &Span, change: SpanChange)
        -> Result<(), CallbackFailure>;
    /// Original added callback under this exact accepted span entry.
    fn on_span_added_in_borrow(&self, text: &dyn Spannable, what: &Span, range: TextRange,
        _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> { self.on_span_added(text, what, range) }
    /// Original removed callback under this exact accepted span entry.
    fn on_span_removed_in_borrow(&self, text: &dyn Spannable, what: &Span, range: TextRange,
        _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> { self.on_span_removed(text, what, range) }
    /// Original moved callback under this exact accepted span entry.
    fn on_span_changed_in_borrow(&self, text: &dyn Spannable, what: &Span, change: SpanChange,
        _borrow: &CallbackBorrow<'_>) -> Result<(), CallbackFailure> { self.on_span_changed(text, what, change) }
}
/// An actual span allocation. Resident enclosing edges use the existing weak
/// SourceBinding; escape/snapshot acquires the real enclosing object/code root.
pub trait SpanObject: Any + Send + Sync {
    /// Same concrete allocation's Native type projection.
    fn as_any(&self) -> &dyn Any;
    /// Same actual Object identity, for a folded String projection when present.
    fn object_identity(&self) -> usize { self as *const Self as *const () as usize }
    /// Original instanceof CharSequence/Spanned, not another allocation.
    fn text_value(&self) -> Option<&dyn Text> { None }
    /// Actual original TextWatcher capability.
    fn text_watcher(&self) -> Option<&dyn TextWatcher> { None }
    /// Actual original SpanWatcher capability.
    fn span_watcher(&self) -> Option<&dyn SpanWatcher> { None }
    /// Actual CharacterStyle projection, without evaluating a business getter.
    fn character_style(&self) -> Option<&dyn CharacterStyle> { None }
    /// Actual ClickableSpan projection; a real URL never masquerades as a
    /// non-clickable CharacterStyle when its click dispatcher is not paired.
    fn clickable_span(&self) -> Option<&dyn ClickableSpan> { None }
    /// Actual MetricAffectingSpan projection.
    fn metric_affecting_span(&self) -> Option<&dyn MetricAffectingSpan> { None }
    /// Actual ReplacementSpan projection.
    fn replacement_span(&self) -> Option<&dyn ReplacementSpan> { None }
    /// Actual AlignmentSpan projection.
    fn alignment_span(&self) -> Option<&dyn AlignmentSpan> { None }
    /// Actual LeadingMarginSpan projection; its count is not read here.
    fn leading_margin_span(&self) -> Option<&dyn LeadingMarginSpan> { None }
    /// Actual LineHeightSpan projection.
    fn line_height_span(&self) -> Option<&dyn LineHeightSpan> { None }
    /// Actual TabStopSpan projection.
    fn tab_stop_span(&self) -> Option<&dyn TabStopSpan> { None }
    /// Actual LineBackgroundSpan projection.
    fn line_background_span(&self) -> Option<&dyn LineBackgroundSpan> { None }
    /// Actual ParcelableSpan projection, not a type-id lookup registry.
    fn parcelable_span(&self) -> Option<&dyn ParcelableSpan> { None }
    /// Pure original SuggestionSpan class metadata. Actual derived leaves
    /// declare this fact; other built-in spans do not become suggestions.
    fn is_suggestion_span(&self) -> bool { false }
    /// Pure original EasyEditSpan class fact, not its Parcelable type getter
    /// and not an EasyEdit/Suggestion service capability.
    fn is_easy_edit_span(&self) -> bool { false }
    /// Original ParagraphStyle marker fact.
    fn paragraph_style(&self) -> bool { false }
    /// Original WrapTogetherSpan marker fact.
    fn wrap_together(&self) -> bool { false }
    /// Original UpdateAppearance marker fact.
    fn update_appearance(&self) -> bool { false }
    /// Original UpdateLayout marker fact.
    fn update_layout(&self) -> bool { false }
    /// Original NoCopySpan fact; TextWatcher/SpanWatcher declare this parent.
    fn no_copy(&self) -> bool { self.text_watcher().is_some() || self.span_watcher().is_some() }
    /// Existing foreign callback binding, not an escaped enclosing reference.
    fn source_binding(&self) -> Option<&SourceBinding> { None }
    /// Pure source metadata; it does not upgrade the target or call a getter.
    fn has_source_root(&self) -> bool { self.source_binding().is_some() }
    /// Actual full enclosing/code reference, acquired outside buffer locks.
    fn source_root(&self) -> Result<Option<CallbackSource>, CallbackFailure> {
        acquire(self.source_binding()).map(|source| source.map(|source| {
            // SAFETY: this original independent binding owns its declared source;
            // no opaque foreign source is decoded into a Native View receiver.
            unsafe { CallbackSource::new(source, Vec::new()) }
        }))
    }
    /// Original class/interface matching via real declarations, never getter values.
    fn matches(&self, kind: SpanKind) -> bool {
        match kind {
            SpanKind::All => true, SpanKind::NoCopy => self.no_copy(),
            SpanKind::TextWatcher => self.text_watcher().is_some(),
            SpanKind::SpanWatcher => self.span_watcher().is_some(),
            SpanKind::Character => self.character_style().is_some(),
            SpanKind::Clickable => self.clickable_span().is_some(),
            SpanKind::MetricAffecting => self.metric_affecting_span().is_some(),
            SpanKind::Replacement => self.replacement_span().is_some(),
            SpanKind::Alignment => self.alignment_span().is_some(),
            SpanKind::LeadingMargin => self.leading_margin_span().is_some(),
            SpanKind::LineHeight => self.line_height_span().is_some(),
            SpanKind::TabStop => self.tab_stop_span().is_some(),
            SpanKind::LineBackground => self.line_background_span().is_some(),
            // Actual original interface/class declarations, not leaf RTTI or
            // virtual value getters. LeadingMarginSpan2 count is NEVER read
            // merely to answer an instanceof/class-fact query.
            SpanKind::ParagraphStyle => self.paragraph_style() || self.alignment_span().is_some()
                || self.leading_margin_span().is_some() || self.line_height_span().is_some()
                || self.tab_stop_span().is_some() || self.line_background_span().is_some(),
            SpanKind::WrapTogether => self.wrap_together() || self.line_height_span().is_some()
                || self.leading_margin_span().map_or(false, LeadingMarginSpan::is_span2),
            SpanKind::UpdateAppearance => self.update_appearance() || self.update_layout()
                || self.metric_affecting_span().is_some(),
            SpanKind::UpdateLayout => self.update_layout() || self.metric_affecting_span().is_some(),
            SpanKind::Parcelable => self.parcelable_span().is_some(),
            SpanKind::Suggestion => self.is_suggestion_span(),
            SpanKind::Type(kind) => self.as_any().type_id() == kind,
        }
    }
    /// Original virtual hashCode, defaulting to this actual allocation identity.
    fn object_hash(&self) -> Result<i32, CallbackFailure> {
        Ok(self.object_identity() as u32 as i32)
    }
    /// Original virtual equals with an actual nullable other Object.
    fn object_equals(&self, other: Option<&dyn SpanObject>) -> Result<bool, CallbackFailure> {
        Ok(other.map_or(false, |other| self.object_identity() == other.object_identity()))
    }
}
#[derive(Clone)]
enum SpanValue {
    Object(Arc<dyn SpanObject>),
    // Only a span which is this SAME containing buffer. Java collects this
    // original self edge; Native stores it inward weak and materializes it
    // before any outward getSpans/snapshot result. No other span is weakened.
    SelfBuffer { object: Weak<dyn SpanObject>, concrete: TypeId },
    Null,
}
/// Resident span reference, preserving the actual shared allocation.
#[derive(Clone)]
pub struct Span(SpanValue);
struct NullSpan;
static NULL_SPAN: NullSpan = NullSpan;
impl SpanObject for NullSpan {
    fn as_any(&self) -> &dyn Any { self }
    fn object_hash(&self) -> Result<i32, CallbackFailure> { Err(native_throwable_sdk::null_pointer_failure()) }
    fn object_equals(&self, _other: Option<&dyn SpanObject>) -> Result<bool, CallbackFailure> { Err(native_throwable_sdk::null_pointer_failure()) }
}
impl Span {
    /// Resident reference to the supplied actual span allocation.
    pub fn new(object: Arc<dyn SpanObject>) -> Self { Self(SpanValue::Object(object)) }
    /// The original nullable Object value; no synthetic Android object/allocation.
    pub fn null() -> Self { Self(SpanValue::Null) }
    /// Original null Object value, distinct from any allocated span.
    pub fn is_null(&self) -> bool { matches!(self.0, SpanValue::Null) }
    /// Actual materialized span receiver; inward self entries must first materialize.
    pub fn object(&self) -> &dyn SpanObject {
        match &self.0 {
            SpanValue::Object(object) => object.as_ref(),
            SpanValue::Null => &NULL_SPAN,
            SpanValue::SelfBuffer { .. } => panic!("resident self span must be materialized before a reader"),
        }
    }
    /// Original reference equality of these same span values.
    pub fn same_object(&self, other: &Self) -> bool {
        self.identity() == other.identity()
    }
    /// Actual original allocation identity, including null identity0.
    pub fn identity(&self) -> usize {
        match &self.0 {
            SpanValue::Object(object) => object.object_identity(),
            SpanValue::SelfBuffer { object, .. } => object.as_ptr().cast::<()>() as usize,
            SpanValue::Null => 0,
        }
    }
    /// Original class-fact query, never a business getter or weak-target callback.
    pub fn matches(&self, kind: SpanKind) -> bool {
        match &self.0 {
            SpanValue::Object(object) => object.matches(kind),
            SpanValue::SelfBuffer { concrete, .. } => matches!(kind, SpanKind::All)
                || matches!(kind, SpanKind::Type(wanted) if wanted == *concrete),
            SpanValue::Null => kind == SpanKind::All,
        }
    }
    /// Nullable argument for the original Object.equals callback. Null is not
    /// represented as a fake leaf object in the real virtual callback.
    pub fn object_argument(&self) -> Option<&dyn SpanObject> {
        if self.is_null() { None } else { Some(self.object()) }
    }
    pub(in crate::native_spannable) fn source_root(&self) -> Result<Option<CallbackSource>, CallbackFailure> {
        match &self.0 { SpanValue::Object(object) => require_source(object.has_source_root(), object.source_root()?), _ => Ok(None) }
    }

    /// Turns only the containing buffer's self span into its inward field form.
    /// # Safety
    /// identity is the SAME stock String/Builder buffer with no watcher/style
    /// facets. This result is stored ONLY in that buffer's resident table; every
    /// outward query or callback materializes the real object before publication.
    #[doc(hidden)]
    pub unsafe fn inward_self(&self, identity: usize) -> Self {
        match &self.0 {
            SpanValue::Object(object) if self.identity() == identity => Self(SpanValue::SelfBuffer {
                object: Arc::downgrade(object), concrete: object.as_any().type_id() }),
            _ => self.clone(),
        }
    }
    /// Same original object, strongly retained before a table value can escape.
    pub fn materialize(&self) -> Result<Self, CallbackFailure> {
        match &self.0 {
            SpanValue::SelfBuffer { object, .. } => object.upgrade().map(Self::new).ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "original text self-span allocation retired"))),
            _ => Ok(self.clone()),
        }
    }
    /// Root before snapshot admission, not only on entry into a later callback.
    pub fn rooted(&self) -> Result<SpanLease, CallbackFailure> {
        let span = self.materialize()?;
        let source = span.source_root()?;
        Ok(SpanLease { span, source })
    }
}
/// Public/snapshot span lease; original span drops before its supplying code root.
#[derive(Clone)]
pub struct SpanLease { span: Span, source: Option<CallbackSource> }
impl SpanLease {
    /// Same span value borrowed while its whole source lease remains live.
    pub fn span(&self) -> &Span { &self.span }
    /// Calls this exact already accepted entry with its original receiver receipts.
    /// The whole old array remains held by the caller across every callback.
    pub fn call_in_borrow<T>(&self, callback: impl FnOnce(&dyn SpanObject, &CallbackBorrow<'_>)
        -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
        let native;
        let source = match &self.source {
            Some(source) => source,
            None => {
                // SAFETY: rooted() validated this explicit source-free Native leaf.
                // Its physical allocation remains accepted; it declares no View receipt.
                native = unsafe { CallbackSource::new(SourceLease::Rust(Arc::new(self.span.clone())), Vec::new()) };
                &native
            },
        };
        let target = self.span.identity();
        // SAFETY: source and span are the same original independently accepted entry.
        let borrow = unsafe { CallbackBorrow::from_source(target, source) };
        callback(self.span.object(), &borrow)
    }
    /// Executes the original callback outside buffer locks; failure keeps the same
    /// callback source through readout and its eventual destruction return.
    pub fn call<T>(&self, callback: impl FnOnce(&dyn SpanObject) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        callback(self.span.object())
    }
}
/// Roots the whole original array before the first span/field/callback read.
pub fn rooted_span_snapshot(spans: Vec<Span>) -> Result<Vec<SpanLease>, CallbackFailure> {
    let mut rooted = Vec::new();
    let length = spans.len();
    let mut spans = spans.into_iter();
    if rooted.try_reserve_exact(length).is_err() {
        return Err(native_throwable_sdk::out_of_memory_failure());
    }
    while let Some(span) = spans.next() {
        match span.rooted() {
            Ok(span) => rooted.push(span),
            Err(failure) => return Err(failure),
        }
    }
    Ok(rooted)
}
pub(in crate::native_spannable) fn acquire(binding: Option<&SourceBinding>) -> Result<Option<SourceLease>, CallbackFailure> {
    match binding {
        None => Ok(None),
        Some(binding) => binding.rooted_shared().map(SourceLease::Foreign).map(Some).ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported, "original span enclosing source retired"))),
    }
}
pub(in crate::native_spannable) fn require_source<T>(required: bool, source: Option<T>)
    -> Result<Option<T>, CallbackFailure> {
    if required && source.is_none() { return Err(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported, "original text callback enclosing allocation retired"))); }
    Ok(source)
}
/// Resident text; owners use this inward form in mText, not an escaping lease.
#[derive(Clone)]
pub struct TextRef(Arc<dyn Text>);
impl TextRef {
    /// Internal resident reference; temporary or public return uses rooted().
    pub fn new(text: Arc<dyn Text>) -> Self { Self(text) }
    /// Same actual text borrowed without creating an escaped lease.
    pub fn text(&self) -> &dyn Text { self.0.as_ref() }
    /// The same resident reference held by a CharSequence array element.
    pub(crate) fn shared_text(&self) -> Arc<dyn Text> { self.0.clone() }
    /// Original reference equality of the represented text objects.
    pub fn same_object(&self, other: &Self) -> bool {
        self.0.object_identity() == other.0.object_identity()
    }
    /// Clone the same text allocation into an owned return value.
    pub fn rooted(&self) -> TextLease {
        TextLease::new(self.clone())
    }

}
/// The original NoCopySpan marker allocation, shared by IMM and Selection.
pub struct NoCopySpan { _allocation: u8 }
impl NoCopySpan {
    /// One original NoCopySpan.Concrete marker allocation.
    pub fn new() -> Arc<Self> { Arc::new(Self { _allocation: 0 }) }
    /// Same marker as a resident span value, not another marker allocation.
    pub fn span(marker: &Arc<Self>) -> Span { Span::new(marker.clone()) }
}
impl SpanObject for NoCopySpan {
    fn as_any(&self) -> &dyn Any { self }
    fn no_copy(&self) -> bool { true }
}
