// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TextKeyListener and its FULL/SPECIAL_FUNCTION hardware keyboard path.
use super::{key_deletion, KeyDeletionTarget};
use native_handler_runtime::CallbackFailure;
use crate::native_input_event::InputEvent as _;
use crate::native_key_event::KeyEvent;
use crate::native_spannable::{Editable, NoCopySpan, Span, SpanChange, SpanObject, SpanWatcher, Spannable, TextRange};
use once_cell::sync::Lazy;
use std::{any::Any, sync::{Arc, Mutex}};

/// Original automatic-capitalization choices, in the ordinal order used by
/// TextKeyListener's shared instance slots and text input-type flags.
#[derive(Clone, Copy)]
#[repr(usize)]
pub enum Capitalize {
    /// No automatic capitalization.
    None,
    /// Capitalize at the beginning of sentences.
    Sentences,
    /// Capitalize at the beginning of words.
    Words,
    /// Capitalize all characters.
    Characters
}
/// Actual KeyListener capability of the same SpanObject, not a new key engine.
pub trait KeyListener: SpanObject {
    /// Original getInputType result used to select the editor's input mode.
    fn input_type(&self) -> i32;
    /// Retains this same listener object as the Span installed on the Editable.
    fn span(self: Arc<Self>) -> Span;
    /// Returns this listener's actual InputFilter capability when present;
    /// None preserves the original non-InputFilter case in TextView.setFilters.
    fn input_filter(&self) -> Option<Arc<dyn crate::native_spannable::InputFilter>> { None }
    /// Original KeyListener.onKeyDown on the editor's Editable.
    fn on_key_down(&self, _target: &dyn KeyDeletionTarget, _content: &dyn Editable, _key_code: i32, _event: &KeyEvent)
        -> Result<bool, CallbackFailure> { Err(unpaired("KeyListener.onKeyDown")) }
    /// Original KeyListener.onKeyOther on the editor's Editable.
    fn on_key_other(&self, content: &dyn Editable, event: &KeyEvent) -> Result<bool, CallbackFailure>;
    /// Original KeyListener.onKeyUp on the editor's Editable.
    fn on_key_up(&self, _content: &dyn Editable, _key_code: i32, _event: &KeyEvent)
        -> Result<bool, CallbackFailure> { Err(unpaired("KeyListener.onKeyUp")) }
}

fn unpaired(operation: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("Unpaired: original {operation}")))
}

// QwertyKeyListener.OLD_SEL_START, its class-static NoCopySpan.Concrete.
static OLD_SEL_START: Lazy<Span> = Lazy::new(|| Span::new(NoCopySpan::new()));
const KEYBOARD_FULL: i32 = 4;
const KEYBOARD_SPECIAL_FUNCTION: i32 = 5;
const KEYCODE_DEL: i32 = 67;
const KEYCODE_FORWARD_DEL: i32 = 112;
const SPAN_MARK_MARK: i32 = 0x11;
const SPAN_EXCLUSIVE_EXCLUSIVE: i32 = 0x21;

/// Original KeyEvent.getKeyCharacterMap(): the event device, else the virtual keyboard.
pub(super) fn key_character_map(event: &KeyEvent) -> Result<Arc<crate::native_framework_input_device::InputDevice>, CallbackFailure> {
    let device_id = event.device_id();
    crate::native_input_manager_global::device_for_key_character_map(device_id)?.ok_or_else(||
        native_throwable_sdk::runtime_exception_declared_message("android.view.KeyCharacterMap$UnavailableException",
            Some(&format!("Could not load key character map for device {device_id}").encode_utf16().collect::<Vec<_>>())))
}

/// Original TextKeyListener.getKeyListener: FULL and SPECIAL_FUNCTION maps select
/// QwertyKeyListener.getInstanceForFullKeyboard() (no auto-text, no auto-cap).
fn require_full_keyboard(event: &KeyEvent) -> Result<Arc<crate::native_framework_input_device::InputDevice>, CallbackFailure> {
    let map = key_character_map(event)?;
    match map.key_character_map_keyboard_type() {
        KEYBOARD_FULL | KEYBOARD_SPECIAL_FUNCTION => Ok(map),
        _ => Err(unpaired("TextKeyListener ALPHA/NUMERIC/Null KeyListener selection")),
    }
}

