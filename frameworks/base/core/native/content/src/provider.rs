// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContentProvider's original superclass and reached Transport prefix. The APP owns
//! its onCreate/query body; Framework owns attachment, current-thread attribution and checks.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_trace_client, native_user_handle};
#[cfg(native_framework_libcore)]
use crate::native_integer;
#[cfg(not(native_framework_libcore))]
use native_integer_client as native_integer;
#[cfg(native_framework_libcore)]
use crate::native_appops_framework::permission_to_op_code;
#[cfg(not(native_framework_libcore))]
use native_appops_framework_client::permission_to_op_code;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_content_provider_abi as abi;

/// Original nullable ContentProvider.getContext; no resolver/PM/current Application lookup.
/// # Safety
/// owner is a live original superclass API reference; present/output are writable.
// API: M:android.content.ContentProvider#getContext()
#[no_mangle]
pub unsafe extern "C" fn native_content_provider_sdk_get_context(owner: *const c_void,
    present: *mut bool, output: *mut native_application_abi::Context) {
    match (*owner.cast::<ContentProvider>()).sdk_context() {
        Some(context) => { output.write(context); present.write(true); },
        None => present.write(false),
    }
}
/// Original nullable captured AppOpsManager; transfers one same-object lease.
/// # Safety
/// owner is a live superclass reference; output is writable when present is true.
// API: M:android.content.ContentProvider#getAppOpsManager()
#[no_mangle]
pub unsafe extern "C" fn native_content_provider_sdk_get_app_ops_manager(owner: *const c_void,
    present: *mut bool, output: *mut native_application_abi::Reference) {
    match (*owner.cast::<ContentProvider>()).app_ops_manager() {
        Some(manager) => { output.write(manager); present.write(true); },
        None => present.write(false),
    }
}
use crate::native_content_runtime::ContentAttribution;
use native_handler_runtime::CallbackFailure;
use std::{cell::RefCell, ffi::c_void, sync::{Arc, Mutex, Weak}};

/// Original attached Context operations, implemented by the existing ContextImpl.
pub trait ContextAccess: Send + Sync {
    /// Original attached mContext API view, with the same fields/cache/LoadedApk identity.
    fn sdk_context(&self) -> native_application_abi::Context;
    /// Original mTransport.mAppOpsManager assignment, after mContext has committed.
    fn attach_app_ops(&self) -> Result<(), CallbackFailure>;
    /// Original getAppOpsManager reads the already captured nullable manager.
    fn app_ops_manager(&self) -> Option<native_application_abi::Reference>;
    /// The manager is captured at attachInfo, not looked up on every read.
    fn check_package(&self, uid: i32, package: &str) -> Result<(), CallbackFailure>;
    /// Original same Context permission lookup, preserving the actual Binder Status.
    fn check_permission(&self, permission: &str, pid: i32, uid: i32) -> Result<i32, CallbackFailure>;
    /// Original PermissionChecker datasource entry using this Context's actual source
    /// and the complete caller chain, not a new source made from PID/UID fields.
    fn check_data_permission(&self, permission: &str, source: &ContentAttribution)
        -> Result<i32, CallbackFailure>;
    /// Original PermissionChecker explicit-op delivery entry. Unlike a permission
    /// datasource check, it uses the caller's SAME source without prepending Context.
    fn check_data_op(&self, op_name: Option<&str>, source: &ContentAttribution)
        -> Result<i32, CallbackFailure>;
    /// Original ContextImpl.checkUriPermission, including AMS identity/visibility checks.
    fn check_uri_permission(&self, uri: &native_uri_abi::UriReference,
        pid: i32, uid: i32, mode: i32) -> Result<i32, CallbackFailure>;
    /// logGetTypeData's fresh same-Context resolveContentProvider(GET_META_DATA).
    fn type_logging(&self, authority: Option<&[u16]>) -> Result<(), CallbackFailure>;
}
/// Original immutable ProviderInfo fields selected by PMS in this same installation.
#[derive(Clone)]
pub struct Info {
    /// Complete declared authorities, in original semicolon order.
    pub authorities: Vec<Vec<u16>>,
    /// Context's actual concrete user.
    pub user: i32,
    /// Original ProviderInfo.exported.
    pub exported: bool,
    /// Original singleUser flag.
    pub single_user: bool,
    /// Original nullable read permission.
    pub read_permission: Option<Vec<u16>>,
    /// Original nullable write permission.
    pub write_permission: Option<Vec<u16>>,
    /// Whether the actual ProviderInfo declares any path permissions.
    pub has_path_permissions: bool,
}
#[derive(Clone)]
struct Attachment { context: Arc<dyn ContextAccess>, info: Info, my_uid: i32 }
struct State { attached: Option<Attachment>, generation: u64, transport_logging: bool,
    no_perms: bool, read_op: i32, write_op: i32,
    read_permission: Option<Vec<u16>>, write_permission: Option<Vec<u16>> }
