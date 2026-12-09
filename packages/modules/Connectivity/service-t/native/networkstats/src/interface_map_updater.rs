// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BpfInterfaceMapUpdater's original Context → Handler → INetd → BpfMap path.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_binder_death::proxy;
use native_bpf_map_client::BpfMap;
use native_charset_utils::Utf8EncodeError;
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher,
};
use native_framework::native_socket::OsError as InterfaceParamsError;
use native_net_interface_params::get_by_name_utf16;
use native_netd_client::{NetdCallError, NetdClient};
use std::{
    ffi::{c_void, CStr, CString},
    fmt,
    sync::Arc,
};

const TAG: &str = "BpfInterfaceMapUpdater";
const MAP_PATH: &str = "/sys/fs/bpf/netd_shared/map_netd_iface_index_name_map";
const LISTENER_CLASS: &str =
    "com.android.server.net.BpfInterfaceMapUpdater$InterfaceChangeObserver";

fn os_error_text(errno: i32) -> String {
    extern "C" {
        fn strerror(errno: i32) -> *const std::ffi::c_char;
    }
    unsafe {
        CStr::from_ptr(strerror(errno))
            .to_string_lossy()
            .into_owned()
    }
}

type Task = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;
struct TaskDispatch;
impl TypedEventDispatcher<Task> for TaskDispatch {
    fn dispatch(&self, task: Task) {
        if let Err(error) = task() {
            native_log_output::error(
                native_log_output::MAIN,
                TAG,
                &format!("Handler callback failed: {error}"),
            );
        }
    }
    fn try_dispatch(&self, task: Task) -> Result<(), CallbackFailure> {
        task()
    }
}

/// An ignored false post is the original Handler.post contract; other enqueue failures escape.
fn post(
    handler: &Handler,
    task: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static,
) -> Result<(), HandlerError> {
    let typed = handler.typed(Arc::new(TaskDispatch));
    match typed.send(Box::new(task), MessageOptions::default()) {
        Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Capture the original throwable at the actual throwing operation, including a producer
/// stack, before the Handler/Binder boundary transfers it to RuntimeInit.
fn local_failure(class: &'static str, message: Option<&str>, _runtime_exception: bool) -> CallbackFailure {
    match class {
        "java.lang.NullPointerException" => {
            let message = message.map(|message| message.to_utf16_vec());
            native_throwable_sdk::null_pointer_message(message.as_deref())
        },
        "java.lang.OutOfMemoryError" => native_throwable_sdk::out_of_memory_failure(),
        _ => CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Native interface updater exception constructor is not covered")),
    }
}
fn missing_map() -> CallbackFailure {
    // ART's implicit NPE message is VM-generated. The exception class, throw point and
    // stack are the Android contract here; do not invent a field-specific message.
    local_failure("java.lang.NullPointerException", None, true)
}

unsafe extern "C" fn release_interface_params_error(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<InterfaceParamsError>()));
}
unsafe extern "C" fn describe_interface_params_error(
    raw: *const c_void,
    output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize),
) {
    let text = (*raw.cast::<InterfaceParamsError>()).to_string();
    emit(output, text.as_ptr(), text.len());
}
unsafe extern "C" fn print_interface_params_error(
    raw: *const c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter,
) -> native_throwable_print_abi::CallResult {
    use native_throwable_print_abi::{CallResult, FormatCode};
    (*raw.cast::<InterfaceParamsError>())
        .with_readout(|view| match view.operations.print_stack {
            Some(print) => print(view.context, target),
            None => CallResult::FormatCode(FormatCode::UnsupportedReadout),
        })
        .unwrap_or(CallResult::FormatCode(FormatCode::UnsupportedReadout))
}

/// Preserve the InterfaceParams producer's original throwable/readout through Handler dispatch.
fn interface_params_failure(error: InterfaceParamsError) -> CallbackFailure {
    let Some(readout) = error.with_readout(|view| view) else {
        return CallbackFailure::new(error);
    };
    let thread_death = readout.operations.thread_death;
    let raw = Box::into_raw(Box::new(error)).cast();
    unsafe {
        CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload: raw,
                destroy: Some(release_interface_params_error),
                describe: Some(describe_interface_params_error),
            },
            thread_death,
            print_stack: Some(print_interface_params_error),
            readout,
        })
    }
}

