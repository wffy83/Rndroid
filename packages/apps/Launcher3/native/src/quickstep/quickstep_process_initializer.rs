// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original QuickstepProcessInitializer constructor and init body.
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;

pub fn construct()->Result<(),CallbackFailure>{
    // InteractionJankMonitorWrapper.cancel(-1), API34 >= S: its real singleton
    // construction AND request event still occur even when the result is false.
    native_interaction_jank_monitor_sdk::InteractionJankMonitor::get_instance()?.cancel(-1)?;
    Ok(())
}
pub fn initialize(application:&InwardApplicationContext)->Result<(),CallbackFailure>{
    let source=application.rooted()?;
    let context=native_context_sdk::Context::from_borrowed(source.as_abi());
    let manager=context.user_manager().map_err(native_context_sdk::Error::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if manager.is_managed_profile().map_err(native_context_sdk::Error::into_callback_failure)?{
        // This excluded managed-profile component disable is not reported as
        // a successful normal User0 initialization or silently treated false.
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Quickstep managed-profile setApplicationEnabledSetting branch is not lowered")));
    }
    crate::main_process_initializer::initialize_base(application)?;
    // ThreadedRenderer inherits this existing HardwareRenderer Android API.
    native_hardware_renderer_sdk::set_context_priority(0x3101);
    Ok(())
}
