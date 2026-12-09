// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/inputlogic/InputLogic.java
// Copyright (C) 2013 The Android Open Source Project

//! Original LatinIME InputLogic field initializers and constructor ownership.
//! No InputLogicHandler thread is started by construction: the original NULL_HANDLER is retained.
use super::{dictionary_facilitator::DictionaryFacilitator, latin_ime::LatinIME,
    word_composer::{Event, InputPointers, SuggestedWordInfo, WordComposer, MAX_WORD_LENGTH}};
use native_handler_runtime::CallbackFailure;
use native_input_method_service_client::InputConnection;
use native_locale_client::LocaleValue;
use std::{collections::BTreeSet, sync::{Arc, Weak}};

#[allow(dead_code)] // Original suggestion records/roots remain in the process EMPTY instance.
pub(crate) struct SuggestedWords {
    pub(crate) suggested_words: Vec<Arc<SuggestedWordInfo>>,
    pub(crate) raw_suggestions: Option<Vec<Arc<SuggestedWordInfo>>>,
    pub(crate) typed_word: Option<Arc<SuggestedWordInfo>>,
    pub(crate) typed_word_valid: bool, pub(crate) will_auto_correct: bool,
    pub(crate) obsolete: bool, pub(crate) input_style: i32, pub(crate) sequence_number: i32,
}
pub(crate) fn empty_suggested_words() -> Arc<SuggestedWords> {
    static EMPTY: once_cell::sync::OnceCell<Arc<SuggestedWords>> = once_cell::sync::OnceCell::new();
    EMPTY.get_or_init(|| Arc::new(SuggestedWords { suggested_words: Vec::new(),
        raw_suggestions: None, typed_word: None, typed_word_valid: false,
        will_auto_correct: false, obsolete: false, input_style: 0, sequence_number: -1 })).clone()
}
/// The original SuggestedWords reference can also point at its immutable
/// PunctuationSuggestions subclass. Keep that same Settings-owned object;
/// do not manufacture a second set of punctuation word records.
pub(crate) enum SuggestedWordsReference {
    Words(Arc<SuggestedWords>),
    Punctuation(Arc<super::spacing::PunctuationSuggestions>),
}
#[allow(dead_code)] // Original NOT_A_COMPOSED_WORD fields and roots are not erased before input use.
pub(crate) struct LastComposedWord {
    pub(crate) events: Vec<Arc<Event>>, pub(crate) typed_word: Vec<u16>,
    pub(crate) committed_word: Vec<u16>, pub(crate) separator: Vec<u16>,
    pub(crate) ngram_context: Option<Vec<Option<Vec<u16>>>>,
    pub(crate) capitalized_mode: i32, pub(crate) input_pointers: InputPointers,
    pub(crate) active: bool,
}
fn not_a_composed_word() -> Arc<LastComposedWord> {
    static EMPTY: once_cell::sync::OnceCell<Arc<LastComposedWord>> = once_cell::sync::OnceCell::new();
    EMPTY.get_or_init(|| Arc::new(LastComposedWord { events: Vec::new(), typed_word: Vec::new(),
        committed_word: Vec::new(), separator: Vec::new(), ngram_context: None,
        capitalized_mode: 0, input_pointers: InputPointers::new(MAX_WORD_LENGTH), active: true })).clone()
}
#[allow(dead_code)] // Original locale/state construction is observable before its input consumers.
pub(crate) struct RecapitalizeStatus {
    pub(crate) cursor_start_before: i32, pub(crate) string_before: Vec<u16>,
    pub(crate) cursor_start_after: i32, pub(crate) cursor_end_after: i32,
    pub(crate) rotation_style_index: i32, pub(crate) skip_original_mixed_case: bool,
    pub(crate) locale: LocaleValue, pub(crate) sorted_separators: Vec<i32>,
    pub(crate) string_after: Vec<u16>, pub(crate) started: bool, pub(crate) enabled: bool,
}
impl RecapitalizeStatus {
    fn new() -> Result<Self, CallbackFailure> {
        // start(-1,-1,"",Locale.getDefault(),EMPTY); stop(). Empty text is
        // identical after upper-case, hence original initial mode ALL_UPPER (3).
        let locale = LocaleValue::default_value().map_err(default_locale_failure)?;
        Ok(Self { cursor_start_before: -1, string_before: Vec::new(),
            cursor_start_after: -1, cursor_end_after: -1, rotation_style_index: 3,
            skip_original_mixed_case: true, locale, sorted_separators: Vec::new(),
            string_after: Vec::new(), started: false, enabled: true })
    }
}
fn default_locale_failure(mut error: native_locale_client::DefaultError) -> CallbackFailure {
    if let Some(readout) = error.exception_readout() {
        if let Some(original) = error.take_original_failure() {
            return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: original.payload,
                    destroy: original.destroy, describe: original.describe },
                thread_death: readout.operations.thread_death,
                print_stack: readout.operations.print_stack, readout,
            }) };
        }
    }
    CallbackFailure::new(error)
}
#[allow(dead_code)] // Keep original weak parent, connection root and selection/composition fields.
pub(crate) struct RichInputConnection {
    pub(crate) parent: Weak<LatinIME>, pub(crate) connection: Option<native_application_abi::SharedReference>,
    pub(crate) expected_selection_start: i32, pub(crate) expected_selection_end: i32,
    pub(crate) committed_before_composing: Vec<u16>, pub(crate) composing: Vec<u16>,
    pub(crate) temporary_commit_text: Vec<u16>,
    pub(crate) nesting: i32, pub(crate) last_slow_connection_time: i64,
}
impl RichInputConnection {
    fn new(parent: Weak<LatinIME>) -> Self {
        Self { parent, connection: None, expected_selection_start: -1, expected_selection_end: -1,
            committed_before_composing: Vec::new(), composing: Vec::new(),
            temporary_commit_text: Vec::new(), nesting: 0, last_slow_connection_time: -600_000 }
    }

