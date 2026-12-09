// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Base64.Encoder fields, tails, 19-tuple lines and exact commit order.
use crate::native_android_util_base64::{
    bytes::{with_memory, Fault, Memory},
    ByteArray, Coder, CoderState, CRLF, NO_PADDING, NO_WRAP, URL_SAFE,
};
use native_handler_runtime::CallbackFailure;
static ENCODE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
static ENCODE_WEBSAFE: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
/// Original Encoder, storing its private two-byte tail inline.
/// - coder.output / inherited member / same escaped output array / replacement/final hold.
/// - alphabet / immutable class table loan / selected alphabet / process lifetime.
/// - tail / original private value stored inline / unfinished tuple / encoder drop.
/// The private tail never escapes and has no identity consumer.
pub struct Encoder {
    /// Original inherited mutable output/count.
    pub coder: CoderState,
    tail: [u8; 2],
    /// Original package-private tailLen, also inspected by the original package test.
    pub tail_len: i32,
    count: i32,
    padding: bool,
    newline: bool,
    cr: bool,
    alphabet: &'static [u8; 64],
}
impl Encoder {
    /// Original 76-column line grouping.
    pub const LINE_GROUPS: i32 = 19;
    /// Original constructor, including the NO_WRAP count sentinel.
    pub fn new(flags: i32, output: Option<ByteArray>) -> Self {
        Self {
            coder: CoderState { output, op: 0 },
            tail: [0; 2],
            tail_len: 0,
            count: if flags & NO_WRAP == 0 {
                Self::LINE_GROUPS
            } else {
                -1
            },
            padding: flags & NO_PADDING == 0,
            newline: flags & NO_WRAP == 0,
            cr: flags & CRLF != 0,
            alphabet: if flags & URL_SAFE == 0 {
                ENCODE
            } else {
                ENCODE_WEBSAFE
            },
        }
    }
    /// Original final do_padding field.
    pub fn do_padding(&self) -> bool {
        self.padding
    }
    /// Original final do_newline field.
    pub fn do_newline(&self) -> bool {
        self.newline
    }
    /// Original final do_cr field, retained even when NO_WRAP is set.
    pub fn do_cr(&self) -> bool {
        self.cr
    }
    fn tail(&self, index: i32) -> Result<i32, Fault> {
        self.tail
            .get(index as usize)
            .copied()
            .map(i32::from)
            .ok_or(Fault::Bounds { length: 2, index })
    }
    fn save(&mut self, index: i32, value: i32) -> Result<(), Fault> {
        let slot = self
            .tail
            .get_mut(index as usize)
            .ok_or(Fault::Bounds { length: 2, index })?;
        *slot = value as u8;
        Ok(())
    }
    fn alphabet(&self, index: i32) -> i32 {
        i32::from(self.alphabet[(index & 63) as usize])
    }
    fn advance_input(memory: &Memory<'_, '_>, p: &mut i32) -> Result<i32, Fault> {
        let index = *p;
        *p = p.wrapping_add(1);
        memory.input(index)
    }
    fn line(&self, memory: &mut Memory<'_, '_>, op: &mut i32) -> Result<(), Fault> {
        if self.cr {
            memory.push(op, 13)?;
        }
        memory.push(op, 10)
    }
    fn run(
        &mut self,
        memory: &mut Memory<'_, '_>,
        offset: i32,
        length: i32,
        finish: bool,
    ) -> Result<bool, Fault> {
        let mut op = 0i32;
        let mut count = self.count;
        let mut p = offset;
        let end = length.wrapping_add(offset);
        let mut v = -1;
        match self.tail_len {
            0 => {}
            1 => {
                if p.wrapping_add(2) <= end {
                    v = (self.tail(0)? << 16)
                        | (Self::advance_input(memory, &mut p)? << 8)
                        | Self::advance_input(memory, &mut p)?;
                    self.tail_len = 0;
                }
            }
            2 => {
                if p.wrapping_add(1) <= end {
                    v = (self.tail(0)? << 16)
                        | (self.tail(1)? << 8)
                        | Self::advance_input(memory, &mut p)?;
                    self.tail_len = 0;
                }
            }
            _ => {}
        }
        if v != -1 {
            memory.push(&mut op, self.alphabet(v >> 18))?;
            memory.push(&mut op, self.alphabet(v >> 12))?;
            memory.push(&mut op, self.alphabet(v >> 6))?;
            memory.push(&mut op, self.alphabet(v))?;
            count = count.wrapping_sub(1);
            if count == 0 {
                self.line(memory, &mut op)?;
                count = Self::LINE_GROUPS;
            }
        }
        while p.wrapping_add(3) <= end {
            v = (memory.input(p)? << 16)
                | (memory.input(p.wrapping_add(1))? << 8)
                | memory.input(p.wrapping_add(2))?;
            memory.output(op, self.alphabet(v >> 18))?;
            memory.output(op.wrapping_add(1), self.alphabet(v >> 12))?;
            memory.output(op.wrapping_add(2), self.alphabet(v >> 6))?;
            memory.output(op.wrapping_add(3), self.alphabet(v))?;
            p = p.wrapping_add(3);
            op = op.wrapping_add(4);
            count = count.wrapping_sub(1);
            if count == 0 {
                self.line(memory, &mut op)?;
                count = Self::LINE_GROUPS;
            }
        }
        if finish {
            if p.wrapping_sub(self.tail_len) == end.wrapping_sub(1) {
                let mut t = 0;
                v = (if self.tail_len > 0 {
                    let x = self.tail(t)?;
                    t += 1;
                    x
                } else {
                    Self::advance_input(memory, &mut p)?
                }) << 4;
                self.tail_len = self.tail_len.wrapping_sub(t);
                memory.push(&mut op, self.alphabet(v >> 6))?;
                memory.push(&mut op, self.alphabet(v))?;
                if self.padding {
                    memory.push(&mut op, 61)?;
                    memory.push(&mut op, 61)?;
                }
                if self.newline {
                    self.line(memory, &mut op)?;
                }
            } else if p.wrapping_sub(self.tail_len) == end.wrapping_sub(2) {
                let mut t = 0;
                let first = if self.tail_len > 1 {
                    let x = self.tail(t)?;
                    t += 1;
                    x
                } else {
                    Self::advance_input(memory, &mut p)?
                };
                let second = if self.tail_len > 0 {
                    let x = self.tail(t)?;
                    t += 1;
                    x
                } else {
                    Self::advance_input(memory, &mut p)?
                };
                v = (first << 10) | (second << 2);
                self.tail_len = self.tail_len.wrapping_sub(t);
                memory.push(&mut op, self.alphabet(v >> 12))?;
                memory.push(&mut op, self.alphabet(v >> 6))?;
                memory.push(&mut op, self.alphabet(v))?;
                if self.padding {
                    memory.push(&mut op, 61)?;
                }
                if self.newline {
                    self.line(memory, &mut op)?;
                }
            } else if self.newline && op > 0 && count != Self::LINE_GROUPS {
                self.line(memory, &mut op)?;
            }
        } else if p == end.wrapping_sub(1) {
            let index = self.tail_len;
            self.tail_len = self.tail_len.wrapping_add(1);
            self.save(index, memory.input(p)?)?;
        } else if p == end.wrapping_sub(2) {
            let index = self.tail_len;
            self.tail_len = self.tail_len.wrapping_add(1);
            self.save(index, memory.input(p)?)?;
            let index = self.tail_len;
            self.tail_len = self.tail_len.wrapping_add(1);
            self.save(index, memory.input(p.wrapping_add(1))?)?;
        }
        // Original Java asserts are disabled; neither branch resets count after final tail newline.
        self.coder.op = op;
        self.count = count;
        Ok(true)
    }
}
impl Coder for Encoder {
    fn fields(&self) -> &CoderState {
        &self.coder
    }
    fn fields_mut(&mut self) -> &mut CoderState {
        &mut self.coder
    }
    fn max_output_size(&self, length: i32) -> i32 {
        (length.wrapping_mul(8) / 5).wrapping_add(10)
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

impl Encoder{
    // Primitive completion only: stream field guards end before error construction.
    pub(super) fn process_data(&mut self,input:Option<&ByteArray>,offset:i32,length:i32,finish:bool)
        ->Result<bool,Fault>{
        let output=self.coder.output.clone();
        with_memory(input,output.as_ref(),|memory|self.run(memory,offset,length,finish))
    }
}
