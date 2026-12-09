// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original process initializer selected through this APP's Resources override.
//! Provider calls retain the attachment's same early Application issuer.
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;

pub fn initialize(application:&InwardApplicationContext)->Result<(),CallbackFailure>{
    let source=application.rooted()?;
    let context=native_context_sdk::Context::from_borrowed(source.as_abi());
    let resources=context.context_resources().map_err(|error|error.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let name=resources.text(crate::r::MAIN_PROCESS_INITIALIZER_CLASS)
        .map_err(|error|error.into_callback_failure())?;
    if name.is_empty(){initialize_base(application)}
    else if name.iter().copied().eq("com.android.quickstep.QuickstepProcessInitializer".encode_utf16()){
        crate::quickstep::quickstep_process_initializer::construct()?;
        crate::quickstep::quickstep_process_initializer::initialize(application)
    }else{
        // ResourceBasedOverride's other declared constructors are not guessed
        // to be a ClassNotFoundException and replaced with the default body.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "MainProcessInitializer selected declaring constructor is not lowered")))
    }
}
pub(crate) fn initialize_base(application:&InwardApplicationContext)->Result<(),CallbackFailure>{
    let source=application.rooted()?;
    let context=native_context_sdk::Context::from_borrowed(source.as_abi());
    let directory=context.files_directory().map_err(native_context_sdk::Error::into_callback_failure)?;
    crate::logging::file_log::FileLog::set_dir(application,directory)?;
    crate::graphics::icon_shape::IconShape::init(application)?;
    // Original BitmapCreationCheck.ENABLED is final false in this product;
    // startTracking and its callback setter are not an omitted runtime branch.
    Ok(())
}
