// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseKeyListener deletion on the editor's live Editable.
use super::word_iterator::{character_before, WordIterator};
use native_handler_runtime::CallbackFailure;
use crate::native_key_event::KeyEvent;
use crate::native_spannable::{selection::{self, PositionIterator}, Editable, PlainText, SpanKind, TextRange};

const SHIFT_ON: i32 = 0x01;
const ALT_ON: i32 = 0x02;
const SHIFT_LOCKED: i32 = 0x100;
const ALT_LOCKED: i32 = 0x200;
const CTRL: i32 = 0x1000;
const SHIFT_ALT_CTRL: i32 = 0xc1 | 0x32 | 0x7000;
const MODIFIERS: i32 = 0x0007_70ff;

const LINE_FEED: i32 = 0x0a;
const CARRIAGE_RETURN: i32 = 0x0d;
const KEYCAP: i32 = 0x20e3;
const ZWJ: i32 = 0x200d;
const CANCEL_TAG: i32 = 0xe007f;

extern "C" {
    fn u_hasBinaryProperty(codepoint: i32, property: i32) -> i8;
    fn u_getCombiningClass(codepoint: i32) -> u8;
}

fn variation_selector(codepoint: i32) -> bool {
    unsafe { u_hasBinaryProperty(codepoint, 36) != 0 }
}

fn emoji(codepoint: i32) -> bool {
    unsafe { u_hasBinaryProperty(codepoint, 57) != 0 }
}

fn emoji_modifier(codepoint: i32) -> bool {
    unsafe { u_hasBinaryProperty(codepoint, 59) != 0 }
}

fn emoji_modifier_base(codepoint: i32) -> bool {
    matches!(codepoint, 0x1f91d | 0x1f93c) || unsafe { u_hasBinaryProperty(codepoint, 60) != 0 }
}

fn regional_indicator(codepoint: i32) -> bool {
    (0x1f1e6..=0x1f1ff).contains(&codepoint)
}

fn keycap_base(codepoint: i32) -> bool {
    matches!(codepoint, 0x23 | 0x2a | 0x30..=0x39)
}

/// The original View's layout and Paint used by the deletion shortcuts.
pub trait KeyDeletionTarget {
    /// Returns the actual line containing the selection, when no offset mapping
    /// intervenes between the displayed Layout and the Editable.
    fn deletion_line(&self, selection: i32) -> Result<Option<TextRange>, CallbackFailure>;
    /// Paint.getTextRunCursor(CURSOR_AFTER) on that View's current Paint.
    fn forward_deletion_cursor(&self, content: &dyn Editable, offset: i32, length: i32)
        -> Result<i32, CallbackFailure>;
}

pub(super) fn delete(target: &dyn KeyDeletionTarget, content: &dyn Editable, event: &KeyEvent,
    forward: bool) -> Result<bool, CallbackFailure> {
    let raw_meta = event.meta_state();
    if KeyEvent::normalize_meta_state(raw_meta & !SHIFT_ALT_CTRL) & MODIFIERS != 0 {
        return Ok(false);
    }
    let text = content.as_text();
    let start = selection::get_selection_start(Some(text))?;
    let end = selection::get_selection_end(Some(text))?;
    if start != end {
        remove(content, start, end)?;
        return Ok(true);
    }

    // The selected FULL/SPECIAL_FUNCTION maps use chorded modifiers, so the
    // text buffer's toggled SHIFT/ALT spans are not consulted for this event.
    let shift = raw_meta & (SHIFT_ON | SHIFT_LOCKED) == SHIFT_ON;
    let alt = raw_meta & (ALT_ON | ALT_LOCKED) == ALT_ON;
    if raw_meta & CTRL != 0 {
        if shift || alt {
            return Ok(false);
        }
        return delete_word(content, start, forward);
    }
    if alt {
        if let Some(line) = target.deletion_line(start)? {
            remove(content, start, if forward { line.end } else { line.start })?;
            return Ok(true);
        }
    }
    let next = if forward {
        let length = text.len()?;
        if start >= length - 1 {
            length
        } else {
            let offset = target.forward_deletion_cursor(content, start, length)?;
            adjust_for_replacement(content, offset, true)?
        }
    } else {
        backspace_offset(content, start)?
    };
    if start == next {
        return Ok(false);
    }
    remove(content, start, next)?;
    Ok(true)
}

fn remove(content: &dyn Editable, first: i32, second: i32) -> Result<(), CallbackFailure> {
    let empty = PlainText::from_owned(Vec::new());
    content.replace(TextRange { start: first.min(second), end: first.max(second) },
        empty.text(), TextRange { start: 0, end: 0 })
}

