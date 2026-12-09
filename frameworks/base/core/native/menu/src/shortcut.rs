// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/MenuBuilder.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original MenuBuilder shortcut search using the event's cached KeyCharacterMap.
use super::{MenuBuilder, MenuItem, Result};
use crate::{native_input_event::InputEvent, native_key_event::KeyEvent};
use native_utf16::EncodeUtf16 as _;
use std::{ops::ControlFlow, sync::Arc};

const SUPPORTED_MODIFIERS: i32 = 0x10000 | 0x1000 | 2 | 1 | 4 | 8;
const ALT_ON: i32 = 2;
const DEL: i32 = 67;
const FLAG_ALWAYS_PERFORM_CLOSE: i32 = 2;

pub(crate) fn key_character_map(
    device_id: i32,
) -> Result<Arc<crate::native_framework_input_device::InputDevice>> {
    crate::native_input_manager_global::device_for_key_character_map(device_id)?.ok_or_else(|| {
        native_throwable_sdk::runtime_exception_declared_message(
            "android.view.KeyCharacterMap$UnavailableException",
            Some(
                &format!("Could not load key character map for device {device_id}").to_utf16_vec(),
            ),
        )
    })
}

impl MenuBuilder {
    pub(crate) fn find_item_with_shortcut(
        &self,
        code: i32,
        event: &KeyEvent,
    ) -> Result<Option<Arc<MenuItem>>> {
        let qwerty = self.is_qwerty();
        let modifiers = event.modifiers() & SUPPORTED_MODIFIERS;
        let device = key_character_map(event.device_id())?;
        let key_data = device.key_character_data(event.key_code());
        if key_data.is_none() && code != DEL {
            return Ok(None);
        }
        let characters = key_data.map_or([0; 4], |data| data.meta);
        let preferred = characters[if event.meta_state() & ALT_ON != 0 { 2 } else { 0 }];
        let mut first = None;
        let mut ambiguous = false;
        let exact = self.visit_shortcut_items(&mut |item| {
            let (character, item_modifiers) = if qwerty {
                item.alphabetic_shortcut()
            } else {
                item.numeric_shortcut()
            };
            let backspace = qwerty && character == 8 && code == DEL;
            let mapped = character == characters[0] || character == characters[2];
            if character == 0 || !(mapped || backspace)
                || modifiers != (item_modifiers & SUPPORTED_MODIFIERS) || !item.is_enabled()
            {
                return ControlFlow::Continue(());
            }
            if character == preferred || backspace {
                return ControlFlow::Break(item.clone());
            }
            if first.is_some() {
                ambiguous = true;
            } else {
                first = Some(item.clone());
            }
            ControlFlow::Continue(())
        });
        Ok(match exact {
            ControlFlow::Break(item) => Some(item),
            ControlFlow::Continue(()) if !ambiguous => first,
            ControlFlow::Continue(()) => None,
        })
    }

    fn visit_shortcut_items(
        &self,
        visit: &mut impl FnMut(&Arc<MenuItem>) -> ControlFlow<Arc<MenuItem>>,
    ) -> ControlFlow<Arc<MenuItem>> {
        // Only shortcut fields are read here. The action runs after all menu borrows end.
        for item in &self.fields().items {
            if let Some(submenu) = item.submenu() {
                submenu.visit_shortcut_items(visit)?;
            }
            visit(item)?;
        }
        ControlFlow::Continue(())
    }

    pub(crate) fn is_shortcut_key(&self, code: i32, event: &KeyEvent) -> Result<bool> {
        Ok(self.find_item_with_shortcut(code, event)?.is_some())
    }

    /// # Safety
    /// The original UI Context and callbacks remain live through action dispatch.
    pub(crate) unsafe fn perform_shortcut(
        &self,
        code: i32,
        event: &KeyEvent,
        flags: i32,
    ) -> Result<bool> {
        let item = self.find_item_with_shortcut(code, event)?;
        let handled = if item.is_some() {
            unsafe { self.perform_item_action(item, None, flags)? }
        } else {
            false
        };
        if flags & FLAG_ALWAYS_PERFORM_CLOSE != 0 {
            self.close(true)?;
        }
        Ok(handled)
    }

    /// # Safety
    /// The same menu Context remains live through presenter and provider callbacks.
    pub(crate) unsafe fn perform_identifier_action(&self, id: i32, flags: i32) -> Result<bool> {
        unsafe { self.perform_item_action(self.find_item(id), None, flags) }
    }
}
