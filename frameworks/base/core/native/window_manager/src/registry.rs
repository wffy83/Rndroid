// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WindowManagerGlobal's one original instance, mLock and live window lists.
//! Query/static Session state stays in the existing same-class crates. This
//! owner slice breaks the Native View/Root dependency cycle without a factory,
//! alternate manager, copied table or additional Android synchronization.
#![allow(missing_docs)]
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_view::ViewReference;
use crate::native_window_manager_layout_params::WindowAttributesReference;
use crate::native_window_session_client::WindowSession;
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex, Weak};

/// Operations on the actual same ViewRootImpl allocation held in mRoots.
/// This class facet has no default bodies, Root state or construction factory.
pub trait WindowRoot: Send + Sync {
    /// # Safety
    /// Use the original same process WMG/Root hierarchy owner and original
    /// reentrant lock protocol. Retain the actual View/Root and component/code
    /// through virtual calls, death/removal and failure release; short table guards
    /// must not span callbacks or final destruction.
    unsafe fn get_view(&self) -> Result<Option<ViewReference>, CallbackFailure>;
    fn window_token(&self) -> binder::SpIBinder;
    fn window_session(&self) -> Option<WindowSession>;
    fn location(&self) -> CallbackFailure;
    /// Compares the creating Thread with the actual current Thread peer.
    fn is_owner_thread(&self) -> bool;
    /// Same mHandler with an outward lease retaining this entire Root allocation.
    fn stop_handler(&self) -> Result<native_handler_runtime::Handler, CallbackFailure>;
    /// # Safety
    /// Run on this Root's original creating thread. Keep its actual hierarchy,
    /// component/code and renderer alive through callbacks and release.
    unsafe fn set_window_stopped(&self, stopped: bool) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Use the original same process WMG/Root hierarchy owner and original
    /// reentrant lock protocol. Retain the actual View/Root and component/code
    /// through virtual calls, death/removal and failure release; short table guards
    /// must not span callbacks or final destruction.
    unsafe fn on_window_dismissed(&self) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Use the original same process WMG/Root hierarchy owner and original
    /// reentrant lock protocol. Retain the actual View/Root and component/code
    /// through virtual calls, death/removal and failure release; short table guards
    /// must not span callbacks or final destruction.
    unsafe fn die(&self, immediate: bool) -> Result<bool, CallbackFailure>;
    /// # Safety
    /// Use the original same process WMG/Root hierarchy owner and original
    /// reentrant lock protocol. Retain the actual View/Root and component/code
    /// through virtual calls, death/removal and failure release; short table guards
    /// must not span callbacks or final destruction.
    unsafe fn do_die(&self) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Use this same WMG/Root's original hierarchy owner and reentrant lock
    /// protocol. Retain the real nullable-live View, attributes and component/code
    /// through virtual policy callbacks, partial commits and original failure release.
    unsafe fn set_layout_params(&self, attributes: &WindowAttributesReference,
        new_view: bool) -> Result<(), CallbackFailure>;
    fn load_system_properties(&self) -> Result<(), CallbackFailure>;
}

/// One original mRoots element and its complete issued Root support.
/// Physical identity/authority remains the SAME WindowRoot allocation.
#[derive(Clone)]
pub struct WindowRootLease {
    root: Arc<dyn WindowRoot>,
    _source: native_application_abi::SourceLease,
    _attached_component: Option<native_application_abi::SourceLease>,
}
impl WindowRootLease {
    /// # Safety
    /// source is this exact Root's completed independent or constructor epoch.
    /// The optional lease retains the attached window's actual callback. This
    /// entry lives outside the resident View and ViewRoot.
    pub(crate) unsafe fn new(root: Arc<dyn WindowRoot>, source: native_application_abi::SourceLease,
        attached_component: Option<native_application_abi::SourceLease>) -> Self {
        Self { root, _source: source, _attached_component: attached_component }
    }