unsafe extern "C" fn release_charset_error(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<Utf8EncodeError>()));
}
unsafe extern "C" fn describe_charset_error(
    raw: *const c_void,
    output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize),
) {
    let text = (*raw.cast::<Utf8EncodeError>()).to_string();
    emit(output, text.as_ptr(), text.len());
}
unsafe extern "C" fn print_charset_error(
    raw: *const c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter,
) -> native_throwable_print_abi::CallResult {
    let view = (*raw.cast::<Utf8EncodeError>()).exception_readout();
    view.operations.print_stack.unwrap()(view.context, target)
}

/// Carries CharsetUtils's actual OutOfMemoryError leaf through Handler dispatch.
fn charset_failure(error: Utf8EncodeError) -> CallbackFailure {
    let readout = error.exception_readout();
    let raw = Box::into_raw(Box::new(error)).cast();
    unsafe {
        CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload: raw,
                destroy: Some(release_charset_error),
                describe: Some(describe_charset_error),
            },
            thread_death: false,
            print_stack: Some(print_charset_error),
            readout,
        })
    }
}

/// Local listener construction failures stay outside generated INetd catch clauses;
/// shared-client failures retain their Binder Status and producer Throwable.
enum UpdaterNetdError {
    Shared(NetdCallError),
    Local(CallbackFailure),
}
impl UpdaterNetdError {
    fn remote(&self) -> bool {
        matches!(self, Self::Shared(error) if error.is_remote())
    }
    fn remote_or_service_specific(&self) -> bool {
        matches!(self, Self::Shared(error) if error.is_remote() || error.is_service_specific())
    }
    fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Shared(error) => match proxy::into_uncaught_exception(error.into_status()) {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(status) => CallbackFailure::new(status),
            },
            Self::Local(failure) => failure,
        }
    }
}
impl fmt::Display for UpdaterNetdError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Local(failure) => write!(out, "{failure}"),
            Self::Shared(error) => write!(out, "{error}"),
        }
    }
}

#[repr(C)]
struct ListenerCallbacks {
    owner: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    added: unsafe extern "C" fn(*const c_void, *const u8, usize) -> *mut c_void,
    report_failure: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
    class_name: *const u8,
    class_name_length: usize,
}
extern "C" {
    fn native_base_netd_listener_create(
        callbacks: ListenerCallbacks,
    ) -> *mut binder::unstable_api::AIBinder;
    fn native_framework_binder_dispatch_platform_report_exception(
        session: *mut c_void,
        original: *const c_void,
        remote_exception: bool,
    ) -> bool;
}

unsafe extern "C" fn retain(owner: *const c_void) {
    Arc::increment_strong_count(owner.cast::<InterfaceMapUpdater>());
}
unsafe extern "C" fn release(owner: *const c_void) {
    Arc::decrement_strong_count(owner.cast::<InterfaceMapUpdater>());
}
unsafe extern "C" fn added(owner: *const c_void, bytes: *const u8, length: usize) -> *mut c_void {
    // The registered Binder retains this owner. Each posted Runnable retains it again through
    // dispatch, including a queued event after a registration's local reference is gone.
    Arc::increment_strong_count(owner.cast::<InterfaceMapUpdater>());
    let updater = Arc::from_raw(owner.cast::<InterfaceMapUpdater>());
    let iface: Vec<u16> = String::from_utf8_lossy(std::slice::from_raw_parts(bytes, length))
        .to_utf16_vec();
    let handler = updater.handler.clone();
    match post(&handler, move || updater.add_interface_utf16(Some(&iface))) {
        Ok(()) => std::ptr::null_mut(),
        Err(HandlerError::CallbackFailed(error)) => error.into_owned_handle(),
        Err(error) => CallbackFailure::new(error).into_owned_handle(),
    }
}
unsafe extern "C" fn report_failure(session: *mut c_void, handle: *mut c_void) -> bool {
    let failure = CallbackFailure::from_owned_handle(handle);
    let description = failure.to_string();
    let status = native_binder_failure_sdk::callback_failure_to_status(failure);
    let original = status
        .local_exception()
        .map_or(std::ptr::null(), |exception| {
            exception as *const _ as *const c_void
        });
    let caught =
        native_framework_binder_dispatch_platform_report_exception(session, original, false);
    if !caught {
        native_log_output::error(
            native_log_output::MAIN,
            TAG,
            &format!("InterfaceChangeObserver uncaught or unclassified failure: {description}"),
        );
    }
    caught
}

