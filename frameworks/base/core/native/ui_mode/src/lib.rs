// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework IUiModeManager transport shared by Policy and the Context-cached manager.
//! UiModeManagerService remains the sole authority for projection holders and listeners.

mod projection;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
pub use projection::{NativeUiModeManager, ProjectionStateListener, ProjectionListenerObject,
    UiModeManagerError, ContrastCallback, ProjectionCallback,
    contrast_callback_from_binder, projection_callback_from_binder};

use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{declare_binder_interface, BinderFeatures, FromIBinder, Interface, SpIBinder, Status, StatusCode};
use native_binder_death::proxy;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework_service_manager::BinderFailure;

const GET_CURRENT_MODE_TYPE: TransactionCode = FIRST_CALL_TRANSACTION + 4;
const ADD_CALLBACK: TransactionCode = FIRST_CALL_TRANSACTION;
const REQUEST_PROJECTION: TransactionCode = FIRST_CALL_TRANSACTION + 18;
const RELEASE_PROJECTION: TransactionCode = FIRST_CALL_TRANSACTION + 19;
const ADD_PROJECTION_LISTENER: TransactionCode = FIRST_CALL_TRANSACTION + 20;
const REMOVE_PROJECTION_LISTENER: TransactionCode = FIRST_CALL_TRANSACTION + 21;
const GET_ACTIVE_PROJECTION_TYPES: TransactionCode = FIRST_CALL_TRANSACTION + 23;
const GET_CONTRAST: TransactionCode = FIRST_CALL_TRANSACTION + 24;

/// Narrow original local/proxy IUiModeManager contract used by Policy's dock receiver.
pub trait UiModeManagerBinder: Interface {
    /// Retains the Framework manager's contrast callback for its calling user.
    fn add_callback(&self, callback: SpIBinder) -> binder::Result<()>;
    /// Returns the current UI mode type from the service's `mCurUiMode` under its monitor.
    fn get_current_mode_type(&self) -> binder::Result<i32>;
    /// Returns the original lazy Settings-backed contrast for the current user.
    fn get_contrast(&self) -> binder::Result<f32>;
    /// Registers one Binder listener, including the original conditional synchronous callback.
    fn add_projection_listener(&self, listener: SpIBinder, projection_type: i32) -> binder::Result<()>;
    /// Removes the Binder listener from each projection type.
    fn remove_projection_listener(&self, listener: SpIBinder) -> binder::Result<()>;
    /// Registers a projection holder whose Binder death releases its state.
    fn request_projection(&self, token: SpIBinder, projection_type: i32,
        calling_package: String) -> binder::Result<bool>;
    /// Releases a projection holder owned by the calling package.
    fn release_projection(&self, projection_type: i32, calling_package: String) -> binder::Result<bool>;
    /// Reads the live projection holder set after the original permission check.
    fn get_active_projection_types(&self) -> binder::Result<i32>;
}