    /// # Safety
    /// Use this Root's original WMG/hierarchy owner and lock protocol; its
    /// returned View keeps its actual callback/release support.
    pub unsafe fn get_view(&self) -> Result<Option<ViewReference>, CallbackFailure> { self.root.get_view() }
    pub fn window_token(&self) -> binder::SpIBinder { self.root.window_token() }
    pub fn window_session(&self) -> Option<WindowSession> { self.root.window_session() }
    pub fn location(&self) -> CallbackFailure { self.root.location() }
    pub fn is_owner_thread(&self) -> bool { self.root.is_owner_thread() }
    pub fn stop_handler(&self) -> Result<native_handler_runtime::Handler, CallbackFailure> { self.root.stop_handler() }
    /// # Safety
    /// Run on this Root's original creating thread through callbacks and release.
    pub unsafe fn set_window_stopped(&self, stopped: bool) -> Result<(), CallbackFailure> { self.root.set_window_stopped(stopped) }
    /// # Safety
    /// Use the original WMG/Root owner and reentrant lock protocol through removal.
    pub unsafe fn on_window_dismissed(&self) -> Result<(), CallbackFailure> { self.root.on_window_dismissed() }
    /// # Safety
    /// Use the original WMG/Root owner and reentrant lock protocol through death.
    pub unsafe fn die(&self, immediate: bool) -> Result<bool, CallbackFailure> { self.root.die(immediate) }
    /// # Safety
    /// Use the original Root owner and lock protocol through final removal/release.
    pub unsafe fn do_die(&self) -> Result<(), CallbackFailure> { self.root.do_die() }
    /// # Safety
    /// Same Root hierarchy owner, original WMG locks and retained attributes
    /// through policy callbacks, partial commits and failure/release RETURN.
    pub unsafe fn set_layout_params(&self, params: &WindowAttributesReference, new_view: bool) -> Result<(), CallbackFailure> { self.root.set_layout_params(params, new_view) }
    pub fn load_system_properties(&self) -> Result<(), CallbackFailure> { self.root.load_system_properties() }
}

pub struct Fields {
    pub views: Vec<ViewReference>,
    pub roots: Vec<WindowRootLease>,
    pub params: Vec<WindowAttributesReference>,
    pub dying_views: Vec<ViewReference>,
    pub windowless_roots: Vec<WindowRootLease>,
    system_property_updater: Option<Arc<SystemPropertyUpdater>>,
}

#[repr(transparent)]
pub struct WindowManagerGlobal {
    storage: std::mem::ManuallyDrop<WindowManagerGlobalData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
pub struct WindowManagerGlobalData {
    // Java constructs mLock before its five list fields, at new WMG only.
    pub monitor: Monitor,
    pub fields: Mutex<Fields>,
}

impl std::ops::Deref for WindowManagerGlobal {
    type Target = WindowManagerGlobalData;
    #[inline(always)]
    fn deref(&self) -> &WindowManagerGlobalData { &self.storage }
}
impl std::ops::DerefMut for WindowManagerGlobal {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut WindowManagerGlobalData { &mut self.storage }
}
impl Drop for WindowManagerGlobal {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}
static DEFAULT: Mutex<Option<Arc<WindowManagerGlobal>>> = Mutex::new(None);

/// Original WindowManagerGlobal.getInstance() API lease of this same DEFAULT.
/// No service, Session, ViewRoot, alternate registry or cache is constructed.
/// # Safety
/// output is writable and adopts the one owned same-instance Reference.
// API: M:android.view.WindowManagerGlobal#getInstance()
#[no_mangle]
pub unsafe extern "C" fn native_window_manager_global_get_instance(
    output: *mut native_application_abi::Reference) {
    // API: M:android.view.WindowManagerGlobal#getInstance()
    unsafe extern "C" fn retain(data: *const std::ffi::c_void) {
        Arc::increment_strong_count(data.cast::<WindowManagerGlobal>());
    }
    // API: M:android.view.WindowManagerGlobal#getInstance()
    unsafe extern "C" fn release(data: *const std::ffi::c_void) {
        drop(Arc::from_raw(data.cast::<WindowManagerGlobal>()));
    }
    let same = WindowManagerGlobal::get_instance();
    output.write(unsafe { native_application_abi::Reference::from_raw_parts(
        Arc::into_raw(same).cast(), retain, release,
    ) });
}

impl WindowManagerGlobal {
    /// Original getWindowView, using the first root View with this window token.
    pub(crate) fn window_view_for_token(&self, token: Option<&binder::SpIBinder>) -> Option<ViewReference> {
        let _guard = self.monitor.enter();
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.views.iter().find(|view| view.view().window_token().as_ref() == token).cloned()
    }

