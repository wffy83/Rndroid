// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher IOUtils' actual schema-file read and resource-copy call sites.
//! File/stream/buffer/copy authority stays in CoreOj/Framework; this APP only
//! preserves the original utility's evaluation and try-with-resources order.
use native_handler_runtime::CallbackFailure;

pub fn stream_failure(cause:native_file_path_client::Failure)->CallbackFailure {
    match cause.into_policy_uncaught() {
        Ok(cause)=>unsafe{CallbackFailure::from_uncaught(cause)},
        Err(cause)=>CallbackFailure::new(cause),
    }
}
pub fn to_byte_array_file(file:&native_file_path_client::FilePath)
    ->Result<Vec<u8>,CallbackFailure> {
    let input=native_file_input_stream_sdk::FileInputStream::new(file).map_err(stream_failure)?;
    let body=(|| {
        let output=native_byte_array_output_stream_client::ByteArrayOutputStream::new()?;
        require_current_copy()?;
        native_file_utils_sdk::copy_input_to_byte_array(&input,&output)?;
        output.to_byte_array()
    })();
    finish_resource(body, input.close().map_err(|failure| stream_failure(failure.into_failure())))
}
pub fn copy_asset_to_output(input:&native_system_resources_client::RawResourceStream,
    output:&native_file_output_stream_sdk::FileOutputStream)->Result<i64,CallbackFailure> {
    require_current_copy()?;
    native_file_utils_sdk::copy_asset_to_output(input,output)
}
fn require_current_copy()->Result<(),CallbackFailure>{
    if crate::utilities::Utilities::get()?.atleast_q {Ok(())}
    else {Err(CallbackFailure::new(UnpairedPreQCopy))}
}
/// The original lexical TWR merge, not a destructor which silently eats close.
/// Streams keep their own data across the explicit close boundary.
pub(crate) fn finish_resource<T>(primary:Result<T,CallbackFailure>,close:Result<(),CallbackFailure>)
    ->Result<T,CallbackFailure>{
    match (primary,close) {
        (Ok(value),Ok(()))=>Ok(value),
        (Err(cause),Ok(()))|(Ok(_),Err(cause))=>Err(cause),
        (Err(primary),Err(close))=>{
            if let (Some(readout),Some(cause))=(native_throwable_sdk::borrowed_readout(&primary),
                native_throwable_sdk::retained_cause(&close)) {
                unsafe{native_throwable_sdk::add_suppressed(readout,cause)}?;
                Err(primary)
            } else {
                // No class/readout is invented for a pre-existing unpaired
                // Native producer. Keep BOTH original captures, explicitly
                // opaque instead of claiming Java suppression succeeded.
                Err(CallbackFailure::new(UnpairedSuppression{primary,_close:close}))
            }
        },
    }
}
#[derive(Debug)]
struct UnpairedPreQCopy;
impl std::fmt::Display for UnpairedPreQCopy {
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("Unpaired: original pre-Q Launcher IOUtils stream-copy consumer")
    }
}
impl std::error::Error for UnpairedPreQCopy{}
#[derive(Debug)]
struct UnpairedSuppression{primary:CallbackFailure,_close:CallbackFailure}
impl std::fmt::Display for UnpairedSuppression {
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        write!(out,"Original TWR primary lacks paired Throwable suppression: {}",self.primary)
    }
}
impl std::error::Error for UnpairedSuppression {
    fn source(&self)->Option<&(dyn std::error::Error+'static)>{Some(&self.primary)}
}
