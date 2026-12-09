// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached API-34 IdmapDaemon operations. Uses the original FgThread Handler and idmap2d.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{IdmapRequest, OverlayIdmapAuthority, VerifiedIdmap};
use native_framework::native_handler_runtime::{CallbackToken, Handler, MessageOptions, ObjectToken};
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Receive = unsafe extern "C" fn(*mut c_void, *const c_char);
extern "C" {
    fn native_overlay_idmap_lookup(error: *mut c_char, capacity: usize) -> *mut c_void;
    fn native_overlay_idmap_release(raw: *mut c_void);
    fn native_overlay_idmap_verify(raw: *mut c_void, target: *const c_char, overlay: *const c_char,
        name: *const c_char, policies: i32, enforce: bool, user: i32, result: *mut bool,
        error: *mut c_char, capacity: usize) -> bool;
    fn native_overlay_idmap_create(raw: *mut c_void, target: *const c_char, overlay: *const c_char,
        name: *const c_char, policies: i32, enforce: bool, user: i32, receive: Receive,
        context: *mut c_void, error: *mut c_char, capacity: usize) -> bool;
    fn native_overlay_idmap_path(raw: *mut c_void, overlay: *const c_char, user: i32,
        receive: Receive, context: *mut c_void, error: *mut c_char, capacity: usize) -> bool;
    fn native_overlay_idmap_remove(raw: *mut c_void, overlay: *const c_char, user: i32,
        result: *mut bool, error: *mut c_char, capacity: usize) -> bool;
    fn native_overlay_idmap_delete_fabricated(raw: *mut c_void, path: *const c_char,
        result: *mut bool, error: *mut c_char, capacity: usize) -> bool;
    fn native_overlay_idmap_fabricated_paths(raw: *mut c_void, receive: Receive,
        context: *mut c_void, error: *mut c_char, capacity: usize) -> bool;
}
struct Service(NonNull<c_void>);
// The native holder retains a thread-safe libbinder proxy; all mutation stays in idmap2d.
unsafe impl Send for Service {}
unsafe impl Sync for Service {}
impl Drop for Service { fn drop(&mut self) { unsafe { native_overlay_idmap_release(self.0.as_ptr()) } } }

struct State { service: Option<Arc<Service>>, opened: usize }
struct Inner {
    state: Mutex<State>,
    foreground: Handler,
    token: ObjectToken,
    fabricated_query: Mutex<()>,
}
static INSTANCE: Mutex<Option<Arc<Inner>>> = Mutex::new(None);

/// The one SystemServer IdmapDaemon, shared by OverlayManager's reached operations.
#[derive(Clone)]
pub struct NativeIdmapDaemon { inner: Arc<Inner> }
impl NativeIdmapDaemon {
    /// Binds the singleton to the original FgThread Handler; does not start a daemon or thread.
    pub fn get_instance(foreground: Handler) -> Result<Self, String> {
        let mut slot = INSTANCE.lock().map_err(|_| "IdmapDaemon singleton lock poisoned")?;
        if let Some(inner) = slot.as_ref() {
            if !inner.foreground.is_same_handler(&foreground) {
                return Err("IdmapDaemon was supplied a different FgThread Handler".into());
            }
            return Ok(Self { inner: inner.clone() });
        }
        let inner = Arc::new(Inner { state: Mutex::new(State { service: None, opened: 0 }),
            foreground, token: ObjectToken::new(), fabricated_query: Mutex::new(()) });
        *slot = Some(inner.clone());
        Ok(Self { inner })
    }