    /// Retains the same editor through the edit and the matching batch end.
    pub(crate) fn edit_batch<T>(connection: &InputConnection,
        edit: impl FnOnce() -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
        connection.begin_batch_edit()?;
        let outcome = edit();
        let ended = connection.end_batch_edit();
        outcome.and_then(|value| ended.map(|_| value))
    }

    pub(crate) fn reset_selection(&mut self, [start, end]: [i32; 2]) {
        self.expected_selection_start = start;
        self.expected_selection_end = end;
        self.committed_before_composing.clear();
        self.composing.clear();
    }

    fn expects_update(&self, old: [i32; 2], new: [i32; 2]) -> bool {
        let expected = [self.expected_selection_start, self.expected_selection_end];
        if expected == new { return true; }
        if expected == old || expected[0] < 0 || expected[1] < 0 { return false; }
        new[0] == new[1] && (0..2).all(|index| {
            new[index].wrapping_sub(old[index]).wrapping_mul(expected[index].wrapping_sub(new[index])) >= 0
        })
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.expected_selection_start >= 0 && self.expected_selection_end >= 0
            && self.expected_selection_start != self.expected_selection_end
    }
}
#[allow(dead_code)] // Original dictionary root/threshold slots remain before suggestion consumers.
pub(crate) struct Suggest {
    pub(crate) dictionaries: Arc<DictionaryFacilitator>,
    pub(crate) auto_correction_threshold: f32, pub(crate) plausibility_threshold: f32,
}
#[allow(dead_code)] // Original input state and roots stay constructed; input readers remain unpaired.
pub(crate) struct InputLogic {
    // Resident inward edges only. Any escaping image callback is rooted by the
    // existing AT ServiceRecord/component lease, not a newly strong self-cycle.
    pub(crate) latin_ime: Weak<LatinIME>, pub(crate) suggestion_accessor: Weak<LatinIME>,
    pub(crate) input_logic_handler: Arc<NullInputLogicHandler>,
    pub(crate) space_state: i32, pub(crate) suggested_words: SuggestedWordsReference,
    pub(crate) suggest: Suggest, pub(crate) dictionaries: Arc<DictionaryFacilitator>,
    pub(crate) last_composed_word: Arc<LastComposedWord>, pub(crate) word_composer: WordComposer,
    pub(crate) connection: RichInputConnection, pub(crate) recapitalize: RecapitalizeStatus,
    pub(crate) delete_count: i32, pub(crate) last_key_time: i64,
    pub(crate) currently_pressed_hardware_keys: BTreeSet<i64>,
    pub(crate) entered_text: Option<Vec<u16>>, pub(crate) auto_correction_indicator_on: bool,
    pub(crate) double_space_period_countdown_start: i64, pub(crate) word_being_corrected: Option<Vec<u16>>,
}
impl InputLogic {
    pub(crate) fn reset_composing_state(&mut self) {
        self.word_composer.reset();
        self.last_composed_word = not_a_composed_word();
    }

