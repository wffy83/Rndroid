// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.content.pm.RegisteredServicesCache's per-instance state and persistence.
//! The two specializations retain their own parser, serializer and receiver identities. No
//! generic business implementation is instantiated in services.jar, and no user state is global.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use native_monitor_client::Monitor;
use crate::native_xml::{Element, Event, ResolvedReader, serializer::ResolvedSerializer};
use std::{any::Any, collections::HashMap, io, path::{Path, PathBuf}, sync::{Arc, Mutex}};

/// Ordered key components supplied by the original cache specialization.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct RegisteredServiceKey(
    /// The specialization's parsed and serialized key components.
    pub Vec<String>
);

/// An unchanged specialization-owned ServiceInfo lease; this base never interprets its value.
#[derive(Clone)]
pub struct RegisteredServiceInfo {
    /// The specialization's identity key for this service.
    pub key: RegisteredServiceKey,
    /// The service's resolved application UID.
    pub uid: i32,
    /// The same specialization-owned metadata object, retained without copying its state.
    pub info: Arc<dyn Any + Send + Sync>,
}

/// Original failures and explicit Native diagnostics from the shared cache path.
#[derive(Debug)]
pub enum CacheError {
    /// The original Throwable-bearing callback failure and its owned lease.
    Original(CallbackFailure),
    /// An I/O failure handled at the original persistence catch boundary.
    Io(io::Error),
    /// A Native diagnostic without an asserted Android Throwable identity.
    Diagnostic(String)
}
impl std::fmt::Display for CacheError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Original(error) => std::fmt::Display::fmt(error, out),
            Self::Io(error) => std::fmt::Display::fmt(error, out), Self::Diagnostic(text) => out.write_str(text) }
    }
}
impl std::error::Error for CacheError {}
impl CacheError {
    /// Returns the same original failure, or wraps the remaining Native error carrier.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::Original(error) => error, other => CallbackFailure::new(other) }
    }
    /// Preserves the serializer's I/O classification or transfers its original boxed failure.
    pub fn from_xml(error: Box<dyn std::error::Error + Send + Sync>) -> Self {
        if crate::native_xml::serializer::is_io_error(error.as_ref()) {
            if error.is::<io::Error>() { Self::Io(*error.downcast::<io::Error>().expect("checked I/O")) }
            else { Self::Io(io::Error::new(io::ErrorKind::Other, error)) }
        } else { Self::Original(CallbackFailure::from_boxed(error)) }
    }
    fn from_io(error: io::Error) -> Self {
        if error.kind() != io::ErrorKind::OutOfMemory && crate::native_atomic_file::is_io_error(&error) {
            Self::Io(error)
        } else {
            Self::Original(match crate::native_atomic_file::into_policy_uncaught(error) {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(error) => CallbackFailure::new(error),
            })
        }
    }
    fn caught_exception(&self) -> bool {
        match self {
            Self::Io(_) | Self::Diagnostic(_) => true,
            Self::Original(failure) => failure.uncaught().map_or(false, |lease| {
                let caught = !lease.thread_death && !lease.readout.operations.java_error;
                // Only a producer that actually supplies an Android Throwable can enter the
                // original catch(Exception); a Native failure is not guessed to be Exception.
                let caught = caught && !lease.readout.context.is_null();
                unsafe { lease.error.destroy.expect("exception lease")(lease.error.payload); }
                caught
            }),
        }
    }
}

