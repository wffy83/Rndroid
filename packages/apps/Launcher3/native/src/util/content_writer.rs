// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ContentWriter for the selected Loader row validation updates.
//! Values are the same ContentValues API object; commit uses the original
//! ModelDbController and captured where/args, never a second DB connection.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_content_values_client::ContentValues;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub struct CommitParams {
    pub controller:Arc<crate::model::model_db_controller::ModelDbController>,
    pub selection:Vec<u16>,
    pub arguments:Vec<Vec<u16>>,
}
pub struct ContentWriter {
    values:ContentValues,
    params:Option<CommitParams>,
}
impl ContentWriter {
    pub fn new(params:Option<CommitParams>)->Result<Self,CallbackFailure>{
        let values=ContentValues::new()?;
        Ok(Self{values,params})
    }
    pub fn put_integer(&self,key:&str,value:i32)->Result<&Self,CallbackFailure>{
        self.values.put_integer(Some(&key.to_utf16_vec()),Some(value))?;
        Ok(self)
    }
    pub fn put_intent(&self,key:&str,intent:Option<&native_intent_sdk::Intent>)->Result<&Self,CallbackFailure>{
        let value=intent.map(|intent|intent.to_uri(0)).transpose()?;
        self.values.put_string(Some(&key.to_utf16_vec()),value.as_deref())?;
        Ok(self)
    }
    pub fn commit(&self)->Result<i32,CallbackFailure>{
        match self.params.as_ref(){
            Some(params)=>params.controller.update(&crate::launcher_settings::TABLE.to_utf16_vec(),
                Some(&self.values),Some(&params.selection),&params.arguments.iter().map(|value|Some(value.as_slice())).collect::<Vec<_>>()),
            None=>Ok(0),
        }
    }
}