/// One original ContentProvider superclass, constructed before its APP subclass.
pub struct ContentProvider { state: Mutex<State> }
struct Calling { owner: Weak<ContentProvider>, generation: u64, source: Option<ContentAttribution> }
thread_local! { static CALLING: RefCell<Vec<Calling>> = RefCell::new(Vec::new()); }
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn boundary(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn security(message: &[u16]) -> CallbackFailure { native_throwable_sdk::security_message(Some(message)) }

/// Original ContentProvider.getUriWithoutUserId, retaining buildUpon's subclass behavior.
pub fn uri_without_user(reference: &native_uri_abi::UriReference)
    -> Result<native_uri_abi::UriReference, CallbackFailure> {
    let uri = unsafe { crate::native_uri::retain_reference(reference) };
    let authority = uri.authority()?;
    let authority = authority.as_ref().map(|authority| {
        let start = authority.iter().rposition(|unit| *unit == 64).map_or(0, |end| end + 1);
        &authority[start..]
    });
    Ok(crate::native_uri::sdk_reference(Arc::new(uri.with_authority(authority))))
}

/// Original getUserIdFromUri with its default and NFE-only USER_NULL/log branch.
pub fn user_id_from_uri(reference: &native_uri_abi::UriReference, default: i32)
    -> Result<i32, CallbackFailure> {
    let uri = unsafe { crate::native_uri::retain_reference(reference) };
    let authority = uri.authority()?;
    let Some(authority) = authority else { return Ok(default); };
    let Some(end) = authority.iter().rposition(|unit| *unit == 64) else { return Ok(default); };
    match native_integer::parse_int(Some(&authority[..end])) {
        Ok(user) => Ok(user),
        Err(error) if native_throwable_sdk::catch_membership(&error)
            == Some(native_throwable_sdk::CatchMembership::NumberFormat) => {
            let readout = native_throwable_sdk::borrowed_readout(&error).ok_or_else(|| error.clone())?;
            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                &"ContentProvider".to_utf16_vec(),
                &"Error parsing userId.".to_utf16_vec(), readout) }
                .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
            Ok(-10000)
        }
        Err(error) => Err(error),
    }
}