fn delete_word(content: &dyn Editable, offset: i32, forward: bool) -> Result<bool, CallbackFailure> {
    let text = content.as_text();
    let length = text.len()?;
    if (!forward && offset == 0) || (forward && offset == length) {
        return Ok(false);
    }
    let range = if forward { TextRange { start: offset, end: length } }
        else { TextRange { start: 0, end: offset } };
    let words = WordIterator::new(text, range)?;
    let boundary = if forward { words.following(offset)? } else { words.preceding(offset)? };
    let edge = if boundary == -1 { if forward { length } else { 0 } } else { boundary };
    remove(content, offset, edge)?;
    Ok(true)
}

fn adjust_for_replacement(content: &dyn Editable, mut offset: i32,
    forward: bool) -> Result<i32, CallbackFailure> {
    let spans = content.as_spannable();
    let replacements = spans.get_spans(TextRange { start: offset, end: offset },
        Some(SpanKind::Replacement), false)?;
    for span in replacements {
        let start = spans.span_start(&span)?;
        let end = spans.span_end(&span)?;
        if start < offset && offset < end {
            offset = if forward { end } else { start };
        }
    }
    Ok(offset)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BackspaceState {
    Start,
    LineFeed,
    Keycap,
    KeycapWithVariation(i32),
    Modifier,
    ModifierWithVariation(i32),
    Variation,
    Emoji,
    Joiner,
    JoinerWithVariation(i32),
    OddRegionalIndicator,
    EvenRegionalIndicator,
    TagSequence,
    Finished,
}

fn backspace_offset(content: &dyn Editable, offset: i32) -> Result<i32, CallbackFailure> {
    if offset <= 1 {
        return Ok(0);
    }
    let text = content.as_text();
    let mut scan = offset;
    let mut units = 0;
    use BackspaceState::*;
    let mut state = Start;
    while scan > 0 && state != Finished {
        let (codepoint, width) = character_before(text, scan)?;
        scan -= width;
        state = match state {
            Start => {
                units = width;
                match codepoint {
                    LINE_FEED => LineFeed,
                    _ if variation_selector(codepoint) => Variation,
                    _ if regional_indicator(codepoint) => OddRegionalIndicator,
                    _ if emoji_modifier(codepoint) => Modifier,
                    KEYCAP => Keycap,
                    _ if emoji(codepoint) => Emoji,
                    CANCEL_TAG => TagSequence,
                    _ => Finished,
                }
            }
            LineFeed => {
                if codepoint == CARRIAGE_RETURN {
                    units += 1;
                }
                Finished
            }
            OddRegionalIndicator if regional_indicator(codepoint) => {
                units += 2;
                EvenRegionalIndicator
            }
            EvenRegionalIndicator if regional_indicator(codepoint) => {
                units -= 2;
                OddRegionalIndicator
            }
            Keycap if variation_selector(codepoint) => KeycapWithVariation(width),
            Keycap if keycap_base(codepoint) => {
                units += width;
                Finished
            }
            KeycapWithVariation(variation) if keycap_base(codepoint) => {
                units += variation + width;
                Finished
            }
            Modifier if variation_selector(codepoint) => ModifierWithVariation(width),
            Modifier if emoji_modifier_base(codepoint) => {
                units += width;
                Emoji
            }
            ModifierWithVariation(variation) if emoji_modifier_base(codepoint) => {
                units += variation + width;
                Finished
            }
            Variation if emoji(codepoint) => {
                units += width;
                Emoji
            }
            Variation => {
                if !variation_selector(codepoint) && unsafe { u_getCombiningClass(codepoint) == 0 } {
                    units += width;
                }
                Finished
            }
            Emoji if codepoint == ZWJ => Joiner,
            Joiner if emoji(codepoint) => {
                units += width + 1;
                if emoji_modifier(codepoint) { Modifier } else { Emoji }
            }
            Joiner if variation_selector(codepoint) => JoinerWithVariation(width),
            JoinerWithVariation(variation) if emoji(codepoint) => {
                units += variation + 1 + width;
                Emoji
            }
            TagSequence if (0xe0020..=0xe007e).contains(&codepoint) => {
                units += 2;
                TagSequence
            }
            TagSequence if emoji(codepoint) => {
                units += width;
                Finished
            }
            TagSequence => {
                units = 2;
                Finished
            }
            _ => Finished,
        };
    }
    adjust_for_replacement(content, offset - units, false)
}