/// The original updater retains its nullable map, nullable Context-fetched INetd and same
/// Handler. Netd retains the inner listener, which in turn retains this outer object.
pub struct InterfaceMapUpdater {
    map: Option<BpfMap>,
    netd: Option<NetdClient>,
    handler: Handler,
}
impl InterfaceMapUpdater {
    /// Constructor order: BpfMap.open (caught ErrnoException) → Context NETD_SERVICE → Handler.
    pub fn new(
        context: &NativeApplicationContext,
        handler: Handler,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let map = match BpfMap::open(MAP_PATH, 0, 4, 16) {
            Ok(map) => Some(map),
            Err(error) => {
                native_log_output::error(
                    native_log_output::MAIN,
                    TAG,
                    &format!("Cannot create interface map: {}", error.into_exception()),
                );
                None
            }
        };
        let netd = context
            .netd_service().map_err(native_context_sdk::Error::into_callback_failure)?
            .map(NetdClient::from_binder)
            .transpose()
            .map_err(|error| UpdaterNetdError::Shared(error).into_callback_failure())?;
        Ok(Arc::new(Self { map, netd, handler }))
    }

    /// Original start only posts. Its Runnable checks the nullable map, registers first,
    /// enumerates next even if registration throws RemoteException, then updates in list order.
    pub fn start(self: &Arc<Self>) -> Result<(), HandlerError> {
        let updater = Arc::clone(self);
        post(&self.handler, move || updater.start_on_handler())
    }

    fn start_on_handler(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.map.is_none() {
            native_log_wtf::wtf_message(native_log_wtf::MAIN, TAG, "Fail to start: Null bpf map")
                .map_err(CallbackFailure::new)?;
            return Ok(());
        }
        if let Err(error) = self.register_listener() {
            if error.remote() {
                native_log_wtf::wtf_message(
                    native_log_wtf::MAIN,
                    TAG,
                    &format!("Unable to register netd UnsolicitedEventListener, {error}"),
                )
                .map_err(CallbackFailure::new)?;
            } else {
                return Err(error.into_callback_failure());
            }
        }
        let ifaces = match self.interface_get_list() {
            Ok(ifaces) => ifaces,
            Err(error) if error.remote_or_service_specific() => {
                native_log_wtf::wtf_message(
                    native_log_wtf::MAIN,
                    TAG,
                    &format!("Unable to query interface names by netd, {error}"),
                )
                .map_err(CallbackFailure::new)?;
                return Ok(());
            }
            Err(error) => return Err(error.into_callback_failure()),
        };
        let ifaces =
            ifaces.ok_or_else(|| local_failure("java.lang.NullPointerException", None, true))?;
        for iface in ifaces {
            self.add_interface_utf16(iface.as_deref())?;
        }
        Ok(())
    }

    fn register_listener(self: &Arc<Self>) -> Result<(), UpdaterNetdError> {
        let callbacks = ListenerCallbacks {
            owner: Arc::as_ptr(self).cast(),
            retain,
            release,
            added,
            report_failure,
            class_name: LISTENER_CLASS.as_ptr(),
            class_name_length: LISTENER_CLASS.len(),
        };
        let listener = unsafe {
            binder::unstable_api::new_spibinder(native_base_netd_listener_create(callbacks))
        }
        .ok_or_else(|| {
            UpdaterNetdError::Local(local_failure("java.lang.OutOfMemoryError", None, false))
        })?;
        let netd = self.netd.as_ref().ok_or_else(|| {
            UpdaterNetdError::Local(local_failure("java.lang.NullPointerException", None, true))
        })?;
        netd.register_unsolicited_event_listener(&listener)
            .map_err(UpdaterNetdError::Shared)
    }

    fn interface_get_list(&self) -> Result<Option<Vec<Option<Vec<u16>>>>, UpdaterNetdError> {
        let netd = self.netd.as_ref().ok_or_else(|| {
            UpdaterNetdError::Local(local_failure("java.lang.NullPointerException", None, true))
        })?;
        netd.interface_get_list().map_err(UpdaterNetdError::Shared)
    }

