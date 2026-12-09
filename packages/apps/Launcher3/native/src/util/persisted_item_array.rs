// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PersistedItemArray path selection and openRead catch boundary.
//! Reader-positive parsing remains explicitly unpaired until an actual input
//! selects it; missing predictions must be a REAL AtomicFile FNF, never an
//! exists precheck or a fixed empty prediction list in the Launcher.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::model::data::item_info_ref::ItemInfoRef;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;

pub struct PersistedItemArray<T=ItemInfoRef> { file_name: Vec<u16>,_kind:std::marker::PhantomData<fn()->T> }
impl<T> PersistedItemArray<T> {
    pub fn new(name: &str) -> Self {
        let mut file_name = name.to_utf16_vec();
        file_name.extend(".xml".encode_utf16());
        Self { file_name,_kind:std::marker::PhantomData }
    }
    pub fn read(&self, context: &InwardApplicationContext,
        _factory: &mut dyn FnMut(i32, i32, native_intent_sdk::Intent)
            -> Result<Option<T>, CallbackFailure>,
        _user: &dyn Fn(i64) -> Result<Option<i32>,CallbackFailure>) -> Result<Vec<T>, CallbackFailure> {
        // The original new ArrayList precedes entering try-with-resources.
        let result = Vec::new();
        let application = context.rooted()?;
        let sdk = Context::from(&application);
        let base = sdk.file_stream_path(Some(&self.file_name))
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let file = native_atomic_file_sdk::AtomicFile::new(base)
            .map_err(native_atomic_file_sdk::into_callback_failure)?;
        let stream = match file.open_read() {
            Ok(stream) => stream,
            Err(original) if native_atomic_file_sdk::is_file_not_found(&original) => return Ok(result),
            Err(original) if native_atomic_file_sdk::is_io_error(&original) => {
                let original = native_atomic_file_sdk::into_callback_failure(original);
                self.log_read_error(&original)?;
                return Ok(Vec::new());
            },
            Err(original) => return Err(native_atomic_file_sdk::into_callback_failure(original)),
        };
        // Original positive order is Xml.newPullParser(), a real UTF8
        // InputStreamReader, beginDocument, then per-entry factory calls before
        // later reads/close. A whole-buffer IOUtils substitution would move
        // failures and side effects. No such substitution or fake parse occurs.
        let unavailable = CallbackFailure::new(UnpairedPredictionReader);
        let close = stream.close().map_err(native_file_input_stream_sdk::callback_failure);
        match close {
            Ok(()) => Err(unavailable),
            Err(close) => Err(CallbackFailure::new(UnpairedReaderClose { unavailable, close })),
        }
    }
    pub fn read_default_user(&self,context:&InwardApplicationContext,
        factory:&mut dyn FnMut(i32,i32,native_intent_sdk::Intent)->Result<Option<T>,CallbackFailure>)
        ->Result<Vec<T>,CallbackFailure>{
        let cache=crate::image::class_fields()?.user_cache(context)?;
        self.read(context,factory,&|serial|cache.user_for_serial_number(serial))
    }
    fn log_read_error(&self, original: &CallbackFailure) -> Result<(), CallbackFailure> {
        let readout = native_throwable_sdk::failure_throwable(original).ok_or_else(|| original.clone())?;
        let mut message = "Unable to read items in ".to_utf16_vec();
        message.extend_from_slice(&self.file_name);
        native_log_output::write_failure_throwable(native_log_output::MAIN,6,
            &"PersistedItemArray".to_utf16_vec(), &message, &readout)?;
        Ok(())
    }
}
#[derive(Debug)]
struct UnpairedPredictionReader;
impl std::fmt::Display for UnpairedPredictionReader {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Unpaired: positive PersistedItemArray InputStreamReader/XmlPullParser path")
    }
}
impl std::error::Error for UnpairedPredictionReader {}
#[derive(Debug)]
struct UnpairedReaderClose { unavailable: CallbackFailure, close: CallbackFailure }
impl std::fmt::Display for UnpairedReaderClose {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.unavailable.fmt(out) }
}
impl std::error::Error for UnpairedReaderClose {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.close) }
}
