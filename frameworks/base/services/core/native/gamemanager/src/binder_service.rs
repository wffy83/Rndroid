// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 android.app.IGameManagerService Stub, in original transaction order.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
use super::{api::{ModeInfo, PublicConfiguration}, runtime::{GameManagerRuntime, GameState}};
use binder::{Interface, SpIBinder, StatusCode, binder_impl::{Binder, BorrowedParcel,
    FIRST_CALL_TRANSACTION, InterfaceClass, Remotable, TransactionCode}};
use native_framework::{
    native_binder_death::proxy,
    native_binder_failure_sdk::{enforce_no_data_avail, recover_callback_failure, status_to_callback_failure},
    native_framework_binder_dispatch_client::{self as trace_dispatch, Endpoint, Transaction},
    native_handler_runtime::CallbackFailure,
    native_parcel_owner::value::{write_integer_value, write_typed_parcelable_value},
};
use std::{ffi::c_void, sync::{Arc, Once}};

const DESCRIPTOR: &str = "android.app.IGameManagerService";

impl GameManagerRuntime {
    /// Creates the original service Binder with this same GameManager owner.
    pub fn create_binder(self: &Arc<Self>) -> SpIBinder { Binder::new(ServiceBinder(self.clone())).as_binder() }
}

struct ServiceBinder(Arc<GameManagerRuntime>);

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0 => ("getGameMode", "AIDL::java::IGameManagerService::getGameMode::server"),
        1 => ("setGameMode", "AIDL::java::IGameManagerService::setGameMode::server"),
        2 => ("getAvailableGameModes", "AIDL::java::IGameManagerService::getAvailableGameModes::server"),
        3 => ("isAngleEnabled", "AIDL::java::IGameManagerService::isAngleEnabled::server"),
        4 => ("notifyGraphicsEnvironmentSetup", "AIDL::java::IGameManagerService::notifyGraphicsEnvironmentSetup::server"),
        5 => ("setGameState", "AIDL::java::IGameManagerService::setGameState::server"),
        6 => ("getGameModeInfo", "AIDL::java::IGameManagerService::getGameModeInfo::server"),
        7 => ("setGameServiceProvider", "AIDL::java::IGameManagerService::setGameServiceProvider::server"),
        8 => ("updateResolutionScalingFactor", "AIDL::java::IGameManagerService::updateResolutionScalingFactor::server"),
        9 => ("getResolutionScalingFactor", "AIDL::java::IGameManagerService::getResolutionScalingFactor::server"),
        10 => ("updateCustomGameModeConfiguration", "AIDL::java::IGameManagerService::updateCustomGameModeConfiguration::server"),
        11 => ("addGameModeListener", "AIDL::java::IGameManagerService::addGameModeListener::server"),
        12 => ("removeGameModeListener", "AIDL::java::IGameManagerService::removeGameModeListener::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.app.GameManagerService", method_name,
        transaction_code: code as i32, trace_name: Some(trace_name) })
}

// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void, flags: u32,
    _: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry| trace_dispatch::preopen(entry, flags))
}

impl Remotable for ServiceBinder {
    fn get_descriptor() -> &'static str { DESCRIPTOR }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            trace_dispatch::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("IGameManagerService Binder class") }
    }

    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut transaction = Transaction::enter(entry)?;
        let result = dispatch(&self.0, code - FIRST_CALL_TRANSACTION, data, reply);
        if let Err(original) = result {
            match unsafe { recover_callback_failure(transaction.platform_session(), original, reply) } {
                Ok(result) => result?,
                Err(original) => std::panic::panic_any(original),
            }
        }
        transaction.finish(data, reply);
        Ok(())
    }

    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        self.0.dump(file, args).map_err(|_| StatusCode::UNKNOWN_ERROR)
    }
}

fn package_arg(data: &BorrowedParcel<'_>) -> Result<String, CallbackFailure> {
    // Package lookup accepts scalar manifest names. An absent or malformed Parcel string
    // cannot match a Package key. Keep the actual nullable value for the provider operation.
    Ok(proxy::read_string16_original(data)?.and_then(|value| String::from_utf16(&value).ok()).unwrap_or_default())
}