    pub(crate) fn start_editor(&mut self, selection: [i32; 2]) {
        self.reset_composing_state();
        self.connection.reset_selection(selection);
        self.space_state = 0;
        self.entered_text = None;
        self.delete_count = 0;
        self.double_space_period_countdown_start = 0;
        self.word_being_corrected = None;
    }

    pub(crate) fn update_selection(&mut self, old: [i32; 2], new: [i32; 2]) -> bool {
        if self.connection.expects_update(old, new) { return false; }
        self.space_state = 0;
        self.reset_composing_state();
        self.connection.reset_selection(new);
        self.recapitalize.enabled = true;
        self.recapitalize.started = false;
        self.word_being_corrected = None;
        true
    }

    pub(crate) fn commit_selection(&mut self, text: &[u16], is_text_key: bool, time: i64) {
        let connection = &mut self.connection;
        let start = connection.expected_selection_start.min(connection.expected_selection_end);
        if start >= 0 {
            let end = start.wrapping_add(text.len() as i32);
            connection.expected_selection_start = end;
            connection.expected_selection_end = end;
        }
        connection.composing.clear();
        self.entered_text = is_text_key.then(|| text.to_vec());
        self.delete_count = 0;
        self.last_key_time = time;
        self.word_being_corrected = None;
    }

    pub(crate) fn mark_deletion(&mut self, time: i64) {
        // A code-point deletion may consume two UTF-16 units. The real
        // editor's selection callback supplies both resulting endpoints.
        self.connection.reset_selection([-1, -1]);
        self.entered_text = None;
        self.space_state = 0;
        self.delete_count = self.delete_count.wrapping_add(1);
        self.last_key_time = time;
        self.word_being_corrected = None;
    }
}
/// The original anonymous NULL_HANDLER object, not an active HandlerThread.
/// Its constructor's three nullable references are null; its selected
/// overridden operations are genuinely empty in AOSP.
#[allow(dead_code)] // Original NULL_HANDLER retains its monitor and batch flag, without a new thread.
pub(crate) struct NullInputLogicHandler {
    pub(crate) batch_monitor: std::sync::Mutex<()>,
    pub(crate) in_batch_input: std::sync::atomic::AtomicBool,
}
fn null_handler() -> Arc<NullInputLogicHandler> {
    static NULL: once_cell::sync::OnceCell<Arc<NullInputLogicHandler>> = once_cell::sync::OnceCell::new();
    NULL.get_or_init(|| Arc::new(NullInputLogicHandler {
        batch_monitor: std::sync::Mutex::new(()),
        in_batch_input: std::sync::atomic::AtomicBool::new(false),
    })).clone()
}
pub(crate) struct ConstructorInitializers {
    input_logic_handler: Arc<NullInputLogicHandler>,
    suggested_words: Arc<SuggestedWords>, last_composed_word: Arc<LastComposedWord>,
    recapitalize: RecapitalizeStatus,
}
impl ConstructorInitializers {
    pub(crate) fn new() -> Result<Self, CallbackFailure> {
        // Java instance-field order precedes the actual constructor body.
        let input_logic_handler = null_handler();
        let suggested_words = empty_suggested_words();
        let last_composed_word = not_a_composed_word();
        let recapitalize = RecapitalizeStatus::new()?;
        Ok(Self { input_logic_handler, suggested_words, last_composed_word, recapitalize })
    }
    pub(crate) fn finish(self, parent: Weak<LatinIME>, dictionaries: Arc<DictionaryFacilitator>) -> InputLogic {
        let word_composer = WordComposer::new();
        let connection = RichInputConnection::new(parent.clone());
        let suggest = Suggest { dictionaries: dictionaries.clone(),
            auto_correction_threshold: 0.0, plausibility_threshold: 0.0 };
        InputLogic { latin_ime: parent.clone(), suggestion_accessor: parent,
            input_logic_handler: self.input_logic_handler,
            space_state: 0, suggested_words: SuggestedWordsReference::Words(self.suggested_words), suggest, dictionaries,
            last_composed_word: self.last_composed_word, word_composer, connection,
            recapitalize: self.recapitalize, delete_count: 0, last_key_time: 0,
            currently_pressed_hardware_keys: BTreeSet::new(), entered_text: None,
            auto_correction_indicator_on: false, double_space_period_countdown_start: 0,
            word_being_corrected: None }
    }
}