/// Live reads on the original Context/UserManager/PackageManager. Implementations must not
/// re-enter a specialization or replace an unavailable authority with empty users/system=false.
pub trait RegisteredServicesEnvironment: Send + Sync {
    /// Queries whether the supplied user exists at the original cache read point.
    fn user_exists(&self, user: i32) -> Result<bool, CacheError>;
    /// Queries the original UserManager's live user IDs for persistence migration.
    fn alive_user_ids(&self) -> Result<Vec<i32>, CacheError>;
    /// Checks the candidate UID's original system-image status during service selection.
    fn in_system_image(&self, uid: i32) -> Result<bool, CacheError>;
}
/// The original specialization's persistent-key parser and serializer.
pub trait RegisteredServicesKeyCodec: Send + Sync {
    /// Parses a service key, retaining the specialization's null and error results.
    fn parse_key(&self, element: &Element) -> Result<Option<RegisteredServiceKey>, CacheError>;
    /// Writes the specialization's key attributes to the same persistence serializer.
    fn write_key(&self, key: &RegisteredServiceKey, xml: &mut ResolvedSerializer<'_>) -> Result<(), CacheError>;
}
/// The specialization listener invoked through its retained original Handler.
pub trait RegisteredServicesListener: Send + Sync {
    /// Delivers the captured candidate object, or no candidate for a removed service.
    fn on_service_changed(&self, key: RegisteredServiceKey, user: i32, removed: bool,
        info: Option<RegisteredServiceInfo>) -> Result<(), CallbackFailure>;
}
/// Original synchronous specialization override, invoked under mServicesLock before persistence.
pub trait RegisteredServicesCacheHooks: Send + Sync {
    /// Applies the specialization's change hook under the cache monitor before writing XML.
    fn on_services_changed_locked(&self, user: i32) -> Result<(), CacheError>;
}

struct UserServices {
    persistent: HashMap<RegisteredServiceKey, i32>,
    services: Option<HashMap<RegisteredServiceKey, RegisteredServiceInfo>>,
    persistent_file_did_not_exist: bool,
    bind_instant_service_allowed: bool,
}
impl Default for UserServices {
    fn default() -> Self { Self { persistent: HashMap::new(), services: None,
        persistent_file_did_not_exist: true, bind_instant_service_allowed: false } }
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn warning_exception(message: &str, error: &CacheError) -> Result<(), CacheError> {
    // These are Log.w, not Slog.w: both the buffer and the Throwable overload matter.
    let tag: Vec<u16> = "PackageManager".to_utf16_vec();
    let text: Vec<u16> = message.to_utf16_vec();
    let print = |readout| unsafe {
        crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5, &tag, &text, readout)
            .map(|_| ()).map_err(|failure| CacheError::Original(CallbackFailure::new(
                crate::native_log_wtf::LogPrintFailure::from(failure))))
    };
    match error {
        CacheError::Original(failure) => {
            if let Some(lease) = failure.uncaught() {
                let result = if lease.readout.context.is_null() { None }
                    else { Some(print(lease.readout)) };
                unsafe { lease.error.destroy.expect("original log cause lease")(lease.error.payload); }
                if let Some(result) = result { return result; }
            }
        }
        CacheError::Io(failure) => {
            if let Some(readout) = crate::native_atomic_file::exception_readout(failure) {
                return print(readout);
            }
        }
        CacheError::Diagnostic(_) => {},
    }
    // A transport/parser that supplies no Throwable is still an explicit Native diagnostic;
    // a formatted message is not claimed to replace the original exception's stack/readout.
    crate::native_log_output::warning_record(crate::native_log_output::MAIN, "PackageManager",
        &format!("{message}: {error}"));
    Ok(())
}

/// One original cache instance, with its own user maps, monitor and persistent files.
pub struct RegisteredServicesCache {
    interface_name: &'static str,
    data_root: PathBuf,
    environment: Arc<dyn RegisteredServicesEnvironment>,
    codec: Arc<dyn RegisteredServicesKeyCodec>,
    services_monitor: Monitor,
    users: Mutex<HashMap<i32, UserServices>>,
    listener: Mutex<Option<(Arc<dyn RegisteredServicesListener>, Handler)>>,
    hooks: Mutex<Option<Arc<dyn RegisteredServicesCacheHooks>>>,
}
impl RegisteredServicesCache {
    /// Migration is the original constructor step before any specialization's three receivers.
    pub fn new(interface_name: &'static str, data_root: PathBuf,
        environment: Arc<dyn RegisteredServicesEnvironment>, codec: Arc<dyn RegisteredServicesKeyCodec>)
        -> Result<Arc<Self>, CacheError> {
        let owner = Arc::new(Self { interface_name, data_root, environment, codec,
            services_monitor: Monitor::new(), users: Mutex::new(HashMap::new()), listener: Mutex::new(None),
            hooks: Mutex::new(None) });
        owner.migrate_if_necessary()?;
        Ok(owner)
    }
    /// Borrows the original reentrant services monitor shared with the specialization.
    pub fn monitor(&self) -> &Monitor { &self.services_monitor }
    fn user_file(&self, user: i32) -> PathBuf {
        self.data_root.join("system/users").join(user.to_string())
            .join("registered_services").join(format!("{}.xml", self.interface_name))
    }
    fn exists(path: &Path) -> Result<bool, CacheError> {
        let file = native_file_path_client::FilePath::from_native_path(path)
            .map_err(CacheError::from_io)?;
        file.exists().map_err(|error| CacheError::from_io(io::Error::from(error)))
    }
    /// Publishes this user's state and performs its original lazy persistence read once.
    pub fn ensure_user_loaded(&self, user: i32) -> Result<(), CacheError> {
        let _monitor = self.services_monitor.enter();
        if lock(&self.users).contains_key(&user) { return Ok(()); }
        // Publication precedes the UserManager/read operation; exceptions retain accepted rows.
        lock(&self.users).insert(user, UserServices::default());
        if self.environment.user_exists(user)? {
            let path = self.user_file(user);
            if Self::exists(&path)? {
                if let Err(error) = self.read_persistent(&path) {
                    if !error.caught_exception() { return Err(error); }
                    warning_exception(&format!("Error reading persistent services for user {user}"), &error)?;
                }
            }
        }
        Ok(())
    }
    fn read_persistent(&self, path: &Path) -> Result<(), CacheError> {
        let input = crate::native_atomic_file::open_atomic_read(path).map_err(CacheError::from_io)?;
        let mut reader = ResolvedReader::from_input_stream(input).map_err(CacheError::from_io)?;
        let mut root = false;
        loop {
            match reader.next_event().map_err(CacheError::from_io)? {
                Event::Start(element) if !root => {
                    if element.name != "services" { break; }
                    root = true;
                }
                Event::Start(element) if root && element.depth == 2 && element.name == "service" => {
                    let Some(key) = self.codec.parse_key(&element)? else { break; };
                    let uid = element.strict_integer("uid")
                        .map_err(|error| CacheError::Diagnostic(error.to_string()))?;
                    lock(&self.users).entry(uid / 100_000).or_default().persistent.insert(key, uid);
                }
                Event::EndDocument => break,
                _ => {},
            }
        }
        // ResolvedReader owns the original input until this point, including a failed prefix.
        Ok(())
    }
    fn write_persistent(&self, entries: &HashMap<RegisteredServiceKey, i32>, user: i32)
        -> Result<(), CacheError> {
        let path = self.user_file(user);
        let mut output = None;
        let result = (|| -> Result<(), CacheError> {
            output = Some(crate::native_atomic_file::start_atomic_write(&path).map_err(CacheError::from_io)?.0);
            {
                let mut xml = ResolvedSerializer::new(output.as_mut().expect("startWrite succeeded"))
                    .map_err(CacheError::from_xml)?;
                xml.start_document().map_err(CacheError::from_xml)?;
                xml.start_tag("services").map_err(CacheError::from_xml)?;
                for (key, uid) in entries {
                    xml.start_tag("service").map_err(CacheError::from_xml)?;
                    xml.attribute_int("uid", *uid).map_err(CacheError::from_xml)?;
                    self.codec.write_key(key, &mut xml)?;
                    xml.end_tag("service").map_err(CacheError::from_xml)?;
                }
                xml.end_tag("services").map_err(CacheError::from_xml)?;
                xml.end_document().map_err(CacheError::from_xml)?;
            }
            crate::native_atomic_file::finish_atomic_write(&path, output.as_ref().expect("started output"))
                .map_err(CacheError::from_io)
        })();
        match result {
            Err(error @ CacheError::Io(_)) => {
                // The IOException catch includes finishWrite. Its Log.w precedes failWrite;
                // a thrown logging/failWrite failure escapes, and no stream is invented when
                // startWrite failed before assigning fos.
                warning_exception("Error writing accounts", &error)?;
                if let Some(output) = &output {
                    crate::native_atomic_file::fail_atomic_write(&path, output).map_err(CacheError::from_io)?;
                }
                Ok(())
            }
            // An uncaught RuntimeException/Error leaves .new intact, as in the original.
            other => other,
        }
    }
    fn migrate_if_necessary(&self) -> Result<(), CacheError> {
        let _monitor = self.services_monitor.enter();
        let directory = self.data_root.join("system/registered_services");
        let old = directory.join(format!("{}.xml", self.interface_name));
        if !Self::exists(&old)? { return Ok(()); }
        let marker = directory.join(format!("{}.xml.migrated", self.interface_name));
        if Self::exists(&marker)? { return Ok(()); }
        lock(&self.users).clear();
        if let Err(error) = self.read_persistent(&old) {
            if !error.caught_exception() { return Err(error); }
            warning_exception("Error reading persistent services, starting from scratch", &error)?;
        }
        let migration = (|| -> Result<(), CacheError> {
            for user in self.environment.alive_user_ids()? {
                let entries = lock(&self.users).get(&user).map(|value| value.persistent.clone());
                if let Some(entries) = entries { self.write_persistent(&entries, user)?; }
            }
            // Reuse the actual File.createNewFile owner, including BlockGuard and its failure
            // lease. Its false return for an existing marker is ignored by the original.
            let marker = native_file_path_client::FilePath::from_native_path(&marker)
                .map_err(CacheError::from_io)?;
            let _ = marker.create_new_file().map_err(|error| CacheError::from_io(io::Error::from(error)))?;
            Ok(())
        })();
        if let Err(error) = migration {
            if !error.caught_exception() { return Err(error); }
            warning_exception("Migration failed", &error)?;
        }
        lock(&self.users).clear();
        Ok(())
    }
    /// Reports whether the current user state already contains a resolved service map.
    pub fn services_resolved(&self, user: i32) -> bool {
        let _monitor = self.services_monitor.enter();
        lock(&self.users).get(&user).map_or(false, |value| value.services.is_some())
    }
    /// Clones the retained service entry from the current map without triggering a scan.
    pub fn service_info(&self, user: i32, key: &RegisteredServiceKey) -> Option<RegisteredServiceInfo> {
        let _monitor = self.services_monitor.enter();
        lock(&self.users).get(&user).and_then(|value| value.services.as_ref())
            .and_then(|services| services.get(key)).cloned()
    }
    /// Clones the current resolved entries without loading or querying new candidates.
    pub fn all_services(&self, user: i32) -> Vec<RegisteredServiceInfo> {
        let _monitor = self.services_monitor.enter();
        lock(&self.users).get(&user).and_then(|value| value.services.as_ref())
            .map_or_else(Vec::new, |services| services.values().cloned().collect())
    }
    /// Loads the original user state if necessary, then invalidates only its resolved map.
    pub fn invalidate_cache(&self, user: i32) -> Result<(), CacheError> {
        let _monitor = self.services_monitor.enter();
        self.ensure_user_loaded(user)?;
        lock(&self.users).get_mut(&user).expect("loaded user").services = None;
        Ok(())
    }
    /// Removes this user's in-memory state under the original services monitor.
    pub fn remove_user(&self, user: i32) {
        let _monitor = self.services_monitor.enter(); lock(&self.users).remove(&user);
    }
    /// Reads the user's instant-service binding flag after the original lazy state load.
    pub fn bind_instant_service_allowed(&self, user: i32) -> Result<bool, CacheError> {
        let _monitor = self.services_monitor.enter(); self.ensure_user_loaded(user)?;
        Ok(lock(&self.users).get(&user).expect("loaded user").bind_instant_service_allowed)
    }
    /// Updates the original user state's instant-service binding flag.
    pub fn set_bind_instant_service_allowed(&self, user: i32, allowed: bool) -> Result<(), CacheError> {
        let _monitor = self.services_monitor.enter(); self.ensure_user_loaded(user)?;
        lock(&self.users).get_mut(&user).expect("loaded user").bind_instant_service_allowed = allowed;
        Ok(())
    }
    /// Retains the specialization listener and its original dispatch Handler.
    pub fn set_listener(&self, listener: Arc<dyn RegisteredServicesListener>, handler: Handler) {
        *lock(&self.listener) = Some((listener, handler));
    }
    /// Installs the specialization's synchronous change hook for this cache instance.
    pub fn set_hooks(&self, hooks: Arc<dyn RegisteredServicesCacheHooks>) {
        *lock(&self.hooks) = Some(hooks);
    }
    fn notify_listener(&self, key: RegisteredServiceKey, user: i32, removed: bool,
        info: Option<RegisteredServiceInfo>) {
        let listener = lock(&self.listener).clone();
        if let Some((listener, handler)) = listener {
            // Original Handler.post false is ignored. Throwable is caught on the listener's
            // original Handler, not on android.bg or on a new executor/thread.
            let _ = HandlerExecutor::new(&handler).execute_fallible(move || {
                match listener.on_service_changed(key, user, removed, info) {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        let result = if let Some(original) = error.uncaught() {
                            let cause = native_throwable_print_abi::Cause { context: original.error.payload,
                                release: original.error.destroy, describe: original.error.describe,
                                print_stack: original.print_stack, readout: original.readout };
                            unsafe { crate::native_log_wtf::wtf_exception(crate::native_log_wtf::SYSTEM,
                                "PackageManager", "Exception from onServiceChanged", cause) }
                        } else { crate::native_log_wtf::wtf_message(crate::native_log_wtf::SYSTEM, "PackageManager",
                            &format!("Exception from onServiceChanged (opaque owner failure: {error})")) };
                        result.map(|_| ()).map_err(CallbackFailure::new)
                    }
                }
            });
        }
    }
    /// The query/metadata parse precedes this original mServicesLock pass. Lazy getters may
    /// already hold that reentrant monitor. Only short map mutex sections cross no callbacks.
    pub fn generate_services_map(&self, user: i32, infos: &[RegisteredServiceInfo], changed_uids: Option<&[i32]>)
        -> Result<bool, CacheError> {
        let _monitor = self.services_monitor.enter(); self.ensure_user_loaded(user)?;
        let first_scan = {
            let mut users = lock(&self.users); let state = users.get_mut(&user).expect("loaded user");
            let first = state.services.is_none(); state.services.get_or_insert_with(HashMap::new); first
        };
        let mut changed = false;
        for info in infos {
            let previous = lock(&self.users).get(&user).and_then(|state| state.persistent.get(&info.key)).copied();
            let replace = match previous {
                None => true,
                Some(uid) if uid == info.uid => true,
                Some(uid) => self.environment.in_system_image(info.uid)?
                    || !infos.iter().any(|other| other.key == info.key && other.uid == uid),
            };
            if !replace { continue; }
            let mut users = lock(&self.users); let state = users.get_mut(&user).expect("loaded user");
            state.services.as_mut().expect("scan map").insert(info.key.clone(), info.clone());
            if previous != Some(info.uid) {
                state.persistent.insert(info.key.clone(), info.uid); changed = true;
                let notify = previous.is_some() || !(state.persistent_file_did_not_exist && first_scan);
                drop(users);
                if notify { self.notify_listener(info.key.clone(), user, false, Some(info.clone())); }
            }
        }
        let removed: Vec<_> = lock(&self.users).get(&user).expect("loaded user").persistent.iter()
            .filter(|(key, uid)| !infos.iter().any(|info| info.key == **key)
                && changed_uids.map_or(true, |uids| uids.contains(uid)))
            .map(|(key, _)| key.clone()).collect();
        for key in removed {
            let mut users = lock(&self.users); let state = users.get_mut(&user).expect("loaded user");
            state.persistent.remove(&key); state.services.as_mut().expect("scan map").remove(&key);
            drop(users); changed = true; self.notify_listener(key, user, true, None);
        }
        if changed {
            let hooks = lock(&self.hooks).clone();
            if let Some(hooks) = hooks { hooks.on_services_changed_locked(user)?; }
            let persistent = lock(&self.users).get(&user).expect("loaded user").persistent.clone();
            self.write_persistent(&persistent, user)?;
        }
        Ok(changed)
    }
}
