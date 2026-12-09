// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Existing Service image-wire validation, independent of Framework Intent implementation.
use super::*;

fn u32_value(output: &mut Vec<u8>, value: u32) { output.extend_from_slice(&value.to_le_bytes()); }
fn i32_value(output: &mut Vec<u8>, value: i32) { output.extend_from_slice(&value.to_le_bytes()); }
fn bytes(output: &mut Vec<u8>, value: &[u8]) {
    u32_value(output, value.len() as u32); output.extend_from_slice(value);
}
fn text(output: &mut Vec<u8>, value: &str) { bytes(output, value.as_bytes()); }
fn optional(output: &mut Vec<u8>, value: Option<&str>) {
    output.push(u8::from(value.is_some()));
    if let Some(value) = value { text(output, value); }
}
fn intent_payload() -> Vec<u8> {
    let mut output = Vec::new(); u32_value(&mut output, IMAGE_ABI_VERSION);
    for value in ["permissions.START", "package:example", "type/example", "identifier", "example.pkg"] {
        optional(&mut output, Some(value));
    }
    output.push(1); text(&mut output, "example.pkg"); text(&mut output, "example.Service");
    u32_value(&mut output, 2); text(&mut output, "second"); text(&mut output, "first");
    u32_value(&mut output, 0x8123_4567);
    optional(&mut output, Some("package")); optional(&mut output, Some("example"));
    output.push(1); i32_value(&mut output, -1);
    optional(&mut output, Some("/path")); optional(&mut output, Some("part")); output.push(1);
    optional(&mut output, Some("zen")); output.push(1); i32_value(&mut output, 2);
    optional(&mut output, Some("ime")); output.push(1); i32_value(&mut output, -100);
    output.push(1); i32_value(&mut output, 10);
    output.push(1); optional(&mut output, None); // present extra with null String
    output.extend([1, 1]); u32_value(&mut output, 2);
    optional(&mut output, Some("changed")); optional(&mut output, None);
    output.extend([1, 1]); // present true don't-kill extra
    output.push(1); optional(&mut output, Some("reason"));
    output
}

#[test]
fn service_intent_keeps_the_complete_real_wire_and_retires_owned_values() {
    let value = decode_one_intent(&intent_payload()).unwrap();
    assert_eq!(value.action.as_deref(), Some("permissions.START"));
    assert_eq!(value.data_uri.as_deref(), Some("package:example"));
    assert_eq!(value.mime_type.as_deref(), Some("type/example"));
    assert_eq!(value.identifier.as_deref(), Some("identifier"));
    assert_eq!(value.package_name.as_deref(), Some("example.pkg"));
    assert_eq!(value.component.as_ref().map(|(package, class)| (package.as_str(), class.as_str())),
        Some(("example.pkg", "example.Service")));
    assert_eq!(value.categories, ["second", "first"]);
    assert_eq!(value.flags, 0x8123_4567);
    assert_eq!(value.data.mime_type, value.mime_type);
    assert_eq!(value.data.scheme.as_deref(), Some("package"));
    assert_eq!(value.data.host.as_deref(), Some("example"));
    assert_eq!(value.data.port, Some(-1));
    assert_eq!(value.data.path.as_deref(), Some("/path"));
    assert_eq!(value.data.scheme_specific_part.as_deref(), Some("part"));
    assert!(value.data.has_uri);
    assert_eq!(value.extra_automatic_zen_rule_id.as_deref(), Some("zen"));
    assert_eq!(value.extra_automatic_zen_rule_status, Some(2));
    assert_eq!(value.extra_input_method_id.as_deref(), Some("ime"));
    assert_eq!(value.extra_uid, Some(-100)); assert_eq!(value.extra_user_handle, Some(10));
    assert_eq!(value.extra_changed_component_name, Some(None));
    assert_eq!(value.extra_dont_kill_app, Some(true));
    assert_eq!(value.extra_reason.as_ref().map(|reason| reason.as_deref()), Some(Some("reason")));
    let list = value.extra_changed_component_name_list.as_ref().unwrap().as_ref().unwrap();
    assert_eq!(list.as_slice(), [Some("changed".to_owned()), None]);
    let weak = Arc::downgrade(list);
    drop(value); assert!(weak.upgrade().is_none());
}

#[test]
fn start_delivery_preserves_null_intent_ids_flags_and_owner_payload() {
    for present in [false, true] {
        let mut output = Vec::new(); u32_value(&mut output, IMAGE_ABI_VERSION);
        output.push(1); i32_value(&mut output, -7); u32_value(&mut output, 0x8000_0001);
        output.push(u8::from(present));
        if present { output.extend_from_slice(&intent_payload()[4..]); }
        bytes(&mut output, &[0, 4, 255]);
        let args = decode_service_args(&output).unwrap();
        assert!(args.task_removed); assert_eq!(args.start_id, -7);
        assert_eq!(args.flags, 0x8000_0001); assert_eq!(args.intent.is_some(), present);
        assert_eq!(args.owner_payload, [0, 4, 255]);
        output.push(0);
        assert!(decode_service_args(&output).unwrap_err().contains("trailing bytes"));
    }
}

#[test]
fn service_intent_rejects_every_truncated_prefix_and_trailing_data() {
    let mut output = intent_payload();
    for end in 0..output.len() { assert!(decode_one_intent(&output[..end]).is_err(), "prefix {end}"); }
    output.push(0); assert!(decode_one_intent(&output).unwrap_err().contains("trailing bytes"));
}

#[test]
fn service_wire_keeps_schema_boolean_utf8_nul_count_and_size_rejections() {
    let mut output = intent_payload(); output[..4].copy_from_slice(&(IMAGE_ABI_VERSION + 1).to_le_bytes());
    assert!(decode_one_intent(&output).unwrap_err().contains("incompatible schema"));
    let mut output = intent_payload(); output[4] = 2;
    assert!(decode_one_intent(&output).unwrap_err().contains("invalid boolean"));
    for (bad, message) in [(vec![255], "not UTF-8"), (vec![0], "contains NUL")] {
        let mut output = Vec::new(); u32_value(&mut output, IMAGE_ABI_VERSION);
        output.push(1); bytes(&mut output, &bad);
        assert!(decode_one_intent(&output).unwrap_err().contains(message));
    }
    let mut output = Vec::new(); u32_value(&mut output, IMAGE_ABI_VERSION);
    output.extend([0; 6]); u32_value(&mut output, u32::MAX);
    assert!(decode_one_intent(&output).unwrap_err().contains("collection count exceeds payload bound"));
    assert!(decode_one_intent(&vec![0; MAX_DOMAIN_PAYLOAD_SIZE + 1]).unwrap_err().contains("exceeds 1 MiB"));
}
