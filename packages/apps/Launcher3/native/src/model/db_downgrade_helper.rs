// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DbDowngradeHelper selected parse/updateSchemaFile path. Version 32
//! still executes it on every DatabaseHelper.onOpen; no migration decision is
//! inferred from a preflight filename or hardcoded to the observed database.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::util::io_utils::{finish_resource,stream_failure};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;

pub struct DbDowngradeHelper {
    pub version:i32,
    statements:Vec<(i32, Vec<Vec<u16>>)>,
}
/// Preserve JSONException membership supplied by the original JSON producer;
/// the shared generic Exception readout must not guess its checked class from text.
pub struct ParseFailure { original:CallbackFailure, is_json:bool }
impl From<CallbackFailure> for ParseFailure {
    fn from(original:CallbackFailure)->Self{Self{original,is_json:false}}
}
impl ParseFailure {
    fn json(cause:native_json_sdk::Error)->Self {
        Self{original:cause.original,is_json:cause.is_json}
    }
    pub fn is_exception(&self)->bool{self.is_json||native_throwable_sdk::is_exception(&self.original)}
    pub fn into_original(self)->CallbackFailure{self.original}
}
impl DbDowngradeHelper {
    pub fn parse_file(file:&FilePath)->Result<Self,ParseFailure>{
        let bytes=crate::util::io_utils::to_byte_array_file(file)?;
        Self::parse_bytes(&bytes)
    }
    pub fn parse_bytes(bytes:&[u8])->Result<Self,ParseFailure>{
        let text=native_string_factory_sdk::from_bytes(Some(bytes))?;
        let object=native_json_sdk::Object::from_text(Some(&text)).map_err(ParseFailure::json)?;
        let version=object.get_int(Some(&"version".to_utf16_vec()))
            .map_err(ParseFailure::json)?;
        let mut helper = Self { version, statements: Vec::new() };
        helper.statements.try_reserve_exact(10)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let mut version=version.wrapping_sub(1);
        while version>0 {
            let key=format!("downgrade_to_{version}").to_utf16_vec();
            if object.has(Some(&key)) {
                let array=object.get_array(Some(&key)).map_err(ParseFailure::json)?;
                let count=array.length();
                let mut statements=Vec::new();
                statements.try_reserve_exact(count as usize)
                    .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
                for index in 0..count {
                    statements.push(array.get_string(index).map_err(ParseFailure::json)?);
                }
                helper.statements.try_reserve(1)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                helper.statements.push((version, statements));
            }
            version=version.wrapping_sub(1);
        }
        helper.statements.reverse();
        Ok(helper)
    }
    pub fn update_schema_file(context:&InwardApplicationContext,file:&FilePath,expected_version:i32)
        ->Result<(),CallbackFailure>{
        let application=context.rooted()?;
        let result=(|| {
            match Self::parse_file(file) {
                Ok(helper) if helper.version>=expected_version=>return Ok(()),
                Ok(_)=>{},
                Err(cause) if cause.is_exception()=>{},
                Err(cause)=>return Err(cause.into_original()),
            }
            // Original first TWR initializer truncates/creates this same File
            // BEFORE Resources/openRawResource is evaluated.
            let output=native_file_output_stream_sdk::FileOutputStream::new(file)
                .map_err(stream_failure)?;
            let body=(|| {
                let resources=Context::from(&application).context_resources()
                    .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let input=resources.open_raw_resource(crate::r::DOWNGRADE_SCHEMA)?;
                let body=crate::util::io_utils::copy_asset_to_output(&input,&output).map(|_|());
                // Reverse initializer order: input first, then output. Closing
                // either exactly once happens even when the copy threw.
                finish_resource(body,input.close())
            })();
            finish_resource(body,output.close().map_err(stream_failure))
        })();
        match result {
            Err(cause) if native_throwable_sdk::has_catch_membership(&cause,
                native_throwable_sdk::CatchMembership::IOException)=>{
                let Some(readout)=native_throwable_sdk::failure_throwable(&cause) else {
                    return Err(cause);
                };
                native_log_output::write_failure_throwable(native_log_output::MAIN,6,
                    &"DbDowngradeHelper".to_utf16_vec(),
                    &"Error writing schema file".to_utf16_vec(), &readout)
                    .map(|_|())
            },
            result=>result,
        }
    }
}
