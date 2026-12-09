// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LatinIME's physical hotkey recognizer. It never consumes the dispatched key.
use native_handler_runtime::CallbackFailure;
use native_input_method_service_client::KeyArguments;
use native_system_resources_client::{ResourceReadError, Resources};

struct HotKeys {
    keys: Vec<(i32, i32)>,
    armed: bool,
    meta_state: i32,
}

impl HotKeys {
    fn read(resources: &Resources, id: u32, name: &str) -> Result<Self, CallbackFailure> {
        let values = resources.string_array_classified(id).map_err(ResourceReadError::into_callback_failure)?;
        let mut keys = Vec::new();
        for (index, value) in values.into_iter().enumerate() {
            let value = value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut fields = value.split_terminator(',');
            let code = fields.next();
            let meta = fields.next();
            if code.is_none() || meta.is_none() || fields.next().is_some() {
                warn(&format!("Expected 2 integers in {name}[{index}] : {value}"));
            }
            let meta = meta.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?;
            match (code.unwrap_or_default().parse::<i32>(), meta.parse::<i32>()) {
                (Ok(code), Ok(meta)) => keys.push((code, native_key_event_client::normalize_meta_state(meta))),
                _ => warn(&format!("Failed to parse {name}[{index}] : {value}")),
            }
        }
        Ok(Self { keys, armed: false, meta_state: 0 })
    }

    fn on_key_down(&mut self, code: i32, meta: i32) {
        self.armed = self.keys.contains(&(code, meta));
        if self.armed { self.meta_state = meta; }
    }

    fn should_fire(&self, code: i32, mut meta: i32, canceled: bool) -> bool {
        if matches!(code, 57 | 58 | 59 | 60 | 63 | 78 | 113 | 114 | 117 | 118 | 119) {
            meta |= self.meta_state;
        }
        self.armed && !canceled && self.keys.contains(&(code, meta))
    }
}

pub(crate) struct Detector {
    emoji_switch: HotKeys,
    symbols_switch: HotKeys,
}

impl Detector {
    pub(crate) fn new(resources: &Resources) -> Result<Self, CallbackFailure> {
        use super::resource_ids::{KEYBOARD_SWITCHER_EMOJI, KEYBOARD_SWITCHER_SYMBOLS_SHIFTED};
        let emoji_switch = HotKeys::read(resources, KEYBOARD_SWITCHER_EMOJI, "keyboard_switcher_emoji")?;
        let symbols_switch = HotKeys::read(resources, KEYBOARD_SWITCHER_SYMBOLS_SHIFTED,
            "keyboard_switcher_symbols_shifted")?;
        Ok(Self { emoji_switch, symbols_switch })
    }

    pub(crate) fn on_key(&mut self, arguments: KeyArguments) -> Result<(), CallbackFailure> {
        let KeyArguments { code, meta_state, canceled, down } = arguments;
        if down {
            self.emoji_switch.on_key_down(code, meta_state);
            self.symbols_switch.on_key_down(code, meta_state);
            return Ok(());
        }
        if self.emoji_switch.should_fire(code, meta_state, canceled) {
            return Err(super::latin_ime::invariant("LatinIME KeyboardSwitcher emoji toggle"));
        }
        self.emoji_switch.armed = false;
        if self.symbols_switch.should_fire(code, meta_state, canceled) {
            return Err(super::latin_ime::invariant("LatinIME KeyboardSwitcher shifted symbols toggle"));
        }
        self.symbols_switch.armed = false;
        Ok(())
    }
}

fn warn(message: &str) {
    native_log_output::warning_record(native_log_output::MAIN, "EmojiAltPhysicalKeyDetector", message);
}