/// Original QwertyKeyListener.onKeyDown for the full-keyboard instance. Its preference read
/// only feeds auto-text/auto-cap, which this instance never applies.
fn qwerty_full_key_down(target: &dyn KeyDeletionTarget, content: &dyn Editable, code: i32, event: &KeyEvent,
    map: &crate::native_framework_input_device::InputDevice) -> Result<bool, CallbackFailure> {
    use crate::native_spannable::selection;
    let text = content.as_text();
    let spannable = content.as_spannable();
    let (a, b) = (selection::get_selection_start(Some(text))?, selection::get_selection_end(Some(text))?);
    let (mut sel_start, mut sel_end) = (a.min(b), a.max(b));
    if sel_start < 0 || sel_end < 0 {
        sel_start = 0; sel_end = 0;
        selection::set_selection_range(spannable, 0, 0)?;
    }
    let active = &MARKERS[0];
    let (active_start, active_end) = (spannable.span_start(active)?, spannable.span_end(active)?);
    // MetaKeyKeyListener.getMetaState(text, event): FULL maps are chorded, so only the event.
    let mut character = map.mapped_unicode_character(code, KeyEvent::normalize_meta_state(event.meta_state()));
    if character == 0xef01 || character == 0xef00 {
        return Err(unpaired("QwertyKeyListener picker/hex input"));
    }
    if character != 0 {
        let mut dead = character < 0;
        character &= i32::MAX;
        if active_start == sel_start && active_end == sel_end {
            let composed = if sel_end - sel_start == 1 {
                crate::native_framework_input_device::dead_character(text.char_at(sel_start)?, character as u16)?
            } else {
                0
            };
            if character == composed && event.repeat_count() > 0 {
                return Ok(true);
            }
            if composed != 0 {
                character = composed;
                dead = false;
            } else {
                selection::set_selection(spannable, sel_end)?;
                spannable.remove_span(active, 0)?;
                sel_start = sel_end;
            }
        }
        if sel_start != sel_end { selection::set_selection(spannable, sel_end)?; }
        spannable.set_span(OLD_SEL_START.clone(), TextRange { start: sel_start, end: sel_start }, SPAN_MARK_MARK)?;
        let typed = crate::native_spannable::PlainText::from_owned(vec![character as u16]);
        content.replace(TextRange { start: sel_start, end: sel_end }, typed.text(), TextRange { start: 0, end: 1 })?;
        let old_start = spannable.span_start(&OLD_SEL_START)?;
        let sel_end = selection::get_selection_end(Some(text))?;
        if old_start < sel_end {
            let inserted = TextRange { start: old_start, end: sel_end };
            spannable.set_span(MARKERS[3].clone(), inserted, SPAN_EXCLUSIVE_EXCLUSIVE)?;
            if dead {
                selection::set_selection_range(spannable, old_start, sel_end)?;
                spannable.set_span(active.clone(), inserted, SPAN_EXCLUSIVE_EXCLUSIVE)?;
            }
        }
        crate::native_text_method::meta_key::adjust_after_keypress(Some(spannable))?;
        return Ok(true);
    }
    // The DEL auto-text undo reads Replaced spans, which only auto-text creates.
    base_key_down(target, content, code, event)
}

/// Original BaseKeyListener.onKeyDown: DEL backspace, then MetaKeyKeyListener.
fn base_key_down(target: &dyn KeyDeletionTarget, content: &dyn Editable, code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
    let handled = match code {
        KEYCODE_DEL => key_deletion::delete(target, content, event, false)?,
        KEYCODE_FORWARD_DEL => key_deletion::delete(target, content, event, true)?,
        _ => false,
    };
    if handled {
        crate::native_text_method::meta_key::adjust_after_keypress(Some(content.as_spannable()))?;
        return Ok(true);
    }
    crate::native_text_method::meta_key::on_key_down(Some(content.as_spannable()), code)
}

fn base_key_other(content: &dyn Editable, event: &KeyEvent) -> Result<bool, CallbackFailure> {
    use crate::native_spannable::selection;
    if event.action() != 2 || event.key_code() != 0 {
        return Ok(false);
    }
    let text = content.as_text();
    let start = selection::get_selection_start(Some(text))?;
    let end = selection::get_selection_end(Some(text))?;
    let Some(characters) = event.characters() else {
        return Ok(false);
    };
    let length = characters.len() as i32;
    let characters = crate::native_spannable::PlainText::from_owned(characters);
    content.replace(TextRange { start: start.min(end), end: start.max(end) }, characters.text(),
        TextRange { start: 0, end: length })?;
    Ok(true)
}
/// Original fields. Preferences stay uninitialized until the original key path
/// asks getPrefs; construction does not register its SettingsObserver.
pub struct TextKeyListener {
    auto_cap: Capitalize, auto_text: bool,
    preferences: Mutex<Preferences>,
}
// Original nullable fields start uninitialized. No selected cold caller asks
// getPrefs/initPrefs: resolver_weak is the original weak-object field, not a
// strong ContentResolver substitute or a fabricated Settings registration.
#[derive(Default)]
struct Preferences{_value:i32,_initialized:bool,resolver_weak:Option<native_application_abi::SharedReference>,
    _observer:Option<native_application_abi::SharedReference>}