    /// Original sDefaultWindowManager publication under the same WMG class
    /// monitor used by getWindowManagerService/getWindowSession. No service,
    /// Session, Root, listener or worker is created by this constructor.
    pub fn get_instance() -> Arc<Self> {
        crate::native_window_manager_global::with_class_monitor(|| {
            let mut slot = DEFAULT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            slot.get_or_insert_with(|| Arc::new(Self { storage: std::mem::ManuallyDrop::new(WindowManagerGlobalData { monitor: Monitor::new(),
                fields: Mutex::new(Fields { views: Vec::new(), roots: Vec::new(),
                    params: Vec::new(), dying_views: Vec::new(), windowless_roots: Vec::new(),
                    system_property_updater: None }) }), })).clone()
        })
    }

    /// Caller already holds this same original mLock. The assignment precedes
    /// addChangeCallback, and remains assigned if native registration fails.
    pub fn start_watching_properties(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let updater = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.system_property_updater.is_some() { return Ok(()); }
            let updater = Arc::new(SystemPropertyUpdater { global: Arc::downgrade(self) });
            fields.system_property_updater = Some(updater.clone());
            updater
        };
        crate::native_system_properties_callbacks::add_change_runnable(updater)
    }

    /// Original mViews.indexOf, followed by the required-view concat/error.
    /// The selected View/Frame/Decor classes retain Object.equals identity.
    /// # Safety
    /// Use the original same process WMG/Root hierarchy owner and original
    /// reentrant lock protocol. Retain the actual View/Root and component/code
    /// through virtual calls, death/removal and failure release; short table guards
    /// must not span callbacks or final destruction.
    pub unsafe fn find_view_locked(&self, view: &ViewReference, required: bool)
        -> Result<Option<usize>, CallbackFailure> {
        let index = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .views.iter().position(|candidate| candidate.same_instance(view));
        if required && index.is_none() {
            let mut message = "View=".to_utf16_vec();
            message.extend(view_text(Some(view))?);
            message.extend(" not attached to window manager".encode_utf16());
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        Ok(index)
    }

    pub fn root_at(&self, index: usize) -> Result<WindowRootLease, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.roots.get(index).cloned().ok_or_else(|| list_index_failure(index, fields.roots.len()))
    }
    pub fn view_at(&self, index: usize) -> Result<ViewReference, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.views.get(index).cloned().ok_or_else(|| list_index_failure(index, fields.views.len()))
    }

    /// Original setStoppedState: same mLock/live lists, child-window recursion,
    /// then synchronous cross-thread delivery only after leaving this lock window.
    /// # Safety
    /// Follow the original WMG/Root owner protocol. Keep every selected whole Root
    /// and its hierarchy/code through direct or queued callbacks and failure release.
    pub unsafe fn set_stopped_state(&self, token: Option<&binder::SpIBinder>, stopped: bool)
        -> Result<(), CallbackFailure> {
        let mut non_current_thread_roots = Vec::new();
        {
            let _lock = self.monitor.enter();
            let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .views.len();
            for index in (0..count).rev() {
                if let Some(token) = token {
                    let params = {
                        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        fields.params.get(index).cloned()
                            .ok_or_else(|| list_index_failure(index, fields.params.len()))?
                    };
                    if params.attributes().token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_ref() != Some(token) { continue; }
                }
                let root = self.root_at(index)?;
                if root.is_owner_thread() { root.set_window_stopped(stopped)?; }
                else { non_current_thread_roots.push(root.clone()); }
                self.set_stopped_state(Some(&root.window_token()), stopped)?;
            }
        }
        for root in non_current_thread_roots.into_iter().rev() {
            let handler = root.stop_handler()?;
            let _posted = handler.run_with_scissors(move || root.set_window_stopped(stopped), 0)
                .map_err(|error| match error {
                    native_handler_runtime::HandlerError::CallbackFailed(failure) => failure,
                    other => CallbackFailure::new(other),
                })?;
        }
        Ok(())
    }

    /// Original token/params update was performed before this owner entry.
    /// # Safety
    /// Use the original same process WMG/Root hierarchy owner and original
    /// reentrant lock protocol. Retain the actual View/Root and component/code
    /// through virtual calls, death/removal and failure release; short table guards
    /// must not span callbacks or final destruction.
    pub unsafe fn update_view_layout(&self, view: &ViewReference,
        attributes: &WindowAttributesReference) -> Result<(), CallbackFailure> {
        view.view().set_window_layout_params(attributes)?;
        let _lock = self.monitor.enter();
        let index = self.find_view_locked(view, true)?.expect("required original View index");
        let root = self.root_at(index)?;
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if index >= fields.params.len() { return Err(list_index_failure(index, fields.params.len())); }
            fields.params.remove(index)
        };
        drop(retired);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .params.insert(index, attributes.clone());
        root.set_layout_params(attributes, false)
    }

    /// Same actual View and same Root; removal runs before the original
    /// mismatched-ancestor comparison/error, preserving its partial effects.
    /// # Safety
    /// Use the original same process WMG/Root hierarchy owner and original
    /// reentrant lock protocol. Retain the actual View/Root and component/code
    /// through virtual calls, death/removal and failure release; short table guards
    /// must not span callbacks or final destruction.
    pub unsafe fn remove_view(&self, view: &ViewReference, immediate: bool)
        -> Result<(), CallbackFailure> {
        let _lock = self.monitor.enter();
        let index = self.find_view_locked(view, true)?.expect("required original View index");
        let current = self.root_at(index)?.get_view()?;
        self.remove_view_locked(index, immediate)?;
        if current.as_ref().map_or(false, |current| current.same_instance(view)) { return Ok(()); }
        let mut message = "Calling with view ".to_utf16_vec();
        message.extend(view_text(Some(view))?);
        message.extend(" but the ViewAncestor is attached to ".encode_utf16());
        message.extend(view_text(current.as_ref())?);
        Err(native_throwable_sdk::illegal_state_message(Some(&message)))
    }

    /// The original enclosing mLock spans dismissal, die and assignParent.
    /// Nested doDie may reenter doRemoveView and mutate the live lists.
    /// # Safety
    /// Use the original same process WMG/Root hierarchy owner and original
    /// reentrant lock protocol. Retain the actual View/Root and component/code
    /// through virtual calls, death/removal and failure release; short table guards
    /// must not span callbacks or final destruction.
    pub unsafe fn remove_view_locked(&self, index: usize, immediate: bool)
        -> Result<(), CallbackFailure> {
        let root = self.root_at(index)?;
        let view = root.get_view()?;
        root.on_window_dismissed()?;
        let deferred = root.die(immediate)?;
        if let Some(view) = view {
            view.view().assign_parent(None)?;
            if deferred {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !fields.dying_views.iter().any(|candidate| candidate.same_instance(&view)) {
                    fields.dying_views.push(view);
                }
            }
        }
        Ok(())
    }

    /// Called by this same concrete Root at the end of doDie. All three
    /// original lists and mDyingViews are changed under this instance's mLock;
    /// InsetsAnimationThread.release remains outside that monitor.
    pub fn do_remove_view(&self, root: &dyn WindowRoot) -> Result<(), CallbackFailure> {
        let (retired, all_removed) = {
            let _lock = self.monitor.enter();
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = fields.roots.iter().position(|candidate| std::ptr::eq(
                Arc::as_ptr(&candidate.root).cast::<()>(), root as *const dyn WindowRoot as *const ()));
            let retired = index.map(|index| {
                let root = fields.roots.remove(index);
                let params = fields.params.remove(index);
                let view = fields.views.remove(index);
                let dying = fields.dying_views.iter().position(|candidate| candidate.same_instance(&view))
                    .map(|index| fields.dying_views.remove(index));
                (root, params, view, dying)
            });
            (retired, fields.roots.is_empty())
        };
        drop(retired);
        if all_removed { crate::native_insets_animation_thread::release()?; }
        Ok(())
    }

    /// Original ActivityThread cleanup entry, on this same instance and mLock.
    /// # Safety
    /// Use the original same process WMG/Root hierarchy owner and original
    /// reentrant lock protocol. Retain the actual View/Root and component/code
    /// through virtual calls, death/removal and failure release; short table guards
    /// must not span callbacks or final destruction.
    pub unsafe fn close_all(&self, token: Option<&binder::SpIBinder>, who: Option<&[u16]>,
        what: Option<&str>) -> Result<(), CallbackFailure> {
        self.close_all_excluding(token, None, who, what)
    }

    /// Original preserved-main-window variant, retaining the actual View identity.
    /// # Safety
    /// Use the original same process WMG/Root hierarchy owner and original
    /// reentrant lock protocol. Retain the actual View/Root and component/code
    /// through virtual calls, death/removal and failure release; short table guards
    /// must not span callbacks or final destruction.
    pub unsafe fn close_all_except_view(&self, token: Option<&binder::SpIBinder>,
        except: &ViewReference, who: Option<&[u16]>, what: Option<&str>) -> Result<(), CallbackFailure> {
        self.close_all_excluding(token, Some(except), who, what)
    }

    unsafe fn close_all_excluding(&self, token: Option<&binder::SpIBinder>, except: Option<&ViewReference>,
        who: Option<&[u16]>, what: Option<&str>) -> Result<(), CallbackFailure> {
        let _lock = self.monitor.enter();
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).views.len();
        for index in 0..count {
            let include = match except { None => true, Some(except) => !self.view_at(index)?.same_instance(except) };
            if !include { continue; }
            if let Some(token) = token {
                let params = {
                    let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.params.get(index).cloned().ok_or_else(|| list_index_failure(index, fields.params.len()))?
                };
                if params.attributes().token.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref() != Some(token) { continue; }
            }
            let root = self.root_at(index)?;
            if let Some(who) = who {
                let mut message = what.unwrap_or("null").to_utf16_vec();
                message.push(b' ' as u16);
                message.extend_from_slice(who);
                message.extend(" has leaked window ".encode_utf16());
                message.extend(view_text(root.get_view()?.as_ref())?);
                message.extend(" that was originally added here".encode_utf16());
                let leaked = crate::native_view_root_impl::window_leaked(Some(&message));
                let location = root.location();
                let destination = native_throwable_sdk::borrowed_readout(&leaked)
                    .expect("original fresh WindowLeaked readout");
                let source = native_throwable_sdk::borrowed_readout(&location)
                    .expect("original retained Root WindowLeaked location");
                assert!(native_core_oj::native_throwable_text::copy_stack_trace_fresh(destination, source).is_ok(),
                    "original writable WindowLeaked shared Throwable fields");
                crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                    &"WindowManager".to_utf16_vec(), &[], destination)
                    .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
            }
            self.remove_view_locked(index, false)?;
        }
        Ok(())
    }
}

