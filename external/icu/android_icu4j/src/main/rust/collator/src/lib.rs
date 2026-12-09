// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! The selected ICU4J Collator constructor/attributes over the SAME ICU4C
//! collation data and engine. No Shim/service cache/rules engine is copied.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_failure_client::CallbackFailure;
use std::{ffi::{c_char,c_void,CString},ptr::NonNull};

extern "C"{
    fn ucol_open_72(locale:*const c_char,status:*mut i32)->*mut c_void;
    fn ucol_close_72(peer:*mut c_void);
    fn ucol_setAttribute_72(peer:*mut c_void,attribute:i32,value:i32,status:*mut i32);
    fn ucol_setReorderCodes_72(peer:*mut c_void,codes:*const i32,length:i32,status:*mut i32);
    fn ucol_setMaxVariable_72(peer:*mut c_void,group:i32,status:*mut i32);
    fn ucol_getEquivalentReorderCodes_72(code:i32,output:*mut i32,capacity:i32,status:*mut i32)->i32;
    fn u_getPropertyValueEnum_72(property:i32,name:*const c_char)->i32;
    fn uiter_setString_72(iterator:*mut UCharIterator,text:*const u16,length:i32);
    fn ucol_strcollIter_72(peer:*const c_void,left:*mut UCharIterator,
        right:*mut UCharIterator,status:*mut i32)->i32;
}
// Exact public C layout from ICU's unicode/uiter.h. ICU initializes these
// stack-only UTF-16 views and supplies EVERY iteration operation; no Rust
// iterator/collation/normalization algorithm is implemented here.
#[repr(C)]
struct UCharIterator{
    context:*const c_void,length:i32,start:i32,index:i32,limit:i32,reserved_field:i32,
    get_index:Option<unsafe extern "C" fn(*mut UCharIterator,i32)->i32>,
    move_index:Option<unsafe extern "C" fn(*mut UCharIterator,i32,i32)->i32>,
    has_next:Option<unsafe extern "C" fn(*mut UCharIterator)->i8>,
    has_previous:Option<unsafe extern "C" fn(*mut UCharIterator)->i8>,
    current:Option<unsafe extern "C" fn(*mut UCharIterator)->i32>,
    next:Option<unsafe extern "C" fn(*mut UCharIterator)->i32>,
    previous:Option<unsafe extern "C" fn(*mut UCharIterator)->i32>,
    reserved_fn:Option<unsafe extern "C" fn(*mut UCharIterator,i32)->i32>,
    get_state:Option<unsafe extern "C" fn(*const UCharIterator)->u32>,
    set_state:Option<unsafe extern "C" fn(*mut UCharIterator,u32,*mut i32)>,
}
/// One independently owned original collator. Callers serialize all methods,
/// as java.text.Collator's monitor does; ICU data remains process shared.
pub struct Collator(NonNull<c_void>);
unsafe impl Send for Collator{}
impl Drop for Collator{fn drop(&mut self){unsafe{ucol_close_72(self.0.as_ptr());}}}

