// Copyright (C) 2009 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/Pair.java.
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
/// Original nullable pair with immutable object references.
/// Holding table: first / member / original first object / pair drop.
/// Holding table: second / member / original second object / pair drop.
pub struct Pair<F:?Sized,S:?Sized> {
    /// Original first nullable object, without copying its mutable fields.
    pub first:Option<Arc<F>>,
    /// Original second nullable object.
    pub second:Option<Arc<S>>,
}
impl<F:?Sized,S:?Sized> Pair<F,S>{
    /// Original constructor.
    pub fn new(first:Option<Arc<F>>,second:Option<Arc<S>>)->Self{Self{first,second}}
    /// Original static create; generic inference replaces only Java type erasure.
    pub fn create(first:Option<Arc<F>>,second:Option<Arc<S>>)->Self{Self::new(first,second)}
    /// Original equals, with the concrete original classes' virtual equals bodies.
    /// None also represents a non-Pair argument after the caller's type dispatch.
    /// Objects.equals checks allocation identity first, then invokes OTHER's equals
    /// on this pair's corresponding field, preserving short-circuit and direction.
    pub fn equals(&self,other:Option<&Self>,
        mut first:impl FnMut(&F,Option<&F>)->Result<bool,CallbackFailure>,
        mut second:impl FnMut(&S,Option<&S>)->Result<bool,CallbackFailure>)
        ->Result<bool,CallbackFailure>{
        let Some(other)=other else{return Ok(false)};
        if !equal(&other.first,&self.first,&mut first)?{return Ok(false)}
        equal(&other.second,&self.second,&mut second)
    }
    /// XOR of the original first/second hashCode calls; null contributes zero.
    pub fn hash_code(&self,mut first:impl FnMut(&F)->Result<i32,CallbackFailure>,
        mut second:impl FnMut(&S)->Result<i32,CallbackFailure>)->Result<i32,CallbackFailure>{
        let first=match self.first.as_deref(){Some(value)=>first(value)?,None=>0};
        let second=match self.second.as_deref(){Some(value)=>second(value)?,None=>0};
        Ok(first^second)
    }
    /// Original UTF-16 Pair{first second}; callbacks are concrete toString bodies.
    /// Null objects and a toString override returning null both append "null".
    pub fn to_string_native(&self,
        mut first:impl FnMut(&F)->Result<Option<Vec<u16>>,CallbackFailure>,
        mut second:impl FnMut(&S)->Result<Option<Vec<u16>>,CallbackFailure>)
        ->Result<Vec<u16>,CallbackFailure>{
        let mut out=Vec::new();super::append(&mut out,&[80,97,105,114,123])?;
        let a=match self.first.as_deref(){Some(value)=>first(value)?,None=>None};
        super::append(&mut out,a.as_deref().unwrap_or(&[110,117,108,108]))?;
        super::append(&mut out,&[32])?;
        let b=match self.second.as_deref(){Some(value)=>second(value)?,None=>None};
        super::append(&mut out,b.as_deref().unwrap_or(&[110,117,108,108]))?;
        super::append(&mut out,&[125])?;Ok(out)
    }
}
fn equal<T:?Sized>(a:&Option<Arc<T>>,b:&Option<Arc<T>>,
    equals:&mut impl FnMut(&T,Option<&T>)->Result<bool,CallbackFailure>)->Result<bool,CallbackFailure>{
    match (a,b){
        (None,None)=>Ok(true),(Some(a),Some(b)) if Arc::ptr_eq(a,b)=>Ok(true),
        (Some(a),b)=>equals(a,b.as_deref()),_=>Ok(false),
    }
}