/// # Safety
/// Use the original same process WMG/Root hierarchy owner and original
/// reentrant lock protocol. Retain the actual View/Root and component/code
/// through virtual calls, death/removal and failure release; short table guards
/// must not span callbacks or final destruction.
pub unsafe fn view_text(view: Option<&ViewReference>) -> Result<Vec<u16>, CallbackFailure> {
    match view { Some(view) => view.allocation()?.to_string_utf16(),
        None => Ok("null".to_utf16_vec()) }
}
fn list_index_failure(index: usize, length: usize) -> CallbackFailure {
    native_throwable_sdk::index_out_of_bounds_message(Some(
        &format!("Index {index} out of bounds for length {length}").to_utf16_vec()))
}

struct SystemPropertyUpdater { global: Weak<WindowManagerGlobal> }
unsafe impl crate::native_system_properties_callbacks::ChangeRunnable for SystemPropertyUpdater {
    fn run(&self) -> Result<(), CallbackFailure> {
        let global = self.global.upgrade().expect("published process-wide WMG remains resident");
        let _lock = global.monitor.enter();
        let count = global.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).roots.len();
        for index in (0..count).rev() { global.root_at(index)?.load_system_properties()?; }
        Ok(())
    }
}

/// Original WindowManagerGlobal.trimMemory -> ThreadedRenderer.trimMemory.
pub fn trim_memory(level: i32) {
    let _global=WindowManagerGlobal::get_instance();
    crate::native_hardware_renderer::trim_memory(level);
}
