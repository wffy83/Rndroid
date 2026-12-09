// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppHibernationService's user/global state and its original persisted protobuf projection.
//! Only package name and hibernated (plus global savedByte) survive a process restart; the
//! in-memory timestamps/user savedByte deliberately do not acquire a new persistence owner.

use native_framework::native_proto_input::{Error as InputError, Input};
use native_framework::native_proto_output::{Error as OutputError, Output};

/// `UserLevelState`, with nullable name retained for malformed/missing proto fields.
#[derive(Clone, Debug, Default)]
pub(in crate::native_app_hibernation_service) struct UserLevelState {
    pub package_name: Option<String>,
    pub hibernated: bool,
    pub saved_byte: i64,
    pub last_unhibernated_ms: i64,
}

/// `GlobalLevelState`; only `saved_byte` is also serialized by the global schema.
#[derive(Clone, Debug, Default)]
pub(in crate::native_app_hibernation_service) struct GlobalLevelState {
    pub package_name: Option<String>,
    pub hibernated: bool,
    pub saved_byte: i64,
    pub last_unhibernated_ms: i64,
}

pub(in crate::native_app_hibernation_service) trait HibernationProtoState: Default + Clone + Send + Sync + 'static {
    fn write_fields(&self, out: &mut Output) -> Result<(), OutputError>;
    fn read_field(&mut self, input: &mut Input<'_>, field: i32) -> Result<bool, InputError>;
}

impl HibernationProtoState for UserLevelState {
    fn write_fields(&self, out: &mut Output) -> Result<(), OutputError> {
        if let Some(name) = &self.package_name { out.string(1, name)?; }
        out.boolean(2, self.hibernated)
    }
    fn read_field(&mut self, input: &mut Input<'_>, field: i32) -> Result<bool, InputError> {
        match field {
            1 => self.package_name = Some(input.read_string(1)?),
            2 => self.hibernated = input.read_boolean(2)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

impl HibernationProtoState for GlobalLevelState {
    fn write_fields(&self, out: &mut Output) -> Result<(), OutputError> {
        if let Some(name) = &self.package_name { out.string(1, name)?; }
        out.boolean(2, self.hibernated)?;
        out.int64(3, self.saved_byte)
    }
    fn read_field(&mut self, input: &mut Input<'_>, field: i32) -> Result<bool, InputError> {
        match field {
            1 => self.package_name = Some(input.read_string(1)?),
            2 => self.hibernated = input.read_boolean(2)?,
            3 => self.saved_byte = input.read_long(3)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// Both generated AOSP schemas use repeated `hibernation_state = 1`. The shared Proto stream
/// owns tag encoding/default omission and unknown-field skipping, not this service.
pub(in crate::native_app_hibernation_service) fn encode<T: HibernationProtoState>(states: &[T]) -> Result<Vec<u8>, OutputError> {
    let mut output = Output::new()?;
    for state in states { output.repeated(1, |output| state.write_fields(output))?; }
    output.bytes()
}

/// Original ProtoReadWriter preserves input order and appends a default-initialized state even
/// for an empty nested element. Bad protobuf exceptions are not silently turned into `None`.
pub(in crate::native_app_hibernation_service) fn decode<T: HibernationProtoState>(bytes: &[u8]) -> Result<Vec<T>, InputError> {
    let mut input = Input::from_stream_bytes(bytes)?;
    let mut states = Vec::new();
    loop {
        match input.next_field()? {
            -1 => return Ok(states),
            1 => {
                let token = input.start(1)?;
                let mut state = T::default();
                loop {
                    let field = input.next_field()?;
                    if field == -1 { break; }
                    if !state.read_field(&mut input, field)? {
                        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                            "AppHibernationService", &format!("Undefined field in proto: {field}"));
                    }
                }
                input.end(token)?;
                states.try_reserve(1)?;
                states.push(state);
            }
            _ => {},
        }
    }
}
