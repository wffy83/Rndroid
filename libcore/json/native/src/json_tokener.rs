// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original JSONTokener leniency, UTF-16 positions and literal selection.
use super::{Value, ValueRef, json_exception::{Error, Result}, json_object, units,
    equals_ignore_case, parse_long, parse_double};
use std::{cell::RefCell, rc::Rc};
pub(in crate::native_json) struct Tokener<'a> { input: Option<&'a [u16]>, position: usize }
impl<'a> Tokener<'a> {
    pub(in crate::native_json) fn new(input: Option<&'a [u16]>) -> Self {
        Self { input: input.map(|value| if value.first() == Some(&0xfeff) { &value[1..] } else { value }),
            position: 0 }
    }
    fn syntax(&self, message: &[u16]) -> Error {
        let mut output = message.to_vec();
        output.extend(units(&format!(" at character {} of ", self.position)));
        output.extend_from_slice(self.input.unwrap_or(&[110, 117, 108, 108]));
        Error::json(output)
    }
    fn line(&mut self) {
        let input = self.input.expect("non-null checked by next_clean");
        while self.position < input.len() {
            let value = input[self.position]; self.position += 1;
            if value == 10 || value == 13 { break; }
        }
    }
    fn next_clean(&mut self) -> Result<Option<u16>> {
        let input = self.input.ok_or_else(Error::null)?;
        while self.position < input.len() {
            let value = input[self.position]; self.position += 1;
            match value {
                9 | 10 | 13 | 32 => {},
                35 => self.line(),
                47 => {
                    match input.get(self.position) {
                        Some(42) => {
                            self.position += 1;
                            let Some(end) = input[self.position..].windows(2).position(|part| part == [42, 47]) else {
                                return Err(self.syntax(&units("Unterminated comment")));
                            };
                            self.position += end + 2;
                        }
                        Some(47) => { self.position += 1; self.line(); }
                        _ => return Ok(Some(value)),
                    }
                }
                _ => return Ok(Some(value)),
            }
        }
        Ok(None)
    }
    pub(in crate::native_json) fn next_value(&mut self) -> Result<ValueRef> {
        Ok(match self.next_clean()? {
            None => return Err(self.syntax(&units("End of input"))),
            Some(123) => return self.object(), Some(91) => return self.array(),
            Some(34) => Rc::new(Value::String(self.string(34)?)),
            Some(39) => Rc::new(Value::String(self.string(39)?)),
            Some(_) => { self.position -= 1; self.literal()? },
        })
    }
    fn string(&mut self, quote: u16) -> Result<Vec<u16>> {
        let input = self.input.expect("non-null checked by next_clean");
        let mut output = Vec::new();
        while self.position < input.len() {
            let value = input[self.position]; self.position += 1;
            if value == quote { return Ok(output); }
            if value != 92 { output.push(value); continue; }
            let Some(escaped) = input.get(self.position).copied() else {
                return Err(self.syntax(&units("Unterminated escape sequence")));
            };
            self.position += 1;
            output.push(match escaped {
                98 => 8, 102 => 12, 110 => 10, 114 => 13, 116 => 9,
                117 => {
                    if self.position + 4 > input.len() {
                        return Err(self.syntax(&units("Unterminated escape sequence")));
                    }
                    let hex = &input[self.position..self.position + 4];
                    self.position += 4;
                    let Some(number) = parse_long(hex, 16).filter(|number| i32::try_from(*number).is_ok()) else {
                        let mut message = units("Invalid escape sequence: "); message.extend_from_slice(hex);
                        return Err(self.syntax(&message));
                    };
                    number as u16
                }
                other => other,
            });
        }
        Err(self.syntax(&units("Unterminated string")))
    }
    fn literal(&mut self) -> Result<ValueRef> {
        let input = self.input.expect("non-null checked by next_clean");
        let start = self.position;
        while let Some(value) = input.get(self.position) {
            if matches!(value, 123 | 125 | 91 | 93 | 47 | 92 | 58 | 44 | 61 | 59 | 35 | 32 | 9 | 12 | 10 | 13) { break; }
            self.position += 1;
        }
        let literal = &input[start..self.position];
        if literal.is_empty() { return Err(self.syntax(&units("Expected literal value"))); }
        if equals_ignore_case(literal, "null") { return Ok(Rc::new(Value::Null)); }
        if equals_ignore_case(literal, "true") { return Ok(Rc::new(Value::Boolean(true))); }
        if equals_ignore_case(literal, "false") { return Ok(Rc::new(Value::Boolean(false))); }
        if !literal.contains(&46) {
            let (digits, radix) = if literal.len() > 2 && literal[0] == 48 && matches!(literal[1], 88 | 120) {
                (&literal[2..], 16)
            } else if literal.len() > 1 && literal[0] == 48 { (&literal[1..], 8) }
            else { (literal, 10) };
            if let Some(number) = parse_long(digits, radix) {
                return Ok(Rc::new(if let Ok(number) = i32::try_from(number) { Value::Integer(number) }
                    else { Value::Long(number) }));
            }
        }
        if let Some(number) = parse_double(literal) { return Ok(Rc::new(Value::Double(number))); }
        Ok(Rc::new(Value::String(literal.to_vec())))
    }
    fn object(&mut self) -> Result<ValueRef> {
        let object = Rc::new(Value::Object(RefCell::new(Vec::new())));
        match self.next_clean()? {
            Some(125) => return Ok(object), Some(_) => self.position -= 1, None => {},
        }
        loop {
            let name = self.next_value()?;
            let Value::String(name) = &*name else {
                let mut message = units("Names must be strings, but ");
                message.extend(name.text()?.unwrap_or_else(|| units("null")));
                message.extend(units(" is of type ")); message.extend(units(name.class()));
                return Err(self.syntax(&message));
            };
            match self.next_clean()? {
                Some(58 | 61) => {},
                _ => return Err(self.syntax(&units("Expected ':' after ").into_iter()
                    .chain(name.iter().copied()).collect::<Vec<_>>())),
            }
            let input = self.input.expect("non-null checked by next_clean");
            if input.get(self.position) == Some(&62) { self.position += 1; }
            json_object::put(&object, name.clone(), self.next_value()?)?;
            match self.next_clean()? {
                Some(125) => return Ok(object), Some(59 | 44) => {},
                _ => return Err(self.syntax(&units("Unterminated object"))),
            }
        }
    }
    fn array(&mut self) -> Result<ValueRef> {
        let mut values = Vec::new();
        let mut trailing_separator = false;
        loop {
            match self.next_clean()? {
                None => return Err(self.syntax(&units("Unterminated array"))),
                Some(93) => {
                    if trailing_separator { values.push(Rc::new(Value::JavaNull)); }
                    return Ok(Rc::new(Value::Array(RefCell::new(values))));
                }
                Some(44 | 59) => { values.push(Rc::new(Value::JavaNull)); trailing_separator = true; continue; }
                Some(_) => self.position -= 1,
            }
            values.push(self.next_value()?);
            match self.next_clean()? {
                Some(93) => return Ok(Rc::new(Value::Array(RefCell::new(values)))),
                Some(44 | 59) => trailing_separator = true,
                _ => return Err(self.syntax(&units("Unterminated array"))),
            }
        }
    }
}
