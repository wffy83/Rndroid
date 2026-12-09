// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Utilities.getSystemProperty, without VM class/method lookup.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::utilities::Utilities;
use native_handler_runtime::CallbackFailure;
impl Utilities{
    pub fn get_system_property(key:&str,default:&str)->Result<String,CallbackFailure>{
        Self::get()?;
        match native_system_properties_read_sdk::get(key){
            Ok(value)=>Ok(if value.is_empty(){default.to_owned()}else{value}),
            Err(target)=>{
                // Original reflective Method.invoke wraps a target Throwable
                // in InvocationTargetException before Utilities' Exception
                // catch. Preserve that actual error boundary, not VM lookup.
                // An opaque Native capability failure remains unwrapped.
                let original=native_throwable_sdk::invocation_target_exception_cause(Some(&target));
                if !native_throwable_sdk::is_exception(&original){return Err(original);}
                native_log_output::debug_nullable(native_log_output::MAIN,
                    Some(&"Launcher.Utilities".to_utf16_vec()),
                    Some(&"Unable to read system properties".to_utf16_vec()))?;
                Ok(default.to_owned())
            },
        }
    }
}