fn maybe_add_user_id(reference: &native_uri_abi::UriReference, user: i32)
    -> Result<native_uri_abi::UriReference, CallbackFailure> {
    let uri = unsafe { crate::native_uri::retain_reference(reference) };
    if user != -2 && uri.scheme() == Some(&[99, 111, 110, 116, 101, 110, 116][..])
        && uri.user_info()?.map_or(true, |info| info.is_empty()) {
        let mut authority: Vec<u16> = format!("{user}@").to_utf16_vec();
        authority.extend(uri.encoded_authority().unwrap_or_else(|| "null".to_utf16_vec()));
        return Ok(crate::native_uri::sdk_reference(Arc::new(uri.with_encoded_authority(Some(&authority)))));
    }
    Ok(reference.clone())
}
/// Original nullable static API, using the same Uri's buildUpon/authority owner.
/// # Safety
/// uri is null or borrowed live, and output receives one owned reference on success.
// API: M:android.content.ContentProvider#maybeAddUserId(android.net.Uri,int)
#[no_mangle]
pub unsafe extern "C" fn native_content_provider_maybe_add_user_id(
    uri: *const native_uri_abi::UriReference, user: i32,
    output: *mut native_uri_abi::UriReference, present: *mut bool) -> *mut std::ffi::c_void {
    present.write(false);
    let result = uri.as_ref().map(|uri| maybe_add_user_id(uri, user)).transpose();
    match result {
        Ok(Some(uri)) => { output.write(uri); present.write(true); std::ptr::null_mut() },
        Ok(None) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}
impl ContentProvider {
    /// Same mTransport field; no Context lookup, construction or null retry.
    pub fn app_ops_manager(&self) -> Option<native_application_abi::Reference> {
        let context = lock(&self.state).attached.as_ref().map(|attached| attached.context.clone());
        context.and_then(|context| context.app_ops_manager())
    }
    /// Original getContext returns the attached mContext, or null before attachment.
    pub fn sdk_context(&self) -> Option<native_application_abi::Context> {
        let context = lock(&self.state).attached.as_ref().map(|attached| attached.context.clone());
        context.map(|context| context.sdk_context())
    }
    /// Original superclass constructor used directly by same-Frame derived owners.
    pub fn new() -> Arc<Self> { Arc::new(Self { state: Mutex::new(State { attached: None,
        generation: 0, transport_logging: false, no_perms: false, read_op: -1, write_op: -1,
        read_permission: None, write_permission: None }) }) }
    /// Original superclass permission fields, including calls made before attachInfo.
    pub fn set_permission(&self, write: bool, permission: Option<Vec<u16>>) {
        let old = {
            let mut state = lock(&self.state);
            if write { std::mem::replace(&mut state.write_permission, permission) }
            else { std::mem::replace(&mut state.read_permission, permission) }
        };
        drop(old);
    }
    /// Original final setAppOps, used by the actual CalendarProvider constructor.
    /// The original read/write volatile stores are not an atomic pair.
    pub fn set_app_ops(&self, read: i32, write: i32) {
        let no_perms = lock(&self.state).no_perms;
        if !no_perms {
            lock(&self.state).read_op = read;
            lock(&self.state).write_op = write;
        }
    }
    /// Borrows this same superclass while its owning derived object remains retained.
    pub fn as_reference(self: &Arc<Self>) -> abi::Reference {
        abi::Reference { issuer: std::ptr::from_ref(&ISSUER).cast(), data: Arc::as_ptr(self).cast(), retain, release, calling_package }
    }
    /// Original attachInfo prefix. ThreadLocal replacement precedes the once-only
    /// mContext block, whose partial field commits are retained if onCreate later fails.
    pub fn attach_info(&self, context: Arc<dyn ContextAccess>, info: Info) -> Result<bool, CallbackFailure> {
        let user = info.user;
        self.attach_info_optional(context, user, Some(info))
    }
    /// Same original attachInfo with a nullable ProviderInfo, used by an actual nested
    /// Provider's public call; null does not reset its constructor permission fields.
    pub fn attach_info_optional(&self, context: Arc<dyn ContextAccess>, user: i32,
        info: Option<Info>) -> Result<bool, CallbackFailure> {
        {
            let mut state = lock(&self.state);
            state.generation = state.generation.wrapping_add(1);
            if state.attached.is_some() { return Ok(false); }
            // mContext commits before its AppOps getter. Java's other fields still
            // have their constructor defaults if that getter throws.
            state.attached = Some(Attachment { context: context.clone(), my_uid: 0,
                info: Info { user, authorities: Vec::new(), exported: false,
                    single_user: false, read_permission: None, write_permission: None,
                    has_path_permissions: false } });
        }
        context.attach_app_ops()?;
        let mut state = lock(&self.state);
        state.attached.as_mut().expect("same attached Context prefix").my_uid = native_process_uid::my_uid();
        if let Some(info) = info {
            state.read_permission = info.read_permission.clone();
            state.write_permission = info.write_permission.clone();
            state.attached.as_mut().unwrap().info = info;
        }
        Ok(true)
    }
    /// Original debuggable/loggable transport selection, after ProviderInfo field assignment.
    pub fn configure_logging(&self, actual_simple_name: &[u16]) -> Result<(), CallbackFailure> {
        if crate::native_build_time_owner::is_debuggable()? {
            // The virtual class metadata supplies its real simple name. Member classes
            // (the actual SliceProviderWrapper) are not derived by splitting arbitrary '$'.
            lock(&self.state).transport_logging = native_log_println::is_loggable(Some(actual_simple_name), 2);
        }
        Ok(())
    }
    /// Positive LoggingContentInterface is outside the selected non-verbose startup path.
    pub fn require_logging_paired(&self) -> Result<(), CallbackFailure> {
        if lock(&self.state).transport_logging {
            Err(boundary("ContentProvider enabled LoggingContentInterface is not paired"))
        } else { Ok(()) }
    }
    fn generation(&self) -> u64 { lock(&self.state).generation }
    /// Original setCallingAttributionSource/finally without Trace, used by the
    /// null-projection soft-denial query. The returned cursor is not closed here.
    pub fn with_call_no_trace<T, E>(self: &Arc<Self>, attribution: &ContentAttribution,
        body: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let original = self.set_calling(Some(attribution.clone()));
        let result = body();
        self.set_calling(original);
        result
    }
    fn set_calling(self: &Arc<Self>, source: Option<ContentAttribution>) -> Option<ContentAttribution> {
        let generation = self.generation();
        CALLING.with(|calling| {
            let mut calling = calling.borrow_mut();
            calling.retain(|entry| entry.owner.strong_count() != 0);
            if let Some(entry) = calling.iter_mut().find(|entry| Weak::ptr_eq(&entry.owner, &Arc::downgrade(self))) {
                if entry.generation != generation { entry.source = None; entry.generation = generation; }
                return std::mem::replace(&mut entry.source, source);
            }
            calling.push(Calling { owner: Arc::downgrade(self), generation, source });
            None
        })
        // Actual UserDictionaryProvider and DictionaryProvider inherit the empty
        // onCallingPackageChanged body. No APP virtual or Throwable is fabricated here.
    }
    fn calling(self: &Arc<Self>) -> Option<ContentAttribution> {
        let generation = self.generation();
        CALLING.with(|calling| calling.borrow().iter()
            .find(|entry| entry.generation == generation && Weak::ptr_eq(&entry.owner, &Arc::downgrade(self)))
            .and_then(|entry| entry.source.clone()))
    }
    /// Original getCallingPackage on this transport's verified calling attribution.
    pub fn calling_package(self: &Arc<Self>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let Some(source) = self.calling() else { return Ok(None); };
        let context = self.context()?;
        // Exactly getCallingAttributionSource's original read point. In particular,
        // the UserProvider's system/root/sameUid short-circuit does not do this check.
        context.check_package(native_binder_process::calling_uid() as i32, &source.calling_package)?;
        Ok(Some(source.calling_package.to_utf16_vec()))
    }
    /// Original Transport trace + setCallingAttributionSource/normal-or-error finally.
    /// Only this same Provider's current thread is changed; nested requests restore its old value.
    pub fn with_call<T, E>(self: &Arc<Self>, method: &str, authority: Option<&[u16]>,
        attribution: &ContentAttribution, body: impl FnOnce() -> Result<T, E>)
        -> Result<T, E> {
        const DATABASE: u64 = 1 << 20;
        if native_trace_client::is_tag_enabled(DATABASE) {
            let mut name: Vec<u16> = method.to_utf16_vec();
            name.extend(authority.unwrap_or(&[110, 117, 108, 108]));
            native_trace_client::trace_begin_utf16(DATABASE, Some(&name));
        }
        let result = self.with_call_no_trace(attribution, body);
        native_trace_client::trace_end(DATABASE);
        result
    }
    /// Original inner data-access check and Transport's non-duplicate AppOp check.
    /// Class metadata is evaluated only at the original hard-denial expression.
    pub fn enforce_access(&self, write: bool, attribution: &ContentAttribution,
        uri: &native_uri_abi::UriReference,
        provider_name: impl FnOnce() -> Result<Vec<u16>, CallbackFailure>)
        -> Result<i32, CallbackFailure> {
        let result = self.enforce_inner(write, attribution, uri, provider_name)?;
        if result != 0 { return Ok(result); }
        let (op, permission) = {
            let state = lock(&self.state);
            let op = if write { state.write_op } else { state.read_op };
            let permission = if write { state.write_permission.clone() } else { state.read_permission.clone() };
            (op, permission)
        };
        let permission = permission.as_deref().map(permission_text).transpose()?;
        if op != -1 && op != permission_to_op_code(
            permission.as_deref()).map_err(native_binder_death::failure::status_to_callback_failure)? {
            let name = crate::native_appops_framework_metadata::op_to_public_name(op)
                .map_err(|length| native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={length}; index={op}").to_utf16_vec())))?;
            // Keep the original explicit note even when inner granted a same-app access.
            // Equal permission/op pairs above skip it to avoid double attribution.
            return self.context()?.check_data_op(name, attribution);
        }
        Ok(0)
    }
    fn attachment(&self) -> Result<Attachment, CallbackFailure> {
        let state = lock(&self.state);
        let attached = state.attached.clone().map(|mut attached| {
            attached.info.read_permission = state.read_permission.clone();
            attached.info.write_permission = state.write_permission.clone();
            attached
        });
        attached.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn enforce_inner(&self, write: bool, source: &ContentAttribution,
        uri: &native_uri_abi::UriReference,
        provider_name: impl FnOnce() -> Result<Vec<u16>, CallbackFailure>)
        -> Result<i32, CallbackFailure> {
        let attached = self.attachment()?;
        let context = attached.context;
        let info = attached.info;
        let pid = native_binder_process::calling_pid();
        let uid = native_binder_process::calling_uid() as i32;
        let mut missing_permission: Option<String> = None;
        let mut strongest = 0;
        if native_user_handle::get_app_id(uid) == native_user_handle::get_app_id(attached.my_uid) {
            return Ok(0);
        }
        if info.exported {
            let calling_user = native_user_handle::get_user_id(uid);
            let user_ok = calling_user == info.user || info.single_user
                || context.check_permission("android.permission.INTERACT_ACROSS_USERS", pid, uid)? == 0
                || context.check_permission("android.permission.INTERACT_ACROSS_USERS_FULL", pid, uid)? == 0;
            if !user_ok && info.authorities.len() == 1 && info.authorities[0] == "media".to_utf16_vec() {
                return Err(boundary("ContentProvider media user redirection is not paired"));
            }
            if user_ok {
                let permission = if write { info.write_permission.as_ref() } else { info.read_permission.as_ref() };
                if let Some(permission) = permission {
                    let permission = permission_text(permission)?;
                    let result = self.check_data_permission(&permission, source)?;
                    if result == 0 { return Ok(0); }
                    missing_permission = Some(permission);
                    strongest = strongest.max(result);
                }
                if info.has_path_permissions {
                    return Err(boundary("ContentProvider positive path-permission array is not paired"));
                }
                if permission.is_none() { return Ok(0); }
            }
        }
        let grant_uri = if !write && info.single_user
            && native_user_handle::get_user_id(attached.my_uid) != native_user_handle::get_user_id(uid) {
            maybe_add_user_id(uri, native_user_handle::get_user_id(uid))?
        } else { uri.clone() };
        if context.check_uri_permission(&grant_uri, pid, uid, if write { 2 } else { 1 })? == 0 {
            return Ok(0);
        }
        if strongest == 1 { return Ok(1); }
        let suffix = if !write && info.read_permission.as_deref()
            == Some(&"android.permission.MANAGE_DOCUMENTS".to_utf16_vec()[..]) {
            " requires that you obtain access using ACTION_OPEN_DOCUMENT or related APIs".to_owned()
        } else if info.exported {
            format!(" requires {}, or grantUriPermission()", missing_permission.as_deref().unwrap_or("null"))
        } else {
            " requires the provider be exported, or grantUriPermission()".to_owned()
        };
        let mut message: Vec<u16> = if write { "Permission Denial: writing " } else { "Permission Denial: reading " }
            .to_utf16_vec();
        message.extend(provider_name()?);
        message.extend(" uri ".encode_utf16());
        let uri = unsafe { crate::native_uri::retain_reference(uri) };
        message.extend(uri.spelling());
        message.extend(format!(" from pid={pid}, uid={uid}{suffix}").encode_utf16());
        Err(security(&message))
    }
    /// The same attached Context used by Framework subclasses of ContentProvider.
    pub fn context(&self) -> Result<Arc<dyn ContextAccess>, CallbackFailure> {
        let context = lock(&self.state).attached.as_ref().map(|value| value.context.clone());
        context.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn check_data_permission(&self, permission: &str, source: &ContentAttribution)
        -> Result<i32, CallbackFailure> {
        if native_binder_process::calling_pid() == unsafe { libc::getpid() } { return Ok(0); }
        self.context()?.check_data_permission(permission, source)
    }
    /// Original private checkPermission first bypasses same-process callers.
    pub fn any_type_permission(&self, source: &ContentAttribution) -> Result<bool, CallbackFailure> {
        self.check_data_permission("android.permission.GET_ANY_PROVIDER_TYPE", source).map(|result| result == 0)
    }
    /// Only an original SecurityException is translated to hard denial.
    pub fn may_get_type(&self, source: &ContentAttribution, uri: &native_uri_abi::UriReference,
        provider_name: impl FnOnce() -> Result<Vec<u16>, CallbackFailure>) -> Result<bool, CallbackFailure> {
        if native_user_handle::get_app_id(native_binder_process::calling_uid() as i32) == 1000
            || self.any_type_permission(source)? { return Ok(true); }
        match self.enforce_access(false, source, uri, provider_name) {
            Ok(result) => Ok(result == 0),
            Err(error) if native_throwable_sdk::catch_membership(&error)
                == Some(native_throwable_sdk::CatchMembership::Security) => Ok(false),
            Err(error) => Err(error),
        }
    }
    /// Original clearCallingIdentity clears Binder first, then this Provider's thread-local
    /// attribution. finally restores Binder before restoring the saved attribution field.
    pub fn cleared_call<T, E>(self: &Arc<Self>, body: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let token = native_binder_process::clear_calling_identity();
        let source = self.set_calling(None);
        let result = body();
        native_binder_process::restore_calling_identity(token);
        self.set_calling(source);
        result
    }
    /// Original non-null MIME logging hook. No installation snapshot substitutes its fresh PM call.
    pub fn type_logging(&self, authority: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.context()?.type_logging(authority)
    }
    /// Original validateIncomingUri, followed by maybeGetUriWithoutUserId. Uses the
    /// actual Uri owner's buildUpon fields, not StringUri reparsing.
    pub fn incoming_uri(&self, reference: &native_uri_abi::UriReference)
        -> Result<native_uri_abi::UriReference, CallbackFailure> {
        let uri = unsafe { crate::native_uri::retain_reference(reference) };
        let authority = uri.authority()?;
        let attached = self.attachment()?;
        let (user, single_user, authorities) =
            (attached.info.user, attached.info.single_user, attached.info.authorities);
        let end = authority.as_ref().and_then(|authority| authority.iter().rposition(|unit| *unit == 64));
        if !single_user {
            let requested = if let Some(end) = end {
                match native_integer::parse_int(Some(&authority.as_ref().unwrap()[..end])) {
                    Ok(user) => user,
                    Err(error) if native_throwable_sdk::catch_membership(&error)
                        == Some(native_throwable_sdk::CatchMembership::NumberFormat) => {
                        let readout = native_throwable_sdk::borrowed_readout(&error).ok_or_else(|| error.clone())?;
                        unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                            &"ContentProvider".to_utf16_vec(),
                            &"Error parsing userId.".to_utf16_vec(), readout) }
                            .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                        -10000
                    },
                    Err(error) => return Err(error),
                }
            } else { -2 };
            // Only media can redirect users; neither actual admitted authority is media.
            if requested != -2 && requested != user {
                return Err(security(&format!("trying to query a ContentProvider in user {user} with a uri belonging to user {requested}")
                    .to_utf16_vec()));
            }
        }
        let without_user = authority.as_ref().map(|authority| &authority[end.map_or(0, |end| end + 1)..]);
        Self::check_authority(authority.as_deref(), without_user, &authorities)?;
        // validateIncomingUri returns the original object without normalization.
        // The ordinary (non-singleUser) tail still buildUpon/authority/builds a
        // new Uri exactly as getUriWithoutUserId does, even without an '@'.
        let mut result = uri.clone();
        if let Some(path) = uri.encoded_path().filter(|path| path.windows(2).any(|window| window == [47, 47])) {
            let mut normalized = Vec::new();
            for unit in path { if unit != 47 || normalized.last() != Some(&47) { normalized.push(unit); } }
            result = Arc::new(uri.with_encoded_path(Some(&normalized)));
            let mut message: Vec<u16> = "Normalized ".to_utf16_vec();
            message.extend(uri.spelling()); message.extend(" to ".encode_utf16()); message.extend(result.spelling());
            message.extend(" to avoid possible security issues".encode_utf16());
            native_log_println::println_buffer(crate::native_log_output::MAIN, 5,
                &"ContentProvider".to_utf16_vec(), &message);
        }
        if !single_user { result = Arc::new(result.with_authority(without_user)); }
        Ok(crate::native_uri::sdk_reference(result))
    }
    /// Original Transport.call validates authority after stripping only its user prefix.
    /// Unlike validateIncomingUri it does not impose URI user matching or normalize paths.
    pub fn validate_authority(&self, authority: &[u16]) -> Result<(), CallbackFailure> {
        let authorities = self.attachment()?.info.authorities;
        let start = authority.iter().rposition(|unit| *unit == 64).map_or(0, |index| index + 1);
        Self::check_authority(Some(authority), Some(&authority[start..]), &authorities)
    }
    fn check_authority(authority: Option<&[u16]>, without_user: Option<&[u16]>,
        authorities: &[Vec<u16>]) -> Result<(), CallbackFailure> {
        if !authorities.iter().any(|expected| Some(expected.as_slice()) == without_user) {
            let mut message: Vec<u16> = "The authority ".to_utf16_vec();
            message.extend(authority.unwrap_or(&[110, 117, 108, 108]));
            message.extend(" does not match the one of the contentProvider: ".encode_utf16());
            if authorities.len() == 1 { message.extend(&authorities[0]); }
            else {
                message.push(91);
                for (index, authority) in authorities.iter().enumerate() {
                    if index != 0 { message.extend(&[44, 32]); } message.extend(authority);
                }
                message.push(93);
            }
            return Err(security(&message));
        }
        Ok(())
    }
}

fn permission_text(permission: &[u16]) -> Result<String, CallbackFailure> {
    String::from_utf16(permission).map_err(|_| boundary(
        "ContentProvider permission containing unpaired UTF-16 is not paired with Context permission APIs"))
}

/// Original setReadPermission, retaining null and UTF-16 without validation or Context lookup.
/// # Safety
/// owner is this superclass; present text is readable for length units.
// API: M:android.content.ContentProvider#setReadPermission(String)
#[no_mangle]
pub unsafe extern "C" fn native_content_provider_sdk_set_read_permission(owner: *const c_void,
    text: *const u16, length: usize, present: bool) -> *mut c_void {
    set_permission_api(owner, false, text, length, present)
}
/// Original setWritePermission on the same superclass.
/// # Safety
/// owner is this superclass; present text is readable for length units.
// API: M:android.content.ContentProvider#setWritePermission(String)
#[no_mangle]
pub unsafe extern "C" fn native_content_provider_sdk_set_write_permission(owner: *const c_void,
    text: *const u16, length: usize, present: bool) -> *mut c_void {
    set_permission_api(owner, true, text, length, present)
}
unsafe fn set_permission_api(owner: *const c_void, write: bool,
    text: *const u16, length: usize, present: bool) -> *mut c_void {
    let mut units = Vec::new();
    if present {
        if units.try_reserve_exact(length).is_err() { return native_throwable_sdk::out_of_memory_failure().into_owned_handle(); }
        if length != 0 { units.extend_from_slice(std::slice::from_raw_parts(text, length)); }
    }
    (*owner.cast::<ContentProvider>()).set_permission(write, present.then_some(units));
    std::ptr::null_mut()
}
// API: C:android.content.ContentProvider#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::<ContentProvider>::increment_strong_count(data.cast()); }
// API: C:android.content.ContentProvider#<init>()
unsafe extern "C" fn release(data: *const c_void) { Arc::<ContentProvider>::decrement_strong_count(data.cast()); }
// API: M:android.content.ContentProvider#getCallingPackage()
unsafe extern "C" fn calling_package(data: *const c_void, output: *mut c_void, receive: abi::TextReceiver) -> *mut c_void {
    Arc::<ContentProvider>::increment_strong_count(data.cast());
    let owner = Arc::from_raw(data.cast::<ContentProvider>());
    match owner.calling_package() {
        Ok(value) => { receive(output, value.as_ref().map_or(std::ptr::null(), Vec::as_ptr),
            value.as_ref().map_or(0, Vec::len), value.is_some()); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
/// Original no-argument superclass constructor returning one shared-owner reference.
/// # Safety
/// Writable reference output remains live through the synchronous constructor call.
// API: C:android.content.ContentProvider#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_content_provider_sdk_new(output: *mut abi::Reference) -> *mut c_void {
    let owner = ContentProvider::new();
    *output = abi::Reference { issuer: std::ptr::from_ref(&ISSUER).cast(), data: Arc::into_raw(owner).cast(), retain, release, calling_package };
    std::ptr::null_mut()
}

/// Original final setAppOps on this constructor-issued ContentProvider allocation.
/// # Safety
/// owner is the live data pointer from this same provider's superclass reference.
// API: M:android.content.ContentProvider#setAppOps(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_content_provider_sdk_set_app_ops(owner: *const c_void,
    read: i32, write: i32) {
    (*owner.cast::<ContentProvider>()).set_app_ops(read, write);
}
/// Retains the original superclass issued by this constructor, never an APP private layout.
/// # Safety
/// Reference and its allocating code are retained by the component through this synchronous call.
pub unsafe fn retain_reference(reference: abi::Reference) -> Result<Arc<ContentProvider>, &'static str> {
    if reference.data.is_null() || !std::ptr::eq(reference.issuer, std::ptr::from_ref(&ISSUER).cast()) {
        return Err("ContentProvider constructor receipt does not identify the original superclass");
    }
    (reference.retain)(reference.data);
    Ok(Arc::from_raw(reference.data.cast()))
}

static ISSUER: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