fn dispatch(runtime: &GameManagerRuntime, method: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
    -> Result<(), CallbackFailure> {
    use proxy::{read_float, read_int, read_strong_binder, write_float, write_int, write_int_array};
    match method {
        0 | 2 | 3 | 4 | 6 => {
            let package = package_arg(data)?;
            let user = read_int(data);
            enforce_no_data_avail(data)?;
            match method {
                0 => {
                    let mode = runtime.game_mode(&package, user)?;
                    write_success(reply)?;
                    write_int(reply, mode).map_err(status_to_callback_failure)
                }
                2 => {
                    let modes = runtime.available_game_modes(&package, user)?;
                    write_success(reply)?;
                    write_int_array(reply, Some(&modes))
                }
                3 => {
                    let angle = runtime.is_angle_enabled(&package, user)?;
                    write_success(reply)?;
                    write_int(reply, i32::from(angle)).map_err(status_to_callback_failure)
                }
                4 => {
                    runtime.notify_graphics_environment_setup(&package, user)?;
                    write_success(reply)
                }
                6 => {
                    let info = runtime.game_mode_info(&package, user)?;
                    write_success(reply)?;
                    write_mode_info(reply, info.as_ref())
                }
                _ => unreachable!("selected AIDL transaction"),
            }
        }
        1 | 8 | 9 => {
            let package = package_arg(data)?;
            let mode = read_int(data);
            let scale = (method == 8).then(|| read_float(data));
            let user = read_int(data);
            enforce_no_data_avail(data)?;
            if method == 9 {
                let scale = runtime.resolution_scaling(&package, mode, user)?;
                write_success(reply)?;
                write_float(reply, scale).map_err(status_to_callback_failure)
            } else {
                if let Some(scale) = scale {
                    runtime.update_resolution_scaling(&package, mode, scale, user)?;
                } else {
                    runtime.set_game_mode(&package, mode, user)?;
                }
                write_success(reply)
            }
        }
        5 => {
            let package = package_arg(data)?;
            let state = (read_int(data) != 0).then(|| GameState { loading: read_int(data) != 0,
                mode: read_int(data), label: read_int(data), quality: read_int(data) });
            let user = read_int(data);
            enforce_no_data_avail(data)?;
            runtime.set_game_state(package, user, state)?;
            write_success(reply)
        }
        7 => {
            let package = proxy::read_string16_original(data)?;
            enforce_no_data_avail(data)?;
            runtime.set_game_service_provider(package.as_deref())?;
            write_success(reply)
        }
        10 => {
            let package = package_arg(data)?;
            let config = (read_int(data) != 0).then(|| PublicConfiguration { scaling: read_float(data), fps: read_int(data) });
            let user = read_int(data);
            enforce_no_data_avail(data)?;
            runtime.update_custom_configuration(&package, config, user)?;
            write_success(reply)
        }
        11 | 12 => {
            let listener = read_strong_binder(data);
            enforce_no_data_avail(data)?;
            // Both methods check the original permission before the nullable-interface edge.
            if method == 11 {
                runtime.add_mode_listener(listener)?;
            } else {
                runtime.remove_mode_listener(listener.as_ref())?;
            }
            write_success(reply)
        }
        _ => unreachable!("filtered original IGameManagerService transaction"),
    }
}

fn write_success(reply: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
    proxy::write_no_exception(reply).map_err(status_to_callback_failure)
}

fn write_mode_info(reply: &mut BorrowedParcel<'_>, info: Option<&ModeInfo>) -> Result<(), CallbackFailure> {
    fn int(reply: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
        proxy::write_int(reply, value).map_err(status_to_callback_failure)
    }
    let Some(info) = info else { return int(reply, 0); };
    int(reply, 1)?;
    int(reply, info.active)?;
    proxy::write_int_array(reply, Some(&info.available))?;
    proxy::write_int_array(reply, Some(&info.overridden))?;
    int(reply, i32::from(info.allow_downscale))?;
    int(reply, i32::from(info.allow_fps_override))?;
    int(reply, info.configurations.len() as i32)?;
    for (mode, configuration) in &info.configurations {
        write_integer_value(reply, Some(*mode))?;
        write_typed_parcelable_value(reply, Some(configuration), "android.app.GameModeConfiguration", |config, reply| {
            proxy::write_float(reply, config.scaling).map_err(status_to_callback_failure)?;
            int(reply, config.fps)
        })?;
    }
    Ok(())
}