    fn connect(&self) -> Result<Connection, String> {
        let mut state = self.inner.state.lock().map_err(|_| "IdmapDaemon lock poisoned")?;
        self.inner.foreground.remove_callbacks_and_messages(Some(self.inner.token))
            .map_err(|error| error.to_string())?;
        if state.service.is_none() {
            // SystemService.start failure returns a null Connection in the original owner.
            if let Err(error) = rustutils::system_properties::write("ctl.start", "idmap2d") {
                native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "OverlayManager",
                    &format!("Failed to enable idmap2 daemon: {error}"), None);
            } else {
                let start = Instant::now();
                loop {
                    let mut error = [0 as c_char; 512];
                    let raw = unsafe { native_overlay_idmap_lookup(error.as_mut_ptr(), error.len()) };
                    if let Some(raw) = NonNull::new(raw) {
                        state.service = Some(Arc::new(Service(raw)));
                        break;
                    }
                    if error[0] != 0 { return Err(error_text(&error)); }
                    std::thread::sleep(Duration::from_millis(5));
                    if start.elapsed() > Duration::from_millis(5_000) {
                        return Err("Failed to connect to 'idmap' in 5000 milliseconds".into());
                    }
                }
            }
        }
        state.opened += 1;
        Ok(Connection { inner: self.inner.clone(), service: state.service.clone() })
    }

    fn connect_for(&self, operation: &str) -> Result<Connection, String> {
        let connection = self.connect()?;
        if connection.service.is_none() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "OverlayManager",
                &format!("idmap2d service is not ready for {operation}"));
        }
        Ok(connection)
    }
}
struct Connection { inner: Arc<Inner>, service: Option<Arc<Service>> }
impl Drop for Connection {
    fn drop(&mut self) {
        let mut state = self.inner.state.lock().unwrap_or_else(|error| error.into_inner());
        state.opened -= 1;
        if state.opened != 0 { return; }
        let weak = Arc::downgrade(&self.inner);
        let timer = self.inner.foreground.typed(Arc::new(move |()| {
            if let Some(inner) = weak.upgrade() {
                let mut state = inner.state.lock().unwrap_or_else(|error| error.into_inner());
                if state.service.is_none() || state.opened != 0 { return; }
                if let Err(error) = rustutils::system_properties::write("ctl.stop", "idmap2d") {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "OverlayManager",
                        &format!("Failed to disable idmap2 daemon: {error}"));
                }
                state.service = None;
            }
        }));
        let _ = timer.send_delayed((), 10_000, MessageOptions {
            // postDelayed is a callback, not a what=0 Handler message. Keep callback matching
            // and shared Runtime dispatch precedence as well as mIdmapToken cancellation.
            object_token: Some(self.inner.token), callback_token: Some(CallbackToken::new()),
            ..MessageOptions::default()
        });
    }
}
fn error_text(error: &[c_char]) -> String {
    unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned()
}
fn cstring(value: &str) -> Result<CString, String> { CString::new(value).map_err(|error| error.to_string()) }
fn check(ok: bool, error: &[c_char]) -> Result<(), String> {
    if ok { Ok(()) } else { Err(error_text(error)) }
}
unsafe extern "C" fn receive_string(context: *mut c_void, value: *const c_char) {
    *context.cast::<Option<String>>() = if value.is_null() { None } else {
        Some(CStr::from_ptr(value).to_string_lossy().into_owned())
    };
}
unsafe extern "C" fn receive_path(context: *mut c_void, value: *const c_char) {
    (*context.cast::<Vec<String>>()).push(CStr::from_ptr(value).to_string_lossy().into_owned());
}
impl OverlayIdmapAuthority for NativeIdmapDaemon {
    fn verify_or_create(&self, request: &IdmapRequest) -> Result<Option<VerifiedIdmap>, String> {
        let target = cstring(&request.target_apk_path)?;
        let overlay = cstring(&request.overlay_path)?;
        let name = cstring(request.overlay_name.as_deref().unwrap_or(""))?;
        let user = i32::try_from(request.user_id).map_err(|error| error.to_string())?;
        let mut error = [0 as c_char; 512];
        let verified = {
            let connection = self.connect_for("verifyIdmap")?;
            let mut verified = false;
            if let Some(service) = connection.service.as_ref() {
                check(unsafe { native_overlay_idmap_verify(service.0.as_ptr(), target.as_ptr(),
                    overlay.as_ptr(), name.as_ptr(), request.fulfilled_policies,
                    request.enforce_overlayable, user, &mut verified, error.as_mut_ptr(), error.len()) }, &error)?;
            }
            verified
        };
        // Original IdmapManager returns immediately on verification success. A second path RPC
        // would turn an already verified idmap into a failure if the daemon died between calls.
        if verified { return Ok(Some(VerifiedIdmap { modified: false })); }
        let connection = self.connect_for("createIdmap")?;
        let Some(service) = connection.service.as_ref() else { return Ok(None); };
        let mut path: Option<String> = None;
        let context = (&mut path as *mut Option<String>).cast();
        let ok = unsafe {
            native_overlay_idmap_create(service.0.as_ptr(), target.as_ptr(), overlay.as_ptr(),
                name.as_ptr(), request.fulfilled_policies, request.enforce_overlayable, user,
                receive_string, context, error.as_mut_ptr(), error.len())
        };
        check(ok, &error)?;
        Ok(path.map(|_| VerifiedIdmap { modified: true }))
    }
    fn idmap_exists(&self, overlay_path: &str, user_id: u32) -> bool {
        let query = || -> Result<bool, String> {
            let overlay = cstring(overlay_path)?;
            let user = i32::try_from(user_id).map_err(|error| error.to_string())?;
            let connection = self.connect_for("idmapExists")?;
            let Some(service) = connection.service.as_ref() else { return Ok(false); };
            let mut path: Option<String> = None;
            let mut error = [0 as c_char; 512];
            check(unsafe { native_overlay_idmap_path(service.0.as_ptr(), overlay.as_ptr(), user,
                receive_string, (&mut path as *mut Option<String>).cast(),
                error.as_mut_ptr(), error.len()) }, &error)?;
            let path = path.ok_or_else(|| "getIdmapPath returned null".to_owned())?;
            let units: Vec<u16> = path.to_utf16_vec();
            // Same File/UnixFileSystem/BlockGuard owners as every other Java File consumer;
            // preserve the connection through the query, as in the original try-with-resources.
            native_file_path_client::FilePath::new(Some(&units))
                .map_err(|error| error.to_string())?.is_file().map_err(|error| error.to_string())
        };
        match query() {
            Ok(exists) => exists,
            Err(error) => {
                native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "OverlayManager",
                    &format!("failed to check if idmap exists for {overlay_path}: {error}"), None);
                false
            }
        }
    }
    fn remove(&self, path: &str, user_id: u32) -> Result<bool, String> {
        let path = cstring(path)?;
        let user = i32::try_from(user_id).map_err(|error| error.to_string())?;
        let connection = self.connect_for("removeIdmap")?;
        let Some(service) = connection.service.as_ref() else { return Ok(false); };
        let mut result = false;
        let mut error = [0 as c_char; 512];
        check(unsafe { native_overlay_idmap_remove(service.0.as_ptr(), path.as_ptr(), user,
            &mut result, error.as_mut_ptr(), error.len()) }, &error)?;
        Ok(result)
    }
    fn fabricated_overlay_paths(&self) -> Result<Vec<String>, String> {
        let _query = self.inner.fabricated_query.lock().map_err(|_| "Idmap iterator lock poisoned")?;
        let connection = self.connect_for("getFabricatedOverlayInfos")?;
        let Some(service) = connection.service.as_ref() else { return Ok(Vec::new()); };
        let mut paths = Vec::<String>::new();
        let mut error = [0 as c_char; 512];
        if !unsafe { native_overlay_idmap_fabricated_paths(service.0.as_ptr(), receive_path,
            (&mut paths as *mut Vec<String>).cast(), error.as_mut_ptr(), error.len()) } {
            // getFabricatedOverlayInfos returns the pages collected before a remote failure.
            native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "OverlayManager",
                &format!("failed to get all fabricated overlays: {}", error_text(&error)), None);
        }
        Ok(paths)
    }
    fn delete_fabricated_overlay(&self, path: &str) -> Result<bool, String> {
        let operation = || -> Result<bool, String> {
            let path = cstring(path)?;
            let connection = self.connect_for("deleteFabricatedOverlay")?;
            let Some(service) = connection.service.as_ref() else { return Ok(false); };
            let mut result = false;
            let mut error = [0 as c_char; 512];
            check(unsafe { native_overlay_idmap_delete_fabricated(service.0.as_ptr(), path.as_ptr(),
                &mut result, error.as_mut_ptr(), error.len()) }, &error)?;
            Ok(result)
        };
        Ok(operation().unwrap_or_else(|error| {
            native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "OverlayManager",
                &format!("failed to delete fabricated overlay '{path}': {error}"), None);
            false
        }))
    }
}
