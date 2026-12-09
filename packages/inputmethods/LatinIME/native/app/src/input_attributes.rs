// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/InputAttributes.java
// Copyright (C) 2011 The Android Open Source Project

//! Original Latin InputAttributes over the actual nullable EditorInfo object.
use native_input_method_service_client::EditorInfo;
use std::sync::Arc;

#[allow(dead_code)] // Preserve actual EditorInfo/flags and short-circuit construction before input readers.
pub(crate) struct InputAttributes {
    pub(crate) target_application_package_name: Option<Vec<u16>>,
    pub(crate) input_type_no_auto_correct: bool,
    pub(crate) is_password_field: bool,
    pub(crate) should_show_suggestions: bool,
    pub(crate) application_specified_completion_on: bool,
    pub(crate) should_insert_spaces_automatically: bool,
    pub(crate) should_show_voice_input_key: bool,
    pub(crate) disable_gesture_floating_preview_text: bool,
    pub(crate) is_general_text_input: bool,
    pub(crate) input_type: i32,
    editor_info: Option<EditorInfo>,
    package_name_for_private_ime_options: Option<Vec<u16>>,
}
impl InputAttributes {
    pub(crate) fn new(editor: Option<EditorInfo>, fullscreen: bool,
        package: Option<Vec<u16>>) -> Arc<Self> {
        let target = editor.as_ref().and_then(EditorInfo::package_name);
        let input_type = editor.as_ref().map_or(0, EditorInfo::input_type);
        let class = input_type & 0xf;
        let masked = input_type & 0xfff;
        let is_password_field = matches!(masked, 0x81 | 0xe1 | 0x12 | 0x91);
        if class != 1 {
            if editor.is_none() {
                native_log_output::warning(native_log_output::MAIN,
                    "InputAttributes", "No editor info for this field. Bug?");
            } else if input_type == 0 {
                native_log_output::info(native_log_output::MAIN,
                    "InputAttributes", "InputType.TYPE_NULL is specified");
            } else if class == 0 {
                native_log_output::warning(native_log_output::MAIN, "InputAttributes",
                    &format!("Unexpected input class: inputType=0x{:08x} imeOptions=0x{:08x}",
                        input_type as u32, editor.as_ref().unwrap().ime_options() as u32));
            }
            return Arc::new(Self {
                target_application_package_name: target, input_type,
                editor_info: editor, package_name_for_private_ime_options: package,
                is_password_field, should_show_suggestions: false,
                input_type_no_auto_correct: false, application_specified_completion_on: false,
                should_insert_spaces_automatically: false, should_show_voice_input_key: false,
                disable_gesture_floating_preview_text: false, is_general_text_input: false,
            });
        }
        let variation = input_type & 0xff0;
        let no_suggestions = input_type & 0x80000 != 0;
        let multi_line = input_type & 0x20000 != 0;
        let auto_correct = input_type & 0x8000 != 0;
        let auto_complete = input_type & 0x10000 != 0;
        let email = matches!(variation, 0x20 | 0xd0);
        let suppress = is_password_field || email || matches!(variation, 0x10 | 0xb0)
            || no_suggestions || auto_complete;
        let no_microphone = is_password_field || email || variation == 0x10 || {
            // Original deprecated option is evaluated before the namespaced one.
            let deprecated = private_option(None, "nm", editor.as_ref());
            let current = private_option(package.as_deref(), "noMicrophoneKey", editor.as_ref());
            current || deprecated
        };
        let disable_preview = private_option(package.as_deref(),
            "noGestureFloatingPreview", editor.as_ref());
        Arc::new(Self {
            target_application_package_name: target, input_type,
            editor_info: editor, package_name_for_private_ime_options: package,
            is_password_field, should_show_suggestions: !suppress,
            should_insert_spaces_automatically: !matches!(variation, 0x20 | 0x80 | 0x90 | 0xe0),
            should_show_voice_input_key: !no_microphone,
            disable_gesture_floating_preview_text: disable_preview,
            input_type_no_auto_correct: (variation == 0xa0 && !auto_correct)
                || no_suggestions || (!auto_correct && !multi_line),
            application_specified_completion_on: auto_complete && fullscreen,
            is_general_text_input: !matches!(variation, 0x20 | 0x80 | 0xc0 | 0x10 | 0x90 | 0xd0 | 0xe0),
        })
    }
}
fn private_option(package: Option<&[u16]>, key: &str, editor: Option<&EditorInfo>) -> bool {
    let Some(editor) = editor else { return false; };
    let mut finding = Vec::new();
    if let Some(package) = package { finding.extend_from_slice(package); finding.push('.' as u16); }
    finding.extend(key.encode_utf16());
    let Some(options) = editor.private_ime_options() else { return false; };
    if options.is_empty() { return false; }
    // String.split(",") does not trim entries. Only exact original units match.
    options.split(|unit| *unit == ',' as u16).any(|part| part == finding)
}
