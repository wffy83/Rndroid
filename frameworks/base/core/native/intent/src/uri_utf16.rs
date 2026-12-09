// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Intent.toUri(0) for the reached lossless original objects. This is not the
//! older constructor-only String projection and never silently drops extras.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_intent::Utf16ComponentName;
use super::Utf16Intent;
use native_handler_runtime::CallbackFailure;

fn append(output:&mut Vec<u16>,text:&str){output.extend(text.encode_utf16());}
fn entry(output:&mut Vec<u16>,name:&str,text:&[u16],slash:bool){
    append(output,name);output.push(b'=' as u16);
    append(output,&crate::native_uri_encode::encode_utf16(text,slash));output.push(b';' as u16);
}
    /// Original toUri(0), preserving UTF-16 data spelling, ArraySet category
    /// order and selector/source bounds. The selected manifest and launch
    /// constructors have no extras; a future Bundle traversal remains explicit
    /// unpaired rather than losing values in persistence.
    pub fn to_uri_zero(intent:&Utf16Intent)->Result<Vec<u16>,CallbackFailure>{
        let mut output=intent.value.data_uri.as_ref().map_or_else(Vec::new,|uri|uri.spelling());
        let mut fragment=Vec::new();
        to_uri_inner(intent,&mut fragment,None,Some("android.intent.action.VIEW"))?;
        if let Some(selector)=intent.selector.as_ref(){
            append(&mut fragment,"SEL;");
            to_uri_inner(selector,&mut fragment,selector.value.data_uri.as_ref().and_then(|uri|uri.scheme()),None)?;
        }
        if !fragment.is_empty(){append(&mut output,"#Intent;");output.extend(fragment);append(&mut output,"end");}
        Ok(output)
    }
    fn to_uri_inner(intent:&Utf16Intent,output:&mut Vec<u16>,scheme:Option<&[u16]>,default_action:Option<&str>)
        ->Result<(),CallbackFailure>{
        if let Some(scheme)=scheme{entry(output,"scheme",scheme,false);}
        if let Some(action)=intent.value.action.as_ref(){
            if default_action.map_or(true,|default|!action.iter().copied().eq(default.encode_utf16())){
                entry(output,"action",action,false);
            }
        }
        for category in intent.value.categories.iter(){entry(output,"category",category,false);}
        if let Some(mime)=intent.value.mime_type.as_ref(){entry(output,"type",mime,true);}
        if let Some(identifier)=intent.value.identifier.as_ref(){entry(output,"identifier",identifier,true);}
        if intent.value.flags!=0{append(output,&format!("launchFlags=0x{:x};",intent.value.flags));}
        if let Some(package)=intent.value.package_name.as_ref(){entry(output,"package",package,false);}
        if let Some(component)=intent.value.component.as_ref(){
            let value=Utf16ComponentName::from_utf16(component.package_utf16()?,component.class_utf16()?);
            entry(output,"component",&value.flatten_to_short_utf16(),true);
        }
        if let Some(bounds)=intent.source_bounds.as_ref(){
            let value=format!("{} {} {} {}",bounds.left,bounds.top,bounds.right,bounds.bottom).to_utf16_vec();
            entry(output,"sourceBounds",&value,false);
        }
        if intent.extras.is_some(){
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Intent.toUri original Bundle keySet/value formatting is not paired")));
        }
        Ok(())
    }
