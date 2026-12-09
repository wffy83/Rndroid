// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StringBlock.applyStyles. Resource lookup stays at its original call sites;
//! no consuming TypedArray can choose a plain-text bypass or a second cache.
#[cfg(native_framework_libcore)]
use crate::native_integer;
#[cfg(not(native_framework_libcore))]
use native_integer_client as native_integer;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_apk_assets::{height::Height, string_block::{StringBlock, StyleIds}, StringBlockResources};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{Annotation, Span, Spannable, SpannableString, SpannedString,
    Text, TextRange, TextRef, TruncateAt};
use crate::native_text_style::{AbsoluteSizeSpan, BackgroundColorSpan, BulletSpan,
    ForegroundColorSpan, RelativeSizeSpan, StrikethroughSpan, StyleSpan,
    SubscriptSpan, SuperscriptSpan, TextAppearanceSpan, TypefaceSpan,
    UnderlineSpan, URLSpan};
use std::sync::{Arc, Mutex};
use once_cell::sync::Lazy;

// Original literal String, not a new equal family String for every span.
static MONOSPACE: Lazy<Arc<Vec<u16>>> = Lazy::new(|| Arc::new("monospace".to_utf16_vec()));

fn starts(value: &[u16], known: &str) -> bool {
    value.iter().copied().take(known.len()).eq(known.encode_utf16())
}
fn substring(value: &[u16], start: usize, end: usize)
    -> Result<Arc<Vec<u16>>, CallbackFailure> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(end - start).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    copy.extend_from_slice(&value[start..end]);
    Ok(Arc::new(copy))
}
fn subtag(full: &[u16], attribute: &str) -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> {
    let attribute = attribute.to_utf16_vec();
    let Some(start) = full.windows(attribute.len()).position(|value| value == attribute) else {
        return Ok(None);
    };
    let start = start + attribute.len();
    let end = full[start..].iter().position(|value| *value == 59)
        .map_or(full.len(), |end| start + end);
    substring(full, start, end).map(Some)
}
fn set(buffer: &SpannableString, span: Span, start: i32, end: i32)
    -> Result<(), CallbackFailure> {
    buffer.set_span(span, TextRange { start, end }, 0x21)
}
fn paragraph(buffer: &SpannableString, span: Span, mut start: i32, mut end: i32)
    -> Result<(), CallbackFailure> {
    let length = Text::len(buffer)?;
    if start != 0 && start != length && Text::char_at(buffer, start.wrapping_sub(1))? != 10 {
        start = start.wrapping_sub(1);
        while start > 0 {
            if Text::char_at(buffer, start.wrapping_sub(1))? == 10 { break; }
            start = start.wrapping_sub(1);
        }
    }
    if end != 0 && end != length && Text::char_at(buffer, end.wrapping_sub(1))? != 10 {
        end = end.wrapping_add(1);
        while end < length {
            if Text::char_at(buffer, end.wrapping_sub(1))? == 10 { break; }
            end = end.wrapping_add(1);
        }
    }
    buffer.set_span(span, TextRange { start, end }, 0x33)
}
fn color(value: &[u16], foreground: bool, resources: &dyn StringBlockResources)
    -> Result<Span, CallbackFailure> {
    let mut color = 0xff00_0000;
    if !value.is_empty() {
        if value[0] == 64 {
            let resources = resources.system_resources()?;
            // Original getSystem precedes substring; getIdentifier then
            // decides whether the same Resources colour loader is called.
            let name = substring(value, 1, value.len())?;
            let identifier = resources.identifier(&name)?;
            if identifier != 0 {
                let colors = resources.color_state_list(identifier)?;
                if foreground {
                    return Ok(Span::new(TextAppearanceSpan::new(None, 0, 0, Some(colors), None)));
                }
                color = colors.default_color();
            }
        } else {
            match crate::native_color_space::parse_color(Some(value)) {
                Ok(parsed) => color = parsed,
                Err(cause) if native_throwable_sdk::has_catch_membership(&cause,
                    native_throwable_sdk::CatchMembership::IllegalArgument) => (),
                Err(cause) => return Err(cause),
            }
        }
    }
    Ok(if foreground { Span::new(ForegroundColorSpan::new(color)) }
        else { Span::new(BackgroundColorSpan::new(color)) })
}

