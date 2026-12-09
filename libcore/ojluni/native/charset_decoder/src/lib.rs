/*
 * Copyright (C) 2014 The Android Open Source Project
 * Copyright (c) 2000, 2020, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */
//! Original CharsetDecoder REPORT state transitions; ICU owns the converter and pending bytes.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_charset_decoder;
#[cfg(not(native_framework_libcore))]
extern crate native_charset_encoder;

use std::ffi::{c_char,c_void};
#[cfg(not(target_os="android"))]
use native_icu_charset_decoder_abi as icu;
#[cfg(target_os="android")]
use native_core_icu4j::native_icu_charset_decoder_owner as icu;
pub use icu::CoderResult;
pub struct Decoder { owner:*mut c_void,state:i32 }
impl Drop for Decoder {fn drop(&mut self){unsafe{icu::native_icu_charset_decoder_destroy(self.owner);}}}
impl Decoder {
    /// Original newDecoder().onMalformedInput(REPLACE).onUnmappableCharacter(REPLACE)
    /// .replaceWith(replacement), used by BatteryStats' wakeup thread. Default decoders
    /// retain U+FFFD; only this same instance changes its ICU callback replacement.
    /// # Safety
    /// name is a selected canonical NUL-terminated ICU name, not a public alias lookup.
    #[cfg(target_os="android")]
    pub unsafe fn new_replace_with(name:*const c_char,replacement:&[u16])
        ->Result<Self,crate::native_charset_encoder::Error>{
        use crate::native_charset_encoder::Error;
        let decoder=Self::new_replace_typed(name)?;
        if replacement.is_empty(){return Err(Error::illegal_replacement("Empty replacement"));}
        if replacement.len() as f32>decoder.max_chars_per_byte(){
            return Err(Error::illegal_replacement("Replacement too long"));
        }
        icu::configure(decoder.owner,false,false,replacement).map_err(|error|Error::icu(error))?;
        Ok(decoder)
    }
    /// StreamDecoder's original default replacement and two REPLACE actions.
    /// # Safety
    /// name is an ICU canonical name selected by the original Charset owner.
    #[cfg(target_os="android")]
    pub unsafe fn new_replace_typed(name:*const c_char)->Result<Self,crate::native_charset_encoder::Error>{
        use crate::native_charset_encoder::Error;
        let owner=icu::create_typed(name).map_err(|error|Error::icu(error))?;
        let decoder=Self{owner,state:0};
        icu::configure(owner,false,true,&[0xfffd]).map_err(|error|Error::icu(error))?;
        icu::configure(owner,false,false,&[0xfffd]).map_err(|error|Error::icu(error))?;
        Ok(decoder)
    }
    /// Files.newBufferedReader's same ICU decoder with both original REPORT actions.
    /// # Safety
    /// name is the canonical charset selected by the original owner.
    #[cfg(target_os="android")]
    pub unsafe fn new_report_typed(name:*const c_char)->Result<Self,crate::native_charset_encoder::Error>{
        use crate::native_charset_encoder::Error;
        let owner=icu::create_typed(name).map_err(|error|Error::icu(error))?;
        let decoder=Self{owner,state:0};
        icu::configure(owner,true,true,&[0xfffd]).map_err(|error|Error::icu(error))?;
        Ok(decoder)
    }
    /// Original thrown decodeLoop completion vs the outer CharsetDecoder state check.
    /// Normal UNDERFLOW/OVERFLOW and REPLACE coder results do not become exceptions.
    #[cfg(target_os="android")]
    pub fn check_result(&self,result:&CoderResult,end:bool)->Result<(),crate::native_charset_encoder::Error>{
        use crate::native_charset_encoder::Error;
        match result.kind{
            4=>Err(unsafe{Error::icu(icu::decode_failure(result.detail))}.malfunction()),
            5=>Err(Error::illegal_state(result.detail,if end{2}else{1})),
            _=>Ok(())
        }
    }
    pub fn average_chars_per_byte(&self) -> f32 {
        unsafe { icu::native_icu_charset_decoder_average_chars(self.owner) }
    }
    /// # Safety
    /// name is an ICU canonical name, not a public Charset alias lookup.
    pub unsafe fn new_report(name:*const c_char)->Result<Self,i32>{
        Self::create(name,true)
    }
    /// InputStreamReader's original REPLACE/REPLACE decoder; ICU retains conversion state.
    /// # Safety
    /// name is the selected ICU canonical name, not an unchecked public Charset alias.
    pub unsafe fn new_replace(name:*const c_char)->Result<Self,i32>{
        Self::create(name,false)
    }
    unsafe fn create(name:*const c_char,report:bool)->Result<Self,i32>{
        let mut error=0; let owner=icu::native_icu_charset_decoder_create(name,report,&mut error);
        if owner.is_null(){Err(error)}else{Ok(Self{owner,state:0})}
    }
    // Original CharsetDecoderICU.MAX_CHARS_PER_BYTE, not a UTF-8 shortcut.
    pub fn max_chars_per_byte(&self)->f32{2.0}
    /// # Safety
    /// Valid nonoverlapping array spans and positions; exclusive decoder.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn decode(&mut self,input:*const u8,length:i32,position:i32,
        output:*mut u16,capacity:i32,offset:i32,end:bool)->CoderResult{
        if self.state!=0 && self.state!=1 && !(end && self.state==2){
            return CoderResult{kind:5,detail:self.state,input:position,output:offset};
        }
        self.state=if end{2}else{1};
        let mut r=icu::native_icu_charset_decoder_decode(self.owner,input,length,position,output,capacity,offset);
        if r.kind==0 && end && r.input<length{r.kind=2;r.detail=length-r.input;}
        // ICU's selected callbacks consume/replace bad bytes, including pending input in
        // flush. The original REPORT caller's position accounting is unchanged.
        r
    }
    /// # Safety
    /// Output span/offset valid; exclusive decoder.
    pub unsafe fn flush(&mut self,output:*mut u16,capacity:i32,offset:i32)->CoderResult{
        if self.state==2{
            let r=icu::native_icu_charset_decoder_flush(self.owner,output,capacity,offset);
            if r.kind==0{self.state=3;} return r;
        }
        CoderResult{kind:if self.state==3{0}else{5},detail:self.state,input:0,output:offset}
    }
    pub fn reset(&mut self){unsafe{icu::native_icu_charset_decoder_reset(self.owner);}self.state=0;}
}
