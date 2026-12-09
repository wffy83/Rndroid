// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StringJoiner fields/add/toString used by the LinkProperties
//! diagnostic. Strings are same Core immutable values; no Framework join state.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use native_core_oj::native_java_lang_string;
use native_utf16::EncodeUtf16 as _;
use native_java_lang_string::value::SharedUtf16;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
type Result<T>=std::result::Result<T,CallbackFailure>;

/// Selected original String arguments, with literal VM shape lowered to static
/// text. This is not a second Android String allocation or identity protocol.
#[derive(Clone)]
pub enum JoinText{
    /// Original immutable declaration literal (all selected literals are ASCII).
    Literal(&'static str),
    /// Same actual original String value, without a character copy on add.
    String(SharedUtf16),
}
impl JoinText{
    fn length(&self)->i32{match self{Self::Literal(value)=>value.encode_utf16().count()as i32,
        Self::String(value)=>value.as_slice().len()as i32}}
    fn copy_into(&self,output:&mut Vec<u16>){match self{
        Self::Literal(value)=>output.extend(value.encode_utf16()),Self::String(value)=>output.extend_from_slice(value.as_slice())}}
}
/// Same original StringJoiner state, including the eight-slot initial array
/// and delimiter-inclusive len. Selected callers all have nonempty delimiters
/// around their result; compactElts/merge/setEmptyValue are not selected here.
pub struct StringJoiner{prefix:JoinText,delimiter:JoinText,suffix:JoinText,
    elements:Option<Vec<Option<JoinText>>>,size:i32,length:i32}
fn chars(length:i32)->Result<Vec<u16>>{
    if length<0{return Err(native_throwable_sdk::negative_array_size_message(Some(&length.to_string().to_utf16_vec())));}
    let mut values=Vec::new();values.try_reserve_exact(length as usize)
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;Ok(values)
}
fn string(chars:&[u16])->Result<Arc<Vec<u16>>>{
    let mut value=self::chars(chars.len()as i32)?;value.extend_from_slice(chars);Ok(Arc::new(value))
}
impl StringJoiner{
    /// Original constructor for the selected nonnull String arguments. No
    /// backing array is allocated until the first actual add.
    pub fn new(delimiter:JoinText,prefix:JoinText,suffix:JoinText)->Self{
        Self{prefix,delimiter,suffix,elements:None,size:0,length:0}
    }
    /// Original add(String.valueOf): null becomes literal null, then grow
    /// array, update length, and store. Failed grow keeps prior fields intact.
    pub fn add(&mut self,text:Option<JoinText>)->Result<()>{
        let text=text.unwrap_or(JoinText::Literal("null"));
        if self.elements.is_none(){
            let mut elements=Vec::new();elements.try_reserve_exact(8)
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            elements.resize_with(8,||None);self.elements=Some(elements);
        }else{
            let elements=self.elements.as_mut().expect("initialized array");
            if self.size as usize==elements.len(){
                let length=self.size.wrapping_mul(2);
                if length<0{return Err(native_throwable_sdk::negative_array_size_message(Some(&length.to_string().to_utf16_vec())));}
                elements.try_reserve_exact(length as usize-elements.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
                elements.resize_with(length as usize,||None);
            }
            self.length=self.length.wrapping_add(self.delimiter.length());
        }
        self.length=self.length.wrapping_add(text.length());
        self.elements.as_mut().expect("new array")[self.size as usize]=Some(text);self.size=self.size.wrapping_add(1);Ok(())
    }
    /// Original toString for the actual nonempty-prefix/suffix diagnostics.
    pub fn text(&mut self)->Result<Arc<Vec<u16>>>{
        let add_length=self.prefix.length().wrapping_add(self.suffix.length());
        if add_length==0{
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "StringJoiner empty-prefix compactElts has no selected Native consumer")));
        }
        let mut value=chars(self.length.wrapping_add(add_length))?;self.prefix.copy_into(&mut value);
        if let Some(elements)=&self.elements{
            let size=self.size as usize;let mut index=0;
            while index<size{
                if index!=0{self.delimiter.copy_into(&mut value);}elements[index].as_ref().expect("filled").copy_into(&mut value);
                index+=1;
            }
        }
        self.suffix.copy_into(&mut value);string(&value)
    }
}
