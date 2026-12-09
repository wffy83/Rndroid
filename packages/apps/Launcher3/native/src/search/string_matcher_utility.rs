// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The selected original break predicate and UTF16-indexed label breakpoints.
//! The original constructor's Collator state/errors still occur. This real
//! caller uses only isBreak; search comparisons are not a second implementation.
use native_handler_runtime::CallbackFailure;

pub struct StringMatcher{_collator:native_collator_sdk::Collator}
impl StringMatcher{
    pub fn get_instance()->Result<Self,CallbackFailure>{
        let collator=native_collator_sdk::Collator::get_instance()?;
        collator.set_strength(0)?;
        collator.set_decomposition(1)?;
        Ok(Self{_collator:collator})
    }
    fn is_break(&self,current:i32,previous:i32,next:i32)->bool{is_break(current,previous,next)}
}

/// Character.codePointAt(CharSequence,index), not a UTF16 decoder which skips
/// the trailing surrogate's separate original index in the outer Java loop.
pub(crate) fn code_point_at(text:&[u16],index:usize)->i32{
    let first=text[index];
    if (0xd800..=0xdbff).contains(&first)&&index+1<text.len(){
        let second=text[index+1];
        if (0xdc00..=0xdfff).contains(&second){
            return 0x10000+((i32::from(first)-0xd800)<<10)+(i32::from(second)-0xdc00);
        }
    }
    i32::from(first)
}
fn category(text:&[u16],index:usize)->i32{native_character_sdk::get_type(code_point_at(text,index))}

/// Original StringMatcher.isBreak; these are Java Character category values,
/// not Rust Unicode classes or unadjusted ICU category numbers.
pub fn is_break(current:i32,previous:i32,next:i32)->bool{
    if matches!(previous,0|12|13|14){return true;}
    match current{
        1=>{if !matches!(next,1|28|9|0){return true;}previous!=1},
        3=>previous!=1,
        2=>previous>5||previous<=0,
        9|10|11=>!matches!(previous,9|10|11),
        25|26|24|20=>true,
        _=>false,
    }
}
/// Original IntArray's selected contents. It remains the same field value
/// throughout subsequent title layout; there is no locale/search-result cache.
pub fn get_list_of_breakpoints(input:&[u16],matcher:&StringMatcher)->Vec<i32>{
    if input.len()<=2||input.contains(&0x20){
        return input.iter().enumerate().filter(|(_,unit)|**unit==0x20)
            .map(|(index,_)|(index as i32).wrapping_sub(1)).collect();
    }
    let mut output=Vec::new();
    let mut current=category(input,0);let mut next=category(input,1);
    for index in 1..input.len(){
        let previous=current;current=next;
        next=if index<input.len()-1{category(input,index+1)}else{0};
        if matcher.is_break(current,previous,next){output.push((index as i32).wrapping_sub(1));}
    }
    output
}
