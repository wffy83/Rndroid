// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/WordComposer.java
// Copyright (C) 2008 The Android Open Source Project

//! Original WordComposer/CombinerChain cold construction, not a keyboard UI substitute.
use std::sync::Arc;
use native_application_abi::SharedReference;

pub(crate) const MAX_WORD_LENGTH: usize = 48;

/// The original ResizableIntArray keeps logical length separate from its backing array.
#[allow(dead_code)] // Original backing/logical lengths are retained before input-event consumers.
pub(crate) struct ResizableIntArray { pub(crate) array: Vec<i32>, pub(crate) length: usize }
impl ResizableIntArray {
    fn new(capacity: usize) -> Self { Self { array: vec![0; capacity], length: 0 } }
}
#[allow(dead_code)] // Original pointer arrays and capacity are constructed even before input events.
pub(crate) struct InputPointers {
    pub(crate) default_capacity: usize,
    pub(crate) x: ResizableIntArray, pub(crate) y: ResizableIntArray,
    pub(crate) pointer_ids: ResizableIntArray, pub(crate) times: ResizableIntArray,
}
impl InputPointers {
    pub(crate) fn new(capacity: usize) -> Self {
        Self { default_capacity: capacity, x: ResizableIntArray::new(capacity),
            y: ResizableIntArray::new(capacity), pointer_ids: ResizableIntArray::new(capacity),
            times: ResizableIntArray::new(capacity) }
    }
}
#[allow(dead_code)] // Keep original completion/dictionary roots and suggestion fields for later consumers.
pub(crate) struct SuggestedWordInfo {
    pub(crate) word: Vec<u16>, pub(crate) previous_words_context: Vec<u16>,
    pub(crate) application_specified_completion: Option<SharedReference>,
    pub(crate) score: i32, pub(crate) kind_and_flags: i32, pub(crate) code_point_count: i32,
    pub(crate) source_dictionary: Arc<dyn super::dictionary_facilitator::Dictionary>,
    pub(crate) second_word_touch_index: i32, pub(crate) auto_commit_first_word_confidence: i32,
}
#[allow(dead_code)] // Original event chain state/roots; no synthetic event consumer is added.
pub(crate) struct Event {
    pub(crate) event_type: i32, pub(crate) text: Option<Vec<u16>>,
    pub(crate) code_point: i32, pub(crate) key_code: i32, pub(crate) x: i32, pub(crate) y: i32,
    pub(crate) flags: i32, pub(crate) suggested_word: Option<Arc<SuggestedWordInfo>>,
    pub(crate) next: Option<Arc<Event>>,
}
#[allow(dead_code)] // Original dead-key state remains allocated before composition consumers.
pub(crate) struct DeadKeyCombiner { pub(crate) dead_sequence: Vec<u16> }
#[allow(dead_code)] // Original combiner state is retained, including the cold dead-key combiner.
pub(crate) struct CombinerChain {
    pub(crate) combined_text: Vec<u16>, pub(crate) state_feedback: Vec<u16>,
    pub(crate) dead_key_combiner: DeadKeyCombiner,
}
impl CombinerChain {
    fn new() -> Self { Self { combined_text: Vec::new(), state_feedback: Vec::new(),
        dead_key_combiner: DeadKeyCombiner { dead_sequence: Vec::new() } } }
    fn composing_word(&self) -> Vec<u16> {
        let mut text = self.combined_text.clone();
        text.extend_from_slice(&self.state_feedback);
        text
    }
    #[allow(dead_code)] // Original composition reset remains for the input lifecycle; no fake caller.
    fn reset(&mut self) {
        self.combined_text.clear(); self.state_feedback.clear();
        self.dead_key_combiner.dead_sequence.clear();
    }
}
#[allow(dead_code)] // Preserve original composition state and constructor order before input consumers.
pub(crate) struct WordComposer {
    pub(crate) combining_chain: CombinerChain, pub(crate) combining_spec: Option<Vec<u16>>,
    pub(crate) events: Vec<Arc<Event>>, pub(crate) input_pointers: InputPointers,
    pub(crate) auto_correction: Option<Arc<SuggestedWordInfo>>,
    pub(crate) resumed: bool, pub(crate) batch_mode: bool,
    pub(crate) rejected_batch_mode_suggestion: Option<Vec<u16>>,
    pub(crate) typed_word_cache: Vec<u16>,
    pub(crate) caps_count: i32, pub(crate) digits_count: i32, pub(crate) capitalized_mode: i32,
    pub(crate) code_point_size: usize, pub(crate) cursor_position: i32,
    pub(crate) only_first_char_capitalized: bool,
}
impl WordComposer {
    pub(crate) fn new() -> Self {
        // InputPointers is an original field initializer before the constructor
        // body creates CombinerChain("") and the empty event list.
        let input_pointers = InputPointers::new(MAX_WORD_LENGTH);
        let combining_chain = CombinerChain::new();
        let typed_word_cache = combining_chain.composing_word();
        Self { combining_chain, combining_spec: None, events: Vec::new(), input_pointers,
            auto_correction: None, resumed: false, batch_mode: false,
            rejected_batch_mode_suggestion: None, code_point_size: 0, typed_word_cache,
            caps_count: 0, digits_count: 0, capitalized_mode: 0, cursor_position: 0,
            only_first_char_capitalized: false }
    }
    #[allow(dead_code)] // Original reset/retirement order remains before real input lifecycle callers.
    pub(crate) fn reset(&mut self) {
        self.combining_chain.reset();
        self.events.clear(); self.auto_correction = None;
        self.caps_count = 0; self.digits_count = 0; self.only_first_char_capitalized = false;
        self.resumed = false; self.batch_mode = false; self.cursor_position = 0;
        self.rejected_batch_mode_suggestion = None;
        self.typed_word_cache = self.combining_chain.composing_word();
        self.code_point_size = 0;
    }
}
