// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Base64.Decoder, including its fast-path read/write order and sticky errors.
use crate::native_android_util_base64::{
    bytes::{with_memory, Fault, Memory},
    ByteArray, Coder, CoderState, URL_SAFE,
};
use native_handler_runtime::CallbackFailure;
const SKIP: i32 = -1;
const EQUALS: i32 = -2;
const fn table(web: bool) -> [i32; 256] {
    let mut data = [SKIP; 256];
    let mut index = 0;
    while index < 26 {
        data[b'A' as usize + index] = index as i32;
        data[b'a' as usize + index] = index as i32 + 26;
        index += 1;
    }
    index = 0;
    while index < 10 {
        data[b'0' as usize + index] = index as i32 + 52;
        index += 1;
    }
    data[if web { b'-' } else { b'+' } as usize] = 62;
    data[if web { b'_' } else { b'/' } as usize] = 63;
    data[b'=' as usize] = EQUALS;
    data
}
static DECODE: [i32; 256] = table(false);
static DECODE_WEBSAFE: [i32; 256] = table(true);
/// Original Decoder fields, with no state shared by independent receivers.
/// - coder.output / inherited member / current escaped output array / replacement/final hold.
/// - alphabet / immutable class table loan / selected lookup table / process lifetime.
pub struct Decoder {
    /// Inherited original fields.
    pub coder: CoderState,
    state: i32,
    value: i32,
    alphabet: &'static [i32; 256],
}
impl Decoder {
    /// Original constructor; no input/output validation is introduced.
    pub fn new(flags: i32, output: Option<ByteArray>) -> Self {
        Self {
            coder: CoderState { output, op: 0 },
            state: 0,
            value: 0,
            alphabet: if flags & URL_SAFE == 0 {
                &DECODE
            } else {
                &DECODE_WEBSAFE
            },
        }
    }
    fn run(
        &mut self,
        memory: &mut Memory<'_, '_>,
        offset: i32,
        length: i32,
        finish: bool,
    ) -> Result<bool, Fault> {
        let mut p = offset;
        let end = length.wrapping_add(offset);
        let mut state = self.state;
        let mut value = self.value;
        let mut op = 0i32;
        while p < end {
            if state == 0 {
                while p.wrapping_add(4) <= end {
                    // All four loads happen before testing the combined sign.
                    value = (self.alphabet[memory.input(p)? as usize] << 18)
                        | (self.alphabet[memory.input(p.wrapping_add(1))? as usize] << 12)
                        | (self.alphabet[memory.input(p.wrapping_add(2))? as usize] << 6)
                        | self.alphabet[memory.input(p.wrapping_add(3))? as usize];
                    if value < 0 {
                        break;
                    }
                    // Original reverse store order is observable for aliases/short output.
                    memory.output(op.wrapping_add(2), value)?;
                    memory.output(op.wrapping_add(1), value >> 8)?;
                    memory.output(op, value >> 16)?;
                    op = op.wrapping_add(3);
                    p = p.wrapping_add(4);
                }
                if p >= end {
                    break;
                }
            }
            let index = p;
            p = p.wrapping_add(1);
            let d = self.alphabet[memory.input(index)? as usize];
            match state {
                0 => {
                    if d >= 0 {
                        value = d;
                        state += 1;
                    } else if d != SKIP {
                        self.state = 6;
                        return Ok(false);
                    }
                }
                1 => {
                    if d >= 0 {
                        value = (value << 6) | d;
                        state += 1;
                    } else if d != SKIP {
                        self.state = 6;
                        return Ok(false);
                    }
                }
                2 => {
                    if d >= 0 {
                        value = (value << 6) | d;
                        state += 1;
                    } else if d == EQUALS {
                        memory.push(&mut op, value >> 4)?;
                        state = 4;
                    } else if d != SKIP {
                        self.state = 6;
                        return Ok(false);
                    }
                }
                3 => {
                    if d >= 0 {
                        value = (value << 6) | d;
                        memory.output(op.wrapping_add(2), value)?;
                        memory.output(op.wrapping_add(1), value >> 8)?;
                        memory.output(op, value >> 16)?;
                        op = op.wrapping_add(3);
                        state = 0;
                    } else if d == EQUALS {
                        memory.output(op.wrapping_add(1), value >> 2)?;
                        memory.output(op, value >> 10)?;
                        op = op.wrapping_add(2);
                        state = 5;
                    } else if d != SKIP {
                        self.state = 6;
                        return Ok(false);
                    }
                }
                4 => {
                    if d == EQUALS {
                        state += 1;
                    } else if d != SKIP {
                        self.state = 6;
                        return Ok(false);
                    }
                }
                5 => {
                    if d != SKIP {
                        self.state = 6;
                        return Ok(false);
                    }
                }
                _ => unreachable!("original private decoder state"),
            }
        }
        if !finish {
            self.state = state;
            self.value = value;
            self.coder.op = op;
            return Ok(true);
        }
        match state {
            0 | 5 => {}
            1 | 4 => {
                self.state = 6;
                return Ok(false);
            }
            2 => memory.push(&mut op, value >> 4)?,
            3 => {
                memory.push(&mut op, value >> 10)?;
                memory.push(&mut op, value >> 2)?;
            }
            _ => unreachable!("original private decoder state"),
        }
        self.state = state;
        self.coder.op = op;
        Ok(true)
    }
}
impl Coder for Decoder {
    fn fields(&self) -> &CoderState {
        &self.coder
    }
    fn fields_mut(&mut self) -> &mut CoderState {
        &mut self.coder
    }
    fn max_output_size(&self, length: i32) -> i32 {
        (length.wrapping_mul(3) / 4).wrapping_add(10)
    }
    fn process(
        &mut self,
        input: Option<&ByteArray>,
        offset: i32,
        length: i32,
        finish: bool,
    ) -> Result<bool, CallbackFailure> {
        self.process_data(input,offset,length,finish).map_err(Fault::original)
    }
}

impl Decoder{
    // Primitive completion only: stream field guards end before error construction.
    pub(super) fn process_data(&mut self,input:Option<&ByteArray>,offset:i32,length:i32,finish:bool)
        ->Result<bool,Fault>{
        if self.state==6{return Ok(false)}
        let output=self.coder.output.clone();
        with_memory(input,output.as_ref(),|memory|self.run(memory,offset,length,finish))
    }
}
