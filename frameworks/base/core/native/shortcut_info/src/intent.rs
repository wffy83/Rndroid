// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ShortcutInfo's original shared Intent fields, using the existing Intent
//! owner's canonical allocation. Ordinary clones retain it; copy_original is
//! the actual Android Intent copying constructor, never a URI round trip.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use crate::native_intent_sdk_owner as owner;
use std::sync::{Mutex,MutexGuard};

/// One original Intent allocation retained by ShortcutInfo.mIntents.
#[derive(Clone)]
pub struct ShortcutIntent(SharedReference);
impl ShortcutIntent{
    /// Adopts the same original Intent API reference.
    /// # Safety
    /// This owned reference has the same-version Intent owner's canonical
    /// Arc<Mutex<Utf16Intent>> issuer. It is not a wrapper or borrowed address.
    pub unsafe fn from_owned_reference(reference:Reference)->Self{Self(SharedReference::from_owned(reference))}
    /// Borrows that exact original reference for an existing Intent operation.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
    fn fields(&self)->MutexGuard<'_,owner::Utf16Intent>{
        // Constructors below publish through that actual owner. The only
        // external adoption is unsafe and requires its same canonical issuer.
        unsafe{&*self.0.as_ptr().cast::<Mutex<owner::Utf16Intent>>()}.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Original new Intent(ACTION_VIEW), with its original remaining defaults.
    pub fn view()->Self{
        let mut intent=owner::Utf16Intent::default();
        intent.value.action=Some("android.intent.action.VIEW".to_utf16_vec());
        unsafe{Self::from_owned_reference(owner::reference(intent))}
    }
    /// Original getAction null test, preserving a present empty String.
    pub fn has_action(&self)->bool{self.fields().value.action.is_some()}
    /// Original addFlags on this SAME Intent.
    pub fn add_flags(&self,flags:u32){self.fields().value.flags |= flags;}
    /// Original selected toUri(0), preserving UTF-16, source bounds and selector.
    pub fn to_uri(&self)->Result<Vec<u16>,CallbackFailure>{
        let fields={self.fields().clone()};owner::to_uri_zero(&fields)
    }
    /// Original parseUri(String,0), allocating exactly its parsed Intent.
    pub fn from_uri(uri:&[u16])->Result<Self,CallbackFailure>{
        owner::parse_uri(Some(uri),0).map(|intent|unsafe{Self::from_owned_reference(owner::reference(intent))})
    }
    /// Original new Intent(source), preserving the owner's copy semantics.
    pub fn copy_original(&self)->Result<Self,CallbackFailure>{
        owner::copy_original(self.0.as_reference()).map(|reference|unsafe{Self::from_owned_reference(reference)})
    }
    /// Original setIntentExtras(intent,null) uses replaceExtras((Bundle)null).
    /// The current producers reject nonnull PersistableBundle elements before
    /// publishing a shortcut; this is their actual null element, not an empty Bundle.
    pub fn restore_null_extras(&self){
        let retired={self.fields().extras.take()};drop(retired);
    }
    /// Original nullable extras field, before any serialization is attempted.
    pub fn has_extras(&self)->bool{self.fields().extras.is_some()}
}
impl std::fmt::Debug for ShortcutIntent{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    out.debug_tuple("Intent").field(&self.0.as_ptr()).finish()
}}
impl PartialEq for ShortcutIntent{fn eq(&self,other:&Self)->bool{self.0.as_ptr()==other.0.as_ptr()}}
impl Eq for ShortcutIntent{}