declare_binder_interface! {
    UiModeManagerBinder["android.app.IUiModeManager"] {
        native: BnUiModeManagerBinder(on_transact),
        proxy: BpUiModeManagerBinder {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}

/// Publishes the original service-side IUiModeManager Binder while the caller retains its owner.
pub fn new_ui_mode_service_binder(service: impl UiModeManagerBinder + 'static) -> SpIBinder {
    BnUiModeManagerBinder::new_binder(service, BinderFeatures::default()).as_binder()
}

impl UiModeManagerBinder for Binder<BnUiModeManagerBinder> {
    fn add_callback(&self, callback: SpIBinder) -> binder::Result<()> {
        self.0.add_callback(callback)
    }
    fn get_current_mode_type(&self) -> binder::Result<i32> {
        self.0.get_current_mode_type()
    }
    fn get_contrast(&self) -> binder::Result<f32> { self.0.get_contrast() }
    fn add_projection_listener(&self, listener: SpIBinder, projection_type: i32) -> binder::Result<()> {
        self.0.add_projection_listener(listener, projection_type)
    }
    fn remove_projection_listener(&self, listener: SpIBinder) -> binder::Result<()> {
        self.0.remove_projection_listener(listener)
    }
    fn request_projection(&self, token: SpIBinder, projection_type: i32,
        calling_package: String) -> binder::Result<bool> {
        self.0.request_projection(token, projection_type, calling_package)
    }
    fn release_projection(&self, projection_type: i32, calling_package: String) -> binder::Result<bool> {
        self.0.release_projection(projection_type, calling_package)
    }
    fn get_active_projection_types(&self) -> binder::Result<i32> {
        self.0.get_active_projection_types()
    }
}

impl UiModeManagerBinder for BpUiModeManagerBinder {
    fn add_callback(&self, callback: SpIBinder) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, ADD_CALLBACK, 0, true,
            |mut data| data.write(&callback))?.parcel.expect("synchronous UI mode reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn get_current_mode_type(&self) -> binder::Result<i32> {
        let reply = proxy::transact(&self.binder, GET_CURRENT_MODE_TYPE, 0, true,
            |_| Ok(()))?.parcel.expect("synchronous UI mode reply");
        proxy::read_exception(reply.borrowed_ref())?;
        // Java Parcel.readInt returns zero if the remote reply is shorter than a primitive.
        Ok(reply.read::<i32>().unwrap_or(0))
    }
    fn get_contrast(&self) -> binder::Result<f32> {
        let reply = proxy::transact(&self.binder, GET_CONTRAST, 0, true,
            |_| Ok(()))?.parcel.expect("synchronous UI mode reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(reply.read::<f32>().unwrap_or(0.0))
    }
    fn add_projection_listener(&self, listener: SpIBinder, projection_type: i32) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, ADD_PROJECTION_LISTENER, 0, true,
            |mut data| { data.write(&listener)?; data.write(&projection_type) })?
            .parcel.expect("synchronous UI mode reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn remove_projection_listener(&self, listener: SpIBinder) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, REMOVE_PROJECTION_LISTENER, 0, true,
            |mut data| data.write(&listener))?.parcel.expect("synchronous UI mode reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn request_projection(&self, token: SpIBinder, projection_type: i32,
        calling_package: String) -> binder::Result<bool> {
        let reply = proxy::transact(&self.binder, REQUEST_PROJECTION, 0, true,
            |mut data| { data.write(&token)?; data.write(&projection_type)?;
                data.write(&calling_package) })?.parcel.expect("synchronous UI mode reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(reply.read::<bool>().unwrap_or(false))
    }
    fn release_projection(&self, projection_type: i32, calling_package: String) -> binder::Result<bool> {
        let reply = proxy::transact(&self.binder, RELEASE_PROJECTION, 0, true,
            |mut data| { data.write(&projection_type)?; data.write(&calling_package) })?
            .parcel.expect("synchronous UI mode reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(reply.read::<bool>().unwrap_or(false))
    }
    fn get_active_projection_types(&self) -> binder::Result<i32> {
        let reply = proxy::transact(&self.binder, GET_ACTIVE_PROJECTION_TYPES, 0, true,
            |_| Ok(()))?.parcel.expect("synchronous UI mode reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(reply.read::<i32>().unwrap_or(0))
    }
}

fn endpoint(code: TransactionCode) -> Endpoint {
    let method_name = match code {
        ADD_CALLBACK => "addCallback",
        GET_CURRENT_MODE_TYPE => "getCurrentModeType",
        GET_CONTRAST => "getContrast",
        ADD_PROJECTION_LISTENER => "addOnProjectionStateChangedListener",
        REMOVE_PROJECTION_LISTENER => "removeOnProjectionStateChangedListener",
        REQUEST_PROJECTION => "requestProjection",
        RELEASE_PROJECTION => "releaseProjection",
        GET_ACTIVE_PROJECTION_TYPES => "getActiveProjectionTypes",
        _ => unreachable!("unreached UI mode transaction"),
    };
    Endpoint { binder_class: "com.android.server.UiModeManagerService$13",
        method_name, transaction_code: code as i32,
        trace_name: Some("AIDL::java::IUiModeManager::onTransact::server") }
}

extern "C" fn before_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void)
    -> *mut std::ffi::c_void {
    if matches!(code, ADD_CALLBACK | GET_CURRENT_MODE_TYPE | GET_CONTRAST
        | ADD_PROJECTION_LISTENER | REMOVE_PROJECTION_LISTENER | REQUEST_PROJECTION
        | RELEASE_PROJECTION | GET_ACTIVE_PROJECTION_TYPES) {
        native_framework_binder_dispatch_client::preopen(endpoint(code), flags)
    } else { std::ptr::null_mut() }
}

fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}

fn on_transact(service: &dyn UiModeManagerBinder, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if !matches!(code, ADD_CALLBACK | GET_CURRENT_MODE_TYPE | GET_CONTRAST
        | ADD_PROJECTION_LISTENER | REMOVE_PROJECTION_LISTENER | REQUEST_PROJECTION
        | RELEASE_PROJECTION | GET_ACTIVE_PROJECTION_TYPES) {
        return Err(StatusCode::UNKNOWN_TRANSACTION);
    }
    let mut dispatch = Transaction::enter(endpoint(code))?;
    let result = (|| {
        let result = match code {
            ADD_CALLBACK => {
                let callback: SpIBinder = data.read()?;
                no_trailing(data)?;
                service.add_callback(callback).map(|_| None)
            }
            GET_CURRENT_MODE_TYPE => {
                no_trailing(data)?;
                service.get_current_mode_type().map(|value| Some(ReplyValue::Int(value)))
            }
            GET_CONTRAST => {
                no_trailing(data)?;
                service.get_contrast().map(|value| Some(ReplyValue::Float(value)))
            }
            ADD_PROJECTION_LISTENER => {
                let listener: SpIBinder = data.read()?;
                let projection_type: i32 = data.read()?;
                no_trailing(data)?;
                service.add_projection_listener(listener, projection_type).map(|_| None)
            }
            REMOVE_PROJECTION_LISTENER => {
                let listener: SpIBinder = data.read()?;
                no_trailing(data)?;
                service.remove_projection_listener(listener).map(|_| None)
            }
            REQUEST_PROJECTION => {
                let token: SpIBinder = data.read()?;
                let projection_type: i32 = data.read()?;
                let package: String = data.read()?;
                no_trailing(data)?;
                service.request_projection(token, projection_type, package)
                    .map(|value| Some(ReplyValue::Bool(value)))
            }
            RELEASE_PROJECTION => {
                let projection_type: i32 = data.read()?;
                let package: String = data.read()?;
                no_trailing(data)?;
                service.release_projection(projection_type, package)
                    .map(|value| Some(ReplyValue::Bool(value)))
            }
            GET_ACTIVE_PROJECTION_TYPES => {
                no_trailing(data)?;
                service.get_active_projection_types().map(|value| Some(ReplyValue::Int(value)))
            }
            _ => unreachable!("checked UI mode transaction"),
        };
        match result {
            Ok(value) => {
                reply.write(&Status::ok())?;
                match value {
                    Some(ReplyValue::Int(value)) => reply.write(&value),
                    Some(ReplyValue::Float(value)) => reply.write(&value),
                    Some(ReplyValue::Bool(value)) => reply.write(&value),
                    None => Ok(()),
                }
            }
            Err(error) => dispatch.recover_service_failure(&error, reply),
        }
    })();
    dispatch.finish(data, reply);
    result
}

enum ReplyValue { Int(i32), Float(f32), Bool(bool) }

fn no_trailing(data: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if data.get_data_position() == data.get_data_size() { Ok(()) }
    else { Err(StatusCode::BAD_VALUE) }
}

/// Preserves the live lookup, missing-service and method Binder failures separately.
#[derive(Debug)]
pub enum UiModeClientError {
    /// `ServiceManager.getService("uimode")` itself failed.
    ServiceManager(BinderFailure),
    /// The original `Stub.asInterface(null)` returns null; subsequent call would throw NPE.
    MissingService,
    /// Binder class association or method transaction failed.
    Binder(Status),
}

impl std::fmt::Display for UiModeClientError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ServiceManager(error) => write!(formatter, "UI mode lookup: {error}"),
            Self::MissingService => formatter.write_str("UI mode service is null"),
            Self::Binder(error) => write!(formatter, "UI mode call: {error}"),
        }
    }
}

impl std::error::Error for UiModeClientError {}

impl UiModeClientError {
    /// PhoneWindowManager's receiver catches only the method's RemoteException, not a missing
    /// service, a ServiceManager failure, or another Binder exception.
    pub fn is_remote_method_exception(&self) -> bool {
        matches!(self, Self::Binder(status) if
            native_binder_death::is_remote_aidl_exception_status(status))
    }
}

/// Performs Policy's callback-time ServiceManager.getService and typed local/proxy call.
pub fn get_current_mode_type_live() -> Result<i32, UiModeClientError> {
    let service = native_framework_service_manager::get_service("uimode")
        .map_err(UiModeClientError::ServiceManager)?
        .ok_or(UiModeClientError::MissingService)?;
    let service = <dyn UiModeManagerBinder>::try_from(service)
        .map_err(|error| UiModeClientError::Binder(Status::from(error)))?;
    service.get_current_mode_type().map_err(UiModeClientError::Binder)
}
