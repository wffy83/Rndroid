// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageInstaller.SessionCallbackDelegate and one original mDelegates list.
//! LauncherApps and PackageInstaller construct DIFFERENT instances of this list.
use binder::{BinderFeatures, Interface, Strong, WpIBinder};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use crate::native_pooled_lambda::{Arity,Invocation,PooledRunnable};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::
    INativePackageInstallerCallback::{BnNativePackageInstallerCallback, INativePackageInstallerCallback};
use std::sync::{atomic::{AtomicI32, Ordering}, Arc, Mutex};

/// The five original SessionCallback virtual invocations; no session query is
/// performed on the Binder thread to manufacture their arguments.
#[derive(Clone, Copy)]
pub enum SessionEvent {
    Created(i32), BadgingChanged(i32), ActiveChanged(i32, bool),
    ProgressChanged(i32, f32), Finished(i32, bool),
}
/// Original API callback's logical member reference. Its native publication
/// acquires the enclosing APP/source, not a manager -> APP strong cycle.
pub trait SessionCallback: Send + Sync {
    fn identity(&self) -> usize;
    fn rooted(&self) -> Result<Arc<dyn SessionCallback>, CallbackFailure>;
    fn invoke(&self, event: SessionEvent) -> Result<(), CallbackFailure>;
}
/// Same original Executor. It receives the original pooled callback Runnable,
/// and keeps all captures/source through invocation and final release return.
pub trait SessionExecutor: Send + Sync {
    fn rooted(&self) -> Result<Arc<dyn SessionExecutor>, CallbackFailure>;
    fn execute(&self, runnable: Arc<PooledRunnable>)
        -> Result<(), CallbackFailure>;
}
pub struct SessionCallbackDelegate {
    callback: Option<Arc<dyn SessionCallback>>,
    executor: Arc<dyn SessionExecutor>,
    binder: Mutex<Option<WpIBinder>>,
}
impl SessionCallbackDelegate {
    fn identity(&self) -> Option<usize> { self.callback.as_ref().map(|value| value.identity()) }
    pub fn binder(&self) -> Result<Strong<dyn INativePackageInstallerCallback>, CallbackFailure> {
        let existing = { lock(&self.binder).as_ref().and_then(WpIBinder::promote) };
        if let Some(existing) = existing {
            return existing.into_interface::<dyn INativePackageInstallerCallback>()
                .map_err(|cause| native_binder_failure_sdk::status_to_callback_failure(cause.into()));
        }
        // Never run foreign retain/root/release with the storage Mutex held.
        // The owning list's original Java monitor serializes construction.
        let callback = self.callback.as_ref().map(|value| value.rooted()).transpose()?;
        let executor = self.executor.rooted()?;
        let binder = BnNativePackageInstallerCallback::new_binder(
            PublishedDelegate { callback, executor }, BinderFeatures::default());
        *lock(&self.binder) = Some(binder.as_binder().downgrade());
        Ok(binder)
    }
}
struct PublishedDelegate {
    callback: Option<Arc<dyn SessionCallback>>,
    executor: Arc<dyn SessionExecutor>,
}
impl PublishedDelegate {
    fn dispatch(&self, event: SessionEvent) -> binder::Result<()> {
        (||{
            // The ORIGINAL SessionCallbackDelegate obtains its shared pooled
            // Runnable BEFORE calling the supplied Executor's virtual method.
            let runnable=PooledRunnable::obtain(Arc::new(SessionInvocation{
                callback:self.callback.clone(),event}))?.recycle_on_use();
            self.executor.execute(runnable)
        })().map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}
struct SessionInvocation{callback:Option<Arc<dyn SessionCallback>>,event:SessionEvent}
impl Invocation for SessionInvocation{
    fn arity(&self)->Arity{match self.event{
        SessionEvent::Created(_)|SessionEvent::BadgingChanged(_)=>Arity::Two,
        _=>Arity::Three,
    }}
    fn invoke(&self)->Result<(),CallbackFailure>{
        // Null callback is stored as the original bound argument; dereference
        // occurs only in run(), not during obtain/register/Executor.execute.
        self.callback.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.invoke(self.event)
    }
}
impl Interface for PublishedDelegate {}
impl INativePackageInstallerCallback for PublishedDelegate {
    fn onSessionCreated(&self, id: i32) -> binder::Result<()> { self.dispatch(SessionEvent::Created(id)) }
    fn onSessionBadgingChanged(&self, id: i32) -> binder::Result<()> { self.dispatch(SessionEvent::BadgingChanged(id)) }
    fn onSessionActiveChanged(&self, id: i32, active: bool) -> binder::Result<()> {
        self.dispatch(SessionEvent::ActiveChanged(id, active))
    }
    fn onSessionProgressChanged(&self, id: i32, progress: f32) -> binder::Result<()> {
        self.dispatch(SessionEvent::ProgressChanged(id, progress))
    }
    fn onSessionFinished(&self, id: i32, success: bool) -> binder::Result<()> {
        self.dispatch(SessionEvent::Finished(id, success))
    }
}
/// One original ArrayList, with its OWN synchronized monitor. A LauncherApps
/// registration does not populate PackageInstaller's independent mDelegates.
pub struct SessionDelegates {
    monitor: Monitor,
    delegates: Mutex<Vec<Arc<SessionCallbackDelegate>>>,
    mod_count: AtomicI32,
}
impl SessionDelegates {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { monitor: Monitor::new(), delegates: Mutex::new(Vec::new()),
            mod_count: AtomicI32::new(0) })
    }
    pub fn register(&self, callback: Option<Arc<dyn SessionCallback>>, executor: Arc<dyn SessionExecutor>,
        register: impl FnOnce(&Strong<dyn INativePackageInstallerCallback>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let delegate = Arc::new(SessionCallbackDelegate { callback, executor, binder: Mutex::new(None) });
        let binder = delegate.binder()?;
        register(&binder)?;
        lock(&self.delegates).push(delegate);
        self.mod_count.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    pub fn unregister(&self, callback_identity: Option<usize>,
        mut unregister: impl FnMut(&SessionCallbackDelegate) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let mut expected = self.mod_count.load(Ordering::Relaxed);
        let mut cursor = 0;
        // Iterator.hasNext uses current size; next/remove perform modCount
        // checks. The foreign call precedes i.remove and may throw/re-enter.
        while cursor != lock(&self.delegates).len() {
            if expected != self.mod_count.load(Ordering::Relaxed) {
                return Err(native_throwable_sdk::concurrent_modification_failure());
            }
            let delegate = lock(&self.delegates)[cursor].clone();
            cursor += 1;
            if delegate.identity() == callback_identity {
                unregister(&delegate)?;
                if expected != self.mod_count.load(Ordering::Relaxed) {
                    return Err(native_throwable_sdk::concurrent_modification_failure());
                }
                cursor -= 1;
                let retired = lock(&self.delegates).remove(cursor);
                expected = self.mod_count.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
                drop(retired);
            }
            drop(delegate);
        }
        Ok(())
    }
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
