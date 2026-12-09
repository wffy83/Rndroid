// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Object.equals on the actual canonical CharSequence, not TextUtils.equals.
//! The temporary facet owns the SAME TextRef; it does not create a String or
//! span object and never substitutes its envelope's address for Java identity.
use crate::native_spannable::{PlainText,SpannableString,SpannedString,SpannableStringBuilder,SpanObject,Text,TextLease,TextRef};
use native_handler_runtime::CallbackFailure;
use std::any::Any;

struct ObjectFacet(TextRef);
impl SpanObject for ObjectFacet{
    fn as_any(&self)->&dyn Any{self.0.text().as_any()}
    fn object_identity(&self)->usize{self.0.text().object_identity()}
    fn text_value(&self)->Option<&dyn Text>{Some(self.0.text())}
}
/// Original virtual equals. Known String/Spanned classes delegate their real
/// implementations; CharSequence itself does not define character equality.
/// Both outward loans keep callbacks/errors and final foreign release rooted.
pub fn equals(receiver:&TextLease,other:Option<&TextLease>)->Result<bool,CallbackFailure>{
    let facet=other.map(|other|ObjectFacet(other.resident()));
    let other_object=facet.as_ref().map(|other|other as &dyn SpanObject);
    let original=receiver.text();
    let value=if let Some(value)=original.as_any().downcast_ref::<PlainText>(){
        SpanObject::object_equals(value,other_object)
    }else if let Some(value)=original.as_any().downcast_ref::<SpannableString>(){
        SpanObject::object_equals(value,other_object)
    }else if let Some(value)=original.as_any().downcast_ref::<SpannedString>(){
        SpanObject::object_equals(value,other_object)
    }else if let Some(value)=original.as_any().downcast_ref::<SpannableStringBuilder>(){
        SpanObject::object_equals(value,other_object)
    }else{
        Ok(other.map_or(false,|other|original.object_identity()==other.text().object_identity()))
    };
    value
}

/// Original virtual Object.hashCode on the same CharSequence allocation.
pub(crate) fn hash_code(receiver: &TextRef) -> Result<i32, CallbackFailure> {
    let rooted = receiver.rooted();
    let value = rooted.text();
    let known = value.as_any().downcast_ref::<PlainText>().map(|value| value as &dyn SpanObject)
        .or_else(|| value.as_any().downcast_ref::<SpannableString>().map(|value| value as &dyn SpanObject))
        .or_else(|| value.as_any().downcast_ref::<SpannedString>().map(|value| value as &dyn SpanObject))
        .or_else(|| value.as_any().downcast_ref::<SpannableStringBuilder>().map(|value| value as &dyn SpanObject));
    match known {
        Some(value) => value.object_hash(),
        None => Ok(value.object_identity() as i32),
    }
}