#[derive(Debug)]struct NativeFailure(i32);
impl std::fmt::Display for NativeFailure{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    write!(out,"shared ICU4C Collator UErrorCode {}",self.0)}}
impl std::error::Error for NativeFailure{}
fn checked(status:i32)->Result<(),CallbackFailure>{
    match status{code if code<=0=>Ok(()),7=>Err(native_throwable_sdk::out_of_memory_failure()),
        code=>Err(CallbackFailure::new(NativeFailure(code)))}
}
fn illegal(message:&str)->CallbackFailure{
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
fn native_text(value:&[u16])->Result<CString,CallbackFailure>{
    let mut bytes=Vec::new();bytes.try_reserve_exact(value.len())
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    for unit in value{
        if *unit==0||*unit>127{return Err(CallbackFailure::new(UnpairedEncoding));}
        bytes.push(*unit as u8);
    }
    Ok(CString::new(bytes).expect("explicit invariant nonzero locale units"))
}
fn keyword(name:&[u16],key:&str)->Option<Vec<u16>>{
    native_icu_locale_id::keyword_value(name,&key.to_utf16_vec())
}
fn equal(value:&[u16],expected:&str)->bool{
    value.len()==expected.len()&&value.iter().zip(expected.bytes()).all(|(left,right)|
        if (65..=90).contains(left){*left+32==u16::from(right.to_ascii_lowercase())}
        else{*left==u16::from(right.to_ascii_lowercase())})
}
fn choice(key:&str,value:&[u16],values:&[&str])->Result<i32,CallbackFailure>{
    if let Some(index)=values.iter().position(|expected|equal(value,expected)){return Ok(index as i32);}
    let mut message=format!("illegal locale keyword=value: {key}=").to_utf16_vec();
    message.extend_from_slice(value);
    Err(native_throwable_sdk::illegal_argument_message(Some(&message)))
}
fn yes_no(key:&str,value:&[u16])->Result<bool,CallbackFailure>{choice(key,value,&["yes","no"]).map(|index|index==0)}

fn locale_failure(error: native_icu_ulocale_owner::DateLocaleError) -> CallbackFailure {
    error.into_callback_failure()
}
impl Collator{
    pub fn get_instance(locale:&native_locale_client::LocaleValue)->Result<Self,CallbackFailure>{
        let name=native_icu_ulocale_owner::date_locale_name(locale).map_err(locale_failure)?;
        // CollatorServiceShim's makeInstance/root fallback uses only the actual
        // collation type before the caller's ordered keyword setter sequence.
        // ICU4C loadTailoring uses ures_openNoDefault, not ICU's global default.
        let mut base=native_icu_locale_id::base_name(&name);
        if let Some(collation)=keyword(&name,"collation"){
            base.extend("@collation=".encode_utf16());base.extend(collation);
        }
        let base=native_text(&base)?;let mut status=0;
        let pointer=unsafe{ucol_open_72(base.as_ptr(),&mut status)};
        // Admit ownership before inspecting failure; even a partial C peer is
        // retired on failure rather than leaking a failed factory prefix.
        let peer=NonNull::new(pointer).map(Self);
        checked(status)?;
        let mut peer=peer.ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        peer.set_keywords(&name)?;
        Ok(peer)
    }
    fn attribute(&mut self,attribute:i32,value:i32)->Result<(),CallbackFailure>{
        let mut status=0;unsafe{ucol_setAttribute_72(self.0.as_ptr(),attribute,value,&mut status);}
        checked(status)
    }
    /// ICU strength domain; the java.text wrapper maps IDENTICAL separately.
    pub fn set_strength(&mut self,value:i32)->Result<(),CallbackFailure>{
        if !matches!(value,0|1|2|3|15){return Err(illegal(&format!("illegal strength value {value}")));}
        self.attribute(5,value)
    }
    /// ICU Collator's NO_DECOMPOSITION=16/CANONICAL_DECOMPOSITION=17.
    pub fn set_decomposition(&mut self,value:i32)->Result<(),CallbackFailure>{
        if !matches!(value,16|17){return Err(illegal("Wrong decomposition mode."));}
        self.attribute(4,value)
    }
    /// Compare original UTF-16 code units (including NUL/unpaired surrogates)
    /// with this SAME ICU peer, strength, normalization and tailoring. The
    /// status-bearing mature iterator entry preserves native allocation errors
    /// which ucol_strcoll's local, unreported UErrorCode would discard.
    pub fn compare(&mut self,left:&[u16],right:&[u16])->Result<i32,CallbackFailure>{
        // A real Java String's length is signed int. Longer SDK spans cannot
        // represent either original String and do not reach the ICU backend.
        let left_length=i32::try_from(left.len()).map_err(|_|CallbackFailure::new(UnpairedStringLength))?;
        let right_length=i32::try_from(right.len()).map_err(|_|CallbackFailure::new(UnpairedStringLength))?;
        let mut left_iterator=std::mem::MaybeUninit::<UCharIterator>::uninit();
        let mut right_iterator=std::mem::MaybeUninit::<UCharIterator>::uninit();
        let mut status=0;
        let result=unsafe{
            uiter_setString_72(left_iterator.as_mut_ptr(),left.as_ptr(),left_length);
            uiter_setString_72(right_iterator.as_mut_ptr(),right.as_ptr(),right_length);
            ucol_strcollIter_72(self.0.as_ptr(),left_iterator.as_mut_ptr(),right_iterator.as_mut_ptr(),&mut status)
        };
        checked(status)?;Ok(result)
    }
    fn set_keywords(&mut self,name:&[u16])->Result<(),CallbackFailure>{
        // Original ordering and concrete Java errors, including a present
        // deprecated key BEFORE reading any of the supported keyword values.
        for (key,message) in [("colHiraganaQuaternary","locale keyword kh/colHiraganaQuaternary"),
            ("variableTop","locale keyword vt/variableTop")]{
            if keyword(name,key).is_some(){return Err(native_throwable_sdk::unsupported_operation_message(Some(
                &message.to_utf16_vec())));}
        }
        if let Some(value)=keyword(name,"colStrength"){
            let strength=choice("colStrength",&value,&["primary","secondary","tertiary","quaternary","identical"])?;
            self.set_strength(if strength<=3{strength}else{15})?;
        }
        if let Some(value)=keyword(name,"colBackwards"){self.attribute(0,if yes_no("colBackwards",&value)?{17}else{16})?;}
        if let Some(value)=keyword(name,"colCaseLevel"){self.attribute(3,if yes_no("colCaseLevel",&value)?{17}else{16})?;}
        if let Some(value)=keyword(name,"colCaseFirst"){
            let value=choice("colCaseFirst",&value,&["no","lower","upper"])?;
            // no executes the same two Java setters; the second preserves the
            // already cleared CASE_FIRST state rather than selecting a side.
            self.attribute(2,match value{0=>16,1=>24,_=>25})?;
        }
        if let Some(value)=keyword(name,"colAlternate"){
            let value=choice("colAlternate",&value,&["non-ignorable","shifted"])?;
            self.attribute(1,if value==0{21}else{20})?;
        }
        if let Some(value)=keyword(name,"colNormalization"){
            self.set_decomposition(if yes_no("colNormalization",&value)?{17}else{16})?;
        }
        if let Some(value)=keyword(name,"colNumeric"){self.attribute(7,if yes_no("colNumeric",&value)?{17}else{16})?;}
        if let Some(value)=keyword(name,"colReorder"){
            let mut codes=Vec::new();
            for script in value.split(|unit|*unit==45){
                if codes.len()==205{
                    let mut message="too many script codes for colReorder locale keyword: ".to_utf16_vec();
                    message.extend_from_slice(&value);return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
                }
                let code=if script.len()==4{
                    let text=native_text(script)?;
                    let code=unsafe{u_getPropertyValueEnum_72(0x100a,text.as_ptr())};
                    if code<0{
                        let mut message="Invalid name: ".to_utf16_vec();
                        message.extend_from_slice(script);
                        return Err(native_throwable_sdk::illegal_argument_declared_message(
                            "android.icu.impl.IllegalIcuArgumentException",Some(&message)));
                    }code
                }else{0x1000+choice("colReorder",script,&["space","punct","symbol","currency","digit"])?};
                codes.push(code);
            }
            validate_reorder_diagnostics(&codes)?;
            let mut status=0;unsafe{ucol_setReorderCodes_72(self.0.as_ptr(),codes.as_ptr(),codes.len() as i32,&mut status);}
            checked(status)?;
        }
        if let Some(value)=keyword(name,"kv"){
            let group=0x1000+choice("kv",&value,&["space","punct","symbol","currency","digit"])?;
            if group>0x1003{return Err(illegal(&format!("illegal max variable group {group}")));}
            let mut status=0;unsafe{ucol_setMaxVariable_72(self.0.as_ptr(),group,&mut status);}checked(status)?;
        }
        Ok(())
    }
}
/// Preserve the Java throw messages while obtaining equivalence from the
/// mature SAME ICU root data, not a copied script table/reordering algorithm.
/// The actual ordering/settings computation remains ucol_setReorderCodes.
fn validate_reorder_diagnostics(codes:&[i32])->Result<(),CallbackFailure>{
    if codes.len()<=1{return Ok(());}
    fn admit(code:i32,seen:&mut[bool;205])->Result<(),CallbackFailure>{
        let mut equivalents=[0_i32;205];let mut status=0;
        let length=unsafe{ucol_getEquivalentReorderCodes_72(code,equivalents.as_mut_ptr(),205,&mut status)};
        checked(status)?;
        let index=|code:i32|if (0..200).contains(&code){Some(code as usize)}
            else if (0x1000..0x1005).contains(&code){Some((code-0x1000) as usize+200)}else{None};
        let entries=&equivalents[..length as usize];
        if entries.iter().filter_map(|code|index(*code)).any(|index|seen[index]){
            let code=if code<0x1000{code.to_string()}else{format!("0x{code:x}")};
            return Err(illegal(&format!("setReorderCodes(): duplicate or equivalent script {code}")));
        }
        for index in entries.iter().filter_map(|code|index(*code)){seen[index]=true;}
        Ok(())
    }
    let mut seen=[false;205];
    for (index,code) in codes.iter().copied().enumerate(){
        if code==103{ // UScript.UNKNOWN: remaining scripts are handled from the high end.
            for code in codes[index+1..].iter().copied().rev(){
                if code==103{return Err(illegal("setReorderCodes(): duplicate UScript.UNKNOWN"));}
                admit(code,&mut seen)?;
            }
            break;
        }
        admit(code,&mut seen)?;
    }
    Ok(())
}
#[derive(Debug)]struct UnpairedEncoding;
impl std::fmt::Display for UnpairedEncoding{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    out.write_str("ULocale collation ID outside the selected invariant encoding is unpaired")}}
impl std::error::Error for UnpairedEncoding{}
#[derive(Debug)]struct UnpairedStringLength;
impl std::fmt::Display for UnpairedStringLength{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    out.write_str("Collator UTF-16 span exceeds the original String length domain")}}
impl std::error::Error for UnpairedStringLength{}
