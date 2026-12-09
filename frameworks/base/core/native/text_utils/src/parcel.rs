// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TextUtils Parcelable CharSequence layout. Concrete span payloads stay with their owners.
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{Annotation, PlainText, Span, SpanKind, Spannable, SpannableString, TextRange, TextRef};
use crate::native_text_style::*;

fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    proxy::write_int(parcel, value).map_err(status_to_callback_failure)
}

/// Original writeToParcel: String8 payload and framework Parcelable spans with their ranges.
pub fn write_char_sequence(value: Option<&TextRef>, destination: &mut BorrowedParcel<'_>, flags: i32)
    -> Result<(), CallbackFailure> {
    let spanned = value.and_then(|value| value.text().spanned());
    write_int(destination, i32::from(spanned.is_none()))?;
    let string = value.map(|value| value.text().to_utf16()).transpose()?;
    proxy::write_string8_utf16(destination, string.as_deref()).map_err(status_to_callback_failure)?;
    if let Some(spanned) = spanned {
        let end = spanned.as_text().len()?;
        let spans = spanned.get_spans_rooted(TextRange { start: 0, end }, Some(SpanKind::All), false)?;
        for span in spans {
            span.call(|object| {
                let parcelable = if let Some(style) = object.character_style() {
                    style.underlying()?.and_then(CharacterStyle::parcelable_span)
                } else {
                    object.parcelable_span()
                };
                let Some(parcelable) = parcelable else { return Ok(()); };
                let kind = parcelable.span_type_id()?;
                if !(1..=29).contains(&kind) {
                    return Ok(());
                }
                write_int(destination, kind)?;
                parcelable.write_to_parcel_internal(Some(destination), flags)?;
                write_int(destination, spanned.span_start(span.span())?)?;
                write_int(destination, spanned.span_end(span.span())?)?;
                write_int(destination, spanned.span_flags(span.span())?)
            })?;
        }
        write_int(destination, 0)?;
    }
    Ok(())
}

/// Original CHAR_SEQUENCE_CREATOR, retaining concrete style and range on styled input.
pub fn read_char_sequence(source: &BorrowedParcel<'_>) -> Result<Option<TextRef>, CallbackFailure> {
    let kind = proxy::read_int(source);
    let Some(string) = proxy::read_string8_original(source)? else { return Ok(None); };
    let string = PlainText::from_owned(string);
    if kind == 1 {
        return Ok(Some(string));
    }
    let (styled, root) = SpannableString::new_with_source(string.text(), false)?;
    loop {
        let kind: i32 = source.read().map_err(|status| status_to_callback_failure(status.into()))?;
        if kind == 0 {
            return Ok(Some(root.resident()));
        }
        let span = read_span(source, kind)?;
        let start = proxy::read_int(source);
        let end = proxy::read_int(source);
        let flags = proxy::read_int(source);
        styled.set_span(span, TextRange { start, end }, flags)?;
    }
}

fn read_span(source: &BorrowedParcel<'_>, kind: i32) -> Result<Span, CallbackFailure> {
    let source = Some(source);
    Ok(match kind {
        1 => Span::new(AlignmentStandard::from_parcel(source)?),
        2 => Span::new(ForegroundColorSpan::from_parcel(source)?),
        3 => Span::new(RelativeSizeSpan::from_parcel(source)?),
        4 => Span::new(ScaleXSpan::from_parcel(source)?),
        5 => Span::new(StrikethroughSpan::from_parcel(source)),
        6 => Span::new(UnderlineSpan::from_parcel(source)),
        7 => Span::new(StyleSpan::from_parcel(source)?),
        8 => Span::new(BulletSpan::from_parcel(source)?),
        9 => Span::new(QuoteSpan::from_parcel(source)?),
        10 => Span::new(LeadingMarginStandard::from_parcel(source)?),
        11 => Span::new(URLSpan::from_parcel(source)?),
        12 => Span::new(BackgroundColorSpan::from_parcel(source)?),
        13 => Span::new(TypefaceSpan::from_parcel(source)?),
        14 => Span::new(SuperscriptSpan::from_parcel(source)),
        15 => Span::new(SubscriptSpan::from_parcel(source)),
        16 => Span::new(AbsoluteSizeSpan::from_parcel(source)?),
        17 => Span::new(TextAppearanceSpan::from_parcel(source)?),
        18 => Span::new(Annotation::from_parcel(source)?),
        20 => Span::new(SpellCheckSpan::from_parcel(source)?),
        21 => Span::new(SuggestionRangeSpan::from_parcel(source)?),
        27 => Span::new(LineBackgroundStandard::from_parcel(source)?),
        28 => Span::new(LineHeightStandard::from_parcel(source)?),
        _ => return Err(native_throwable_sdk::runtime_exception_message(Some(
            &format!("bogus span encoding {kind}").encode_utf16().collect::<Vec<_>>(),
        ))),
    })
}