pub(in crate::native_apk_assets) fn apply(block: &StringBlock, string: TextRef, styles: &[i32],
    ids: &Arc<Mutex<StyleIds>>, resources: &dyn StringBlockResources)
    -> Result<Option<TextRef>, CallbackFailure> {
    if styles.is_empty() { return Ok(Some(string)); }
    let buffer = SpannableString::new(string.text(), false)?;
    for run in styles.chunks_exact(3) {
        let (id, start, end) = (run[0], run[1], run[2].wrapping_add(1));
        // The original shared StyleIDs fields are read for this run, without
        // keeping their monitor over Application, Resources or span mutation.
        let known = ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).position(id);
        let span = match known {
            Some(0) => Some(Span::new(StyleSpan::new(1, resources.font_weight_adjustment()?))),
            Some(1) => Some(Span::new(StyleSpan::from_style(2))),
            Some(2) => Some(Span::new(UnderlineSpan::new())),
            Some(3) => Some(Span::new(TypefaceSpan::from_family(Some(
                MONOSPACE.clone())))),
            Some(4) => Some(Span::new(RelativeSizeSpan::new(1.25))),
            Some(5) => Some(Span::new(RelativeSizeSpan::new(0.8))),
            Some(6) => Some(Span::new(SubscriptSpan::new())),
            Some(7) => Some(Span::new(SuperscriptSpan::new())),
            Some(8) => Some(Span::new(StrikethroughSpan::new())),
            Some(9) => { paragraph(&buffer, Span::new(BulletSpan::new(10)), start, end)?; None }
            Some(10) => {
                buffer.set_span(TruncateAt::Marquee.span(), TextRange { start, end }, 0x12)?;
                None
            }
            _ => {
                let Some(tag) = block.tag(id)? else { return Ok(None); };
                if starts(&tag, "font;") {
                    if let Some(value) = subtag(&tag, ";height=")? {
                        let size = native_integer::parse_int(Some(&value))?;
                        paragraph(&buffer, Span::new(Height::new(size)), start, end)?;
                    }
                    if let Some(value) = subtag(&tag, ";size=")? {
                        let size = native_integer::parse_int(Some(&value))?;
                        set(&buffer, Span::new(AbsoluteSizeSpan::new(size, true)), start, end)?;
                    }
                    for (attribute, foreground) in [(";fgcolor=", true), (";color=", true), (";bgcolor=", false)] {
                        if let Some(value) = subtag(&tag, attribute)? {
                            set(&buffer, color(&value, foreground, resources)?, start, end)?;
                        }
                    }
                    if let Some(value) = subtag(&tag, ";face=")? {
                        set(&buffer, Span::new(TypefaceSpan::from_family(Some(value))), start, end)?;
                    }
                } else if starts(&tag, "a;") {
                    if let Some(value) = subtag(&tag, ";href=")? {
                        set(&buffer, Span::new(URLSpan::new(Some(value))), start, end)?;
                    }
                } else if starts(&tag, "annotation;") {
                    let mut position = tag.iter().position(|value| *value == 59).unwrap_or(tag.len());
                    while position < tag.len() {
                        let Some(equal) = tag[position..].iter().position(|value| *value == 61)
                            .map(|index| position + index) else { break; };
                        let next = tag[equal..].iter().position(|value| *value == 59)
                            .map_or(tag.len(), |index| equal + index);
                        let key = substring(&tag, position + 1, equal)?;
                        let value = substring(&tag, equal + 1, next)?;
                        set(&buffer, Span::new(Annotation::new(Some(key), Some(value))), start, end)?;
                        position = next;
                    }
                }
                None
            }
        };
        if let Some(span) = span { set(&buffer, span, start, end)?; }
    }
    Ok(Some(TextRef::new(SpannedString::new(buffer.as_ref(), false)?)))
}
