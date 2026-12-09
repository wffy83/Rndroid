// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/keyboard/internal/KeyboardState.java
// Copyright (C) 2011 The Android Open Source Project

//! Original KeyboardState field construction, before any keyboard view/input event.
use std::sync::Arc;

#[allow(dead_code)] // Original modifier name/state stays constructed before keyboard-event consumers.
pub(crate) struct ModifierKeyState { pub(crate) name: &'static str, pub(crate) state: i32 }
#[allow(dead_code)] // Original shift state stays constructed before keyboard-event consumers.
pub(crate) struct AlphabetShiftState { pub(crate) state: i32 }
#[allow(dead_code)] // Original saved state remains distinct from the current keyboard state.
pub(crate) struct SavedKeyboardState {
    pub(crate) valid: bool, pub(crate) alphabet: bool, pub(crate) alphabet_locked: bool,
    pub(crate) emoji: bool, pub(crate) shift_mode: i32,
}
#[allow(dead_code)] // Keep the original SwitchActions root and all keyboard state; no fake reader.
pub(crate) struct KeyboardState {
    // Original SwitchActions strong reference. The process-static Switcher owns
    // this state; replacing mState still releases the displaced state normally.
    pub(crate) actions: Arc<super::singletons::KeyboardSwitcher>,
    pub(crate) shift: ModifierKeyState, pub(crate) symbol: ModifierKeyState,
    pub(crate) switch_state: i32, pub(crate) alphabet: bool, pub(crate) emoji: bool,
    pub(crate) alphabet_shift: AlphabetShiftState, pub(crate) symbol_shifted: bool,
    pub(crate) previous_main_locked: bool, pub(crate) previous_symbol_shifted: bool,
    pub(crate) recapitalize: i32, pub(crate) alphabet_unshifted_from_shifted: bool,
    pub(crate) double_tap_shift: bool, pub(crate) saved: SavedKeyboardState,
}
impl KeyboardState {
    pub(crate) fn new(actions: Arc<super::singletons::KeyboardSwitcher>) -> Self {
        Self { actions, shift: ModifierKeyState { name: "Shift", state: 0 },
            symbol: ModifierKeyState { name: "Symbol", state: 0 }, switch_state: 0,
            alphabet: false, emoji: false, alphabet_shift: AlphabetShiftState { state: 0 },
            symbol_shifted: false, previous_main_locked: false, previous_symbol_shifted: false,
            recapitalize: -1, alphabet_unshifted_from_shifted: false, double_tap_shift: false,
            saved: SavedKeyboardState { valid: false, alphabet: false, alphabet_locked: false,
                emoji: false, shift_mode: 0 } }
    }

    pub(crate) fn save_layout(&mut self, displayed_element: Option<i32>, emoji: bool) {
        let element = displayed_element.unwrap_or(0);
        let alphabet = !emoji && !matches!(element, 5 | 6 | 8);
        let alphabet_locked = if alphabet { matches!(element, 3 | 4) } else { self.previous_main_locked };
        let shift_mode = if alphabet && element == 2 { 2 }
            else { i32::from(matches!(element, 1 | 3 | 4 | 6)) };
        self.saved = SavedKeyboardState { valid: true, alphabet, alphabet_locked, emoji, shift_mode };
    }

    pub(crate) fn take_saved_layout(&mut self) -> Option<(i32, bool)> {
        let saved = &mut self.saved;
        if !saved.valid { return None; }
        saved.valid = false;
        self.previous_main_locked = saved.alphabet_locked;
        let element = if saved.alphabet {
            if saved.alphabet_locked { 3 } else { saved.shift_mode }
        } else if saved.emoji { 0 }
        else if saved.shift_mode == 1 { 6 }
        else { 5 };
        Some((element, saved.emoji))
    }

    pub(crate) fn on_layout_applied(&mut self, old: Option<i32>, element: i32) {
        if matches!(old, Some(0..=4)) && matches!(element, 5 | 6) {
            self.previous_main_locked = matches!(old, Some(3 | 4));
        }
    }
}