static INSTANCES: Lazy<[Mutex<Option<Arc<TextKeyListener>>>; 8]> =
    Lazy::new(|| std::array::from_fn(|_| Mutex::new(None)));
// The four original class-static NoCopySpan.Concrete objects, in class order.
static MARKERS: Lazy<[Span; 4]> = Lazy::new(|| std::array::from_fn(|_| Span::new(NoCopySpan::new())));
impl TextKeyListener {
    /// Returns the original class-static instance for this capitalization and
    /// correction pair. Cold creation leaves preference observation uninitialized.
    pub fn get_instance(auto_text: bool, auto_cap: Capitalize) -> Arc<Self> {
        let _ = &*MARKERS;
        let offset = auto_cap as usize * 2 + usize::from(auto_text);
        INSTANCES[offset].lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| Arc::new(Self { auto_cap, auto_text,
                preferences: Mutex::new(Preferences::default()) })).clone()
    }
    /// Returns the shared default instance with no auto-correction or capitalization.
    pub fn default_instance() -> Arc<Self> { Self::get_instance(false, Capitalize::None) }
    /// Original release's first mResolver != null guard. Cold construction
    /// never initializes preferences, so it leaves all fields untouched. The
    /// occupied weak resolver/observer path must use the original unregister
    /// protocol before clearing fields and is not claimed by this cold batch.
    pub fn release(&self)->Result<(),CallbackFailure>{
        let has_resolver=self.preferences.lock().unwrap_or_else(std::sync::PoisonError::into_inner).resolver_weak.is_some();
        if has_resolver{return Err(CallbackFailure::new(UnpairedPreferencesRelease));}
        Ok(())
    }
}
#[derive(Debug)]
struct UnpairedPreferencesRelease;
impl std::fmt::Display for UnpairedPreferencesRelease{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{out.write_str("Unpaired: initialized TextKeyListener weak resolver/observer release")}
}
impl std::error::Error for UnpairedPreferencesRelease{}
impl KeyListener for TextKeyListener {
    fn span(self: Arc<Self>) -> Span { Span::new(self) }
    fn on_key_down(&self, target: &dyn KeyDeletionTarget, content: &dyn Editable, key_code: i32, event: &KeyEvent)
        -> Result<bool, CallbackFailure> {
        let map = require_full_keyboard(event)?;
        qwerty_full_key_down(target, content, key_code, event, &map)
    }
    fn on_key_other(&self, content: &dyn Editable, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        require_full_keyboard(event)?;
        base_key_other(content, event)
    }
    fn on_key_up(&self, content: &dyn Editable, key_code: i32, event: &KeyEvent)
        -> Result<bool, CallbackFailure> {
        require_full_keyboard(event)?;
        // MetaKeyKeyListener.onKeyUp; FULL maps report MODIFIER_BEHAVIOR_CHORDED (0).
        crate::native_text_method::meta_key::on_key_up(Some(content.as_spannable()), key_code, &mut || Ok(0))
    }
    fn input_type(&self) -> i32 {
        1 | match self.auto_cap { Capitalize::None => 0, Capitalize::Sentences => 0x4000,
            Capitalize::Words => 0x2000, Capitalize::Characters => 0x1000 }
            | if self.auto_text { 0x8000 } else { 0 }
    }
}
impl SpanObject for TextKeyListener {
    fn as_any(&self) -> &dyn Any { self }
    fn span_watcher(&self) -> Option<&dyn SpanWatcher> { Some(self) }
}
impl SpanWatcher for TextKeyListener {
    fn on_span_added(&self, _: &dyn Spannable, _: &Span, _: TextRange) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_span_removed(&self, _: &dyn Spannable, _: &Span, _: TextRange) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_span_changed(&self, text: &dyn Spannable, what: &Span, _: SpanChange) -> Result<(), CallbackFailure> {
        if what.same_object(&crate::native_spannable::selection::end_marker()) {
            text.remove_span(&MARKERS[0], 0)?;
        }
        Ok(())
    }
}