    fn add_interface_utf16(&self, iface_name: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let label = iface_name
            .map(String::from_utf16_lossy)
            .unwrap_or_else(|| "null".to_owned());
        let iface = match get_by_name_utf16(iface_name).map_err(interface_params_failure)? {
            Some(iface) => iface,
            None => {
                native_log_output::error(
                    native_log_output::MAIN,
                    TAG,
                    &format!("Unable to get InterfaceParams for {label}"),
                );
                return Ok(());
            }
        };
        let map = self.map.as_ref().ok_or_else(missing_map)?;
        let mut name = [0u8; 16];
        let bytes = native_charset_utils::to_utf8_bytes(
            iface_name
                .ok_or_else(|| local_failure("java.lang.NullPointerException", None, true))?,
        )
        .map_err(charset_failure)?;
        let copied = bytes.len().min(name.len());
        name[..copied].copy_from_slice(&bytes[..copied]);
        if let Err(error) = map.update_entry(&iface.index.to_ne_bytes(), &name) {
            native_log_output::error(
                native_log_output::MAIN,
                TAG,
                &format!(
                    "Unable to update entry for {label}, {}",
                    error.into_exception()
                ),
            );
        }
        Ok(())
    }

    /// Original lookup catches only ErrnoException; a null map still fails at dereference.
    pub fn get_if_name_by_index(&self, index: i32) -> Result<Option<String>, CallbackFailure> {
        let map = self.map.as_ref().ok_or_else(missing_map)?;
        match map.get_raw_value(&index.to_ne_bytes()) {
            Ok(Some(value)) => {
                let length = value
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap_or(value.len());
                Ok(Some(String::from_utf8_lossy(&value[..length]).into_owned()))
            }
            Ok(None) => {
                native_log_output::error(
                    native_log_output::MAIN,
                    TAG,
                    &format!("No if name entry for index {index}"),
                );
                Ok(None)
            }
            Err(error) => {
                native_log_output::error(
                    native_log_output::MAIN,
                    TAG,
                    &format!(
                        "Failed to get entry for index {index}: {}",
                        error.into_exception()
                    ),
                );
                Ok(None)
            }
        }
    }

    /// Emits the service's BpfDump lines in order. `indent` is the level added inside this
    /// method, after the service's own PrintWriter indent; a failed null-map dereference leaves
    /// the already-emitted status/header visible, as the original PrintWriter does.
    pub fn dump(&self, mut emit: impl FnMut(usize, &str)) -> Result<(), CallbackFailure> {
        emit(0, "BPF map status:");
        if self.map.is_some() {
            emit(1, "IfaceIndexNameMap: OK");
        } else {
            let path = CString::new(MAP_PATH).expect("static BPF path contains no NUL");
            extern "C" {
                fn access(path: *const std::ffi::c_char, mode: i32) -> i32;
            }
            let present = unsafe { access(path.as_ptr(), 4) == 0 };
            if present {
                emit(
                    1,
                    &format!("IfaceIndexNameMap: NULL(map is pinned to {MAP_PATH})"),
                );
            } else {
                let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                emit(
                    1,
                    &format!(
                        "IfaceIndexNameMap: NULL(map is not pinned to {MAP_PATH}: {})",
                        os_error_text(errno)
                    ),
                );
            }
        }
        emit(0, "BPF map content:");
        emit(1, "IfaceIndexNameMap:");
        let map = self.map.as_ref().ok_or_else(missing_map)?;
        let result = map.for_each_raw(|key, value| {
            if let Some(value) = value {
                let index = i32::from_ne_bytes(key.try_into().expect("S32 map key width"));
                let length = value
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap_or(value.len());
                let name = String::from_utf8_lossy(&value[..length]);
                emit(1, &format!("  ifaceIndex={index} ifaceName={name}"));
            } else {
                emit(
                    1,
                    "Entry is deleted while dumping, iterating from first entry",
                );
            }
            Ok::<(), native_bpf_map_client::BpfMapError>(())
        });
        if let Err(error) = result {
            emit(
                1,
                &format!("Map dump end with error: {}", os_error_text(error.errno())),
            );
        }
        Ok(())
    }
}
