// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Fragment.java
// Copyright (C) 2010 The Android Open Source Project

//! Original FragmentHostCallback/FragmentController/FragmentManagerImpl constructor state.
//! XML Fragment instances, lifecycle and child managers use their original live
//! collections. Non-selected transactions/Loader instances keep explicit boundaries.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::{CallbackFailure, Handler, Looper};
use std::sync::{Arc, Mutex, Weak};
pub mod object;
mod xml_manager;
mod transaction;
mod saved_state;
mod menu;
pub use transaction::BackStackRecord;
pub mod sdk_abi;
pub mod sdk_owner;
mod sdk_host;
pub(crate) use sdk_host::export_activity_manager;
mod r{include!(concat!(env!("OUT_DIR"),"/fragment_resource_ids.rs"));}

const NO_ACTIVITY: &[u16] = &[78, 111, 32, 97, 99, 116, 105, 118, 105, 116, 121];
const ALREADY_EXECUTING: &[u16] = &[70, 114, 97, 103, 109, 101, 110, 116, 77, 97, 110, 97, 103, 101, 114, 32, 105, 115, 32, 97, 108, 114, 101, 97, 100, 121, 32, 101, 120, 101, 99, 117, 116, 105, 110, 103, 32, 116, 114, 97, 110, 115, 97, 99, 116, 105, 111, 110, 115];
const WRONG_THREAD: &[u16] = &[77, 117, 115, 116, 32, 98, 101, 32, 99, 97, 108, 108, 101, 100, 32, 102, 114, 111, 109, 32, 109, 97, 105, 110, 32, 116, 104, 114, 101, 97, 100, 32, 111, 102, 32, 102, 114, 97, 103, 109, 101, 110, 116, 32, 104, 111, 115, 116];
const NULL_HOST: &[u16] = &[65, 116, 116, 101, 109, 112, 116, 32, 116, 111, 32, 105, 110, 118, 111, 107, 101, 32, 118, 105, 114, 116, 117, 97, 108, 32, 109, 101, 116, 104, 111, 100, 32, 39, 97, 110, 100, 114, 111, 105, 100, 46, 111, 115, 46, 72, 97, 110, 100, 108, 101, 114, 32, 97, 110, 100, 114, 111, 105, 100, 46, 97, 112, 112, 46, 70, 114, 97, 103, 109, 101, 110, 116, 72, 111, 115, 116, 67, 97, 108, 108, 98, 97, 99, 107, 46, 103, 101, 116, 72, 97, 110, 100, 108, 101, 114, 40, 41, 39, 32, 111, 110, 32, 97, 32, 110, 117, 108, 108, 32, 111, 98, 106, 101, 99, 116, 32, 114, 101, 102, 101, 114, 101, 110, 99, 101];

/// The constructor-owned manager; no external unrooted clone is exposed by this subset.
pub struct FragmentManager {
    state: Mutex<ManagerState>,
    factory: Arc<dyn crate::native_layout_inflater::Factory2Transport>,
    same: Weak<FragmentManager>,
}

/// Same original Activity.HostCallbacks virtuals, not another Activity authority.
pub trait ActivityHost:Send+Sync{
    /// Same Activity Context and active component source for synchronous inflation.
    fn context(&self)->Result<crate::native_view::object_abi::ConstructorContext,CallbackFailure>;
    /// Read this same Activity Context's application target SDK.
    fn target_sdk(&self)->Result<i32,CallbackFailure>;
    /// Original HostCallbacks.onGetLayoutInflater, including its target-SDK clone branch.
    /// # Safety
    /// Invoke on this Activity's original synchronous owner, retaining the same
    /// Activity/Window/Context and component sources through virtual calls and failure return.
    unsafe fn layout_inflater(&self)->Result<Arc<crate::native_layout_inflater::LayoutInflater>,CallbackFailure>;
    /// Delegate the XML name and Context to this Activity's actual Fragment constructor.
    /// # Safety
    /// Use the original XML construction owner with this invocation's Context and
    /// declaring component/code sources retained through callbacks and failing constructor return.
    unsafe fn instantiate_fragment(&self,name:&[u16],context:&crate::native_view::object_abi::ConstructorContext)
        ->Result<Arc<object::Fragment>,CallbackFailure>;
    /// Original Activity.onAttachFragment for this same Fragment, without manager registration.
    fn attach_fragment(&self,fragment:&Arc<object::Fragment>)->Result<(),CallbackFailure>;
    /// Original FragmentContainer lookup on the host's live view tree.
    fn find_container(&self, id: i32) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure>;
    /// Original host delegate to the Activity's options-menu invalidation.
    fn invalidate_options_menu(&self) -> Result<(), CallbackFailure>;
    /// Declaring View-state creators available to the Activity's original class loader.
    fn view_state_creator(&self) -> Option<&'static dyn crate::native_abs_saved_state::SavedStateCreator> { None }
}

#[allow(dead_code)] // Original fields retained; XML cold lifecycle does not read all.
struct ManagerState {
    pending_actions: Vec<transaction::PendingRecord>,
    executing_actions: bool,
    next_fragment_index: i32,
    active: Option<Arc<crate::native_sparse_array::ResidentSparseArray>>,
    added: Arc<native_core_oj::native_array_list::ArrayList>,
    back_stack: Option<Vec<native_application_abi::LocalFieldValue>>,
    created_menus: Vec<Arc<object::Fragment>>,
    back_stack_indices: Option<Vec<native_application_abi::LocalFieldValue>>,
    available_back_stack_indices: Option<Vec<i32>>,
    back_stack_change_listeners: Option<Vec<native_application_abi::LocalFieldValue>>,
    lifecycle_callbacks: Vec<(native_application_abi::LocalFieldValue, bool)>,
    current_state: i32,
    host: Option<Weak<dyn object::Host>>,
    container: Option<Weak<dyn object::Host>>,
    parent: Option<Weak<object::Fragment>>,
    primary_navigation: Option<native_application_abi::SharedReference>,
    need_menu_invalidate: bool,
    state_saved: bool,
    destroyed: bool,
    no_transactions_because: Option<String>,
    have_pending_deferred_start: bool,
    temporary_records: Option<Vec<native_application_abi::LocalFieldValue>>,
    temporary_is_pop: Option<Vec<bool>>,
    temporary_added: Option<Vec<native_application_abi::LocalFieldValue>>,
    state_bundle: Option<native_application_abi::SharedReference>,
    state_array: Option<native_application_abi::SharedReference>,
    postponed_transactions: Option<Vec<native_application_abi::LocalFieldValue>>,
    allow_old_reentrant_behavior: bool,
    saved_non_configuration: Option<Arc<FragmentNonConfiguration>>,
}

/// The original process-local FragmentManagerNonConfig retained across Activity relaunch.
/// Manager and host links on each retained Fragment remain weak.
pub struct FragmentNonConfiguration {
    retained: Vec<Arc<object::Fragment>>,
    children: Vec<Option<Arc<Self>>>,
}

impl FragmentNonConfiguration {
    fn mark_retaining(&self) {
        for fragment in &self.retained {
            fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .retaining = true;
        }
        for child in self.children.iter().flatten() {
            child.mark_retaining();
        }
    }
}

impl FragmentManager {
    fn new() -> Arc<Self> {
        Arc::new_cyclic(|same| Self {
            same: same.clone(),
            factory: Arc::new(xml_manager::Factory { manager: same.clone() }),
            state: Mutex::new(ManagerState {
            pending_actions: Vec::new(), executing_actions: false, next_fragment_index: 0,
            active: None, added: native_core_oj::native_array_list::ArrayList::new(), back_stack: None, created_menus: Vec::new(),
            back_stack_indices: None, available_back_stack_indices: None,
            back_stack_change_listeners: None, lifecycle_callbacks: Vec::new(),
            current_state: 0, host: None, container: None,
            parent: None, primary_navigation: None, need_menu_invalidate: false,
            state_saved: false, destroyed: false, no_transactions_because: None,
            have_pending_deferred_start: false, temporary_records: None,
            temporary_is_pop: None, temporary_added: None, state_bundle: None,
            state_array: None, postponed_transactions: None,
            allow_old_reentrant_behavior: false, saved_non_configuration: None,
        }) })
    }

    fn attach_activity_host<Host:ActivityHost+'static>(&self, host: &Arc<FragmentHostCallback<Host>>,
        target_sdk: impl FnOnce() -> Result<i32, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if state.host.is_some() {
                const MESSAGE: &[u16] = &[65, 108, 114, 101, 97, 100, 121, 32,
                    97, 116, 116, 97, 99, 104, 101, 100];
                return Err(native_throwable_sdk::illegal_state_message(Some(MESSAGE)));
            }
            // Original attachController assigns host/container/parent before getTargetSdk.
            // The actual HostCallbacks remains in this same controller, not a second owner.
            let original:Arc<dyn object::Host>=host.clone();
            state.host = Some(Arc::downgrade(&original));
            state.container = Some(Arc::downgrade(&original));
            state.parent = None;
        }
        let sdk = target_sdk()?;
        self.state.lock().unwrap_or_else(|error| error.into_inner())
            .allow_old_reentrant_behavior = sdk <= 25;
        Ok(())
    }

    /// Original recursive noteStateNotSaved over each current mAdded entry.
    pub fn note_state_not_saved(&self)->Result<(),CallbackFailure>{
        let (added, retired) = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.state_saved = false;
            (state.added.clone(), state.saved_non_configuration.take())
        };
        drop(retired);
        for index in 0..added.size(){
            if let Some(value)=added.get(index)?{
                unsafe{sdk_owner::inward_acquire(value.as_reference())?}.note_state_not_saved()?;
            }
        }
        Ok(())
    }

    /// Original ensureExecReady(true), followed by the host's pending actions.
    pub fn exec_pending_actions(&self) -> Result<bool, CallbackFailure> {
        let host = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if state.executing_actions {
                return Err(native_throwable_sdk::illegal_state_message(Some(ALREADY_EXECUTING)));
            }
            let Some(host) = &state.host else {
                return Err(native_throwable_sdk::null_pointer_message(Some(NULL_HOST)));
            };
            host.upgrade().ok_or_else(||loader_boundary("expired original FragmentHostCallback"))?
        };
        let host_queue = host.handler().queue();
        if !Looper::current_queue().map_or(false, |queue| queue.is_same_queue(&host_queue)) {
            return Err(native_throwable_sdk::illegal_state_message(Some(WRONG_THREAD)));
        }
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.temporary_records.is_none() {
                state.temporary_records = Some(Vec::new());
                state.temporary_is_pop = Some(Vec::new());
            }
        }
        self.execute_records()
    }

    fn dispatch_move_to_state(&self,next:i32)->Result<(),CallbackFailure>{
        let guarded={let mut fields=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let guarded=!fields.allow_old_reentrant_behavior;if guarded{fields.executing_actions=true;}guarded};
        let result=unsafe{self.move_state(next,false)};
        if guarded{self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).executing_actions=false;}
        result?;self.exec_pending_actions().map(|_|())
    }

    fn dispatch_unsaved(&self, next: i32) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(|error| error.into_inner()).state_saved = false;
        self.dispatch_move_to_state(next)
    }

    /// Original forward live mAdded traversal. No manager lock spans APP reentry.
    pub fn dispatch_trim_memory(&self, level:i32)->Result<(),CallbackFailure>{
        let added=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added.clone();
        let mut index=0;
        while index<added.size(){
            if let Some(fragment)=added.get(index)? {
                unsafe{sdk_owner::inward_acquire(fragment.as_reference())?}.perform_trim_memory(level)?;
            }
            index+=1;
        }
        Ok(())
    }
    fn dispatch_added_mode(&self, method: &'static str) -> Result<(), CallbackFailure> {
        // Original reverse traversal captures its initial size, but reads each
        // current element separately. No manager guard may span a Fragment call.
        let added=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added.clone();
        let count=added.size();
        for index in (0..count).rev(){
            let Some(fragment)=added.get(index)? else{continue};
            unsafe{sdk_owner::inward_acquire(fragment.as_reference())?}.dispatch_added_mode(method)?;
        }
        Ok(())
    }

    /// Original dispatch over the same mAdded collection, before Window/Activity.
    /// QsbFragment inherits the original base empty mode callback, followed by
    /// its actual child-manager traversal; no replacement callback is fabricated.
    pub fn dispatch_multi_window_mode_changed(&self, _mode: bool,
        _configuration: &crate::native_configuration::ConfigurationReference) -> Result<(), CallbackFailure> {
        self.dispatch_added_mode("Fragment.performMultiWindowModeChanged")
    }
    /// Same reverse live traversal for the original picture-in-picture callback.
    pub fn dispatch_picture_in_picture_mode_changed(&self, _mode: bool,
        _configuration: &crate::native_configuration::ConfigurationReference) -> Result<(), CallbackFailure> {
        self.dispatch_added_mode("Fragment.performPictureInPictureModeChanged")
    }

    fn dispatch_configuration_changed(&self, configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<(), CallbackFailure> {
        let added = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added.clone();
        let mut index = 0;
        while index < added.size() {
            if let Some(fragment) = added.get(index)? {
                unsafe { sdk_owner::inward_acquire(fragment.as_reference())? }
                    .perform_configuration_changed(configuration)?;
            }
            index += 1;
        }
        Ok(())
    }

    /// Original dispatchCreate clears stateSaved before moving to CREATED.
    pub fn dispatch_create(&self) -> Result<(), CallbackFailure> { self.dispatch_unsaved(1) }
    /// Original dispatchActivityCreated moves to ACTIVITY_CREATED.
    pub fn dispatch_activity_created(&self) -> Result<(), CallbackFailure> { self.dispatch_unsaved(2) }
    /// Original dispatchStart moves to STARTED.
    pub fn dispatch_start(&self) -> Result<(), CallbackFailure> { self.dispatch_unsaved(4) }
    /// Original dispatchResume moves to RESUMED.
    pub fn dispatch_resume(&self) -> Result<(), CallbackFailure> { self.dispatch_unsaved(5) }
    /// Original dispatchPause does not clear stateSaved.
    pub fn dispatch_pause(&self) -> Result<(), CallbackFailure> { self.dispatch_move_to_state(4) }
    /// Original dispatchStop does not clear stateSaved.
    pub fn dispatch_stop(&self) -> Result<(), CallbackFailure> { self.dispatch_move_to_state(3) }
    /// Original dispatchDestroyView moves to CREATED.
    pub fn dispatch_destroy_view(&self) -> Result<(), CallbackFailure> { self.dispatch_move_to_state(1) }
    /// Original destroyed=true, first exec, move/second exec, then host/container/parent=null.
    /// An earlier failure leaves its original already-assigned prefix intact.
    pub fn dispatch_destroy(&self) -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(|error| error.into_inner()).destroyed = true;
        self.exec_pending_actions()?;
        self.dispatch_move_to_state(0)?;
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.host = None;
        state.container = None;
        state.parent = None;
        Ok(())
    }
}

#[allow(dead_code)] // The actual host/animation fields remain owned for their later real consumers.
struct FragmentHostCallback<Host:ActivityHost+'static> {
    // Field initialization constructs FragmentManagerImpl before assigning the host fields.
    manager: Arc<FragmentManager>,
    activity: Host,
    handler: Handler,
    window_animations: i32,
    loaders: Mutex<LoaderState>,
}

struct LoaderState {
    // Original mAllLoaderManagers starts null and is allocated even for getLoaderManager
    // with create=false. Entries are actual LoaderManager references, never shadow IDs.
    all_loader_managers: Option<Vec<(Vec<u16>, native_application_abi::LocalFieldValue)>>,
    retain_loaders: bool,
    loader_manager: Option<native_application_abi::LocalFieldValue>,
    checked_for_loader_manager: bool,
    loaders_started: bool,
}

impl<Host:ActivityHost+'static> FragmentHostCallback<Host> {
    fn do_loader_start(&self) -> Result<(), CallbackFailure> {
        let mut fields = self.loaders.lock().unwrap_or_else(|error| error.into_inner());
        if fields.loaders_started { return Ok(()); }
        fields.loaders_started = true;
        if fields.loader_manager.is_some() {
            return Err(loader_boundary("LoaderManager.doStart"));
        } else if !fields.checked_for_loader_manager {
            // getLoaderManager("(root)", true, false) allocates the map before lookup,
            // including the genuine empty case. It does not create a root LoaderManager.
            let managers = fields.all_loader_managers.get_or_insert_with(Vec::new);
            if managers.iter().any(|(name, _)| name == &"(root)".to_utf16_vec()) {
                return Err(loader_boundary("LoaderManager root lookup/doStart"));
            }
        }
        fields.checked_for_loader_manager = true;
        Ok(())
    }

    fn do_loader_stop(&self, retain: bool) -> Result<(), CallbackFailure> {
        let mut fields = self.loaders.lock().unwrap_or_else(|error| error.into_inner());
        // These assignments/returns are deliberately in this order: a null manager leaves
        // mLoadersStarted unchanged, even though the map was allocated during onStart.
        fields.retain_loaders = retain;
        if fields.loader_manager.is_none() { return Ok(()); }
        if !fields.loaders_started { return Ok(()); }
        fields.loaders_started = false;
        Err(loader_boundary(if retain { "LoaderManager.doRetain" } else { "LoaderManager.doStop" }))
    }

    fn do_loader_destroy(&self) -> Result<(), CallbackFailure> {
        if self.loaders.lock().unwrap_or_else(|error| error.into_inner())
            .loader_manager.is_none() { return Ok(()); }
        Err(loader_boundary("LoaderManager.doDestroy"))
    }

    fn report_loader_start(&self) -> Result<(), CallbackFailure> {
        let fields = self.loaders.lock().unwrap_or_else(|error| error.into_inner());
        if fields.all_loader_managers.as_ref().map_or(true, Vec::is_empty) { return Ok(()); }
        // The original snapshots valueAt(N-1..0) before finishRetain/doReportStart. This
        // selected constructor subset has no producer for non-empty LoaderManagers yet.
        Err(loader_boundary("LoaderManager.finishRetain/doReportStart"))
    }
}

#[derive(Debug)]
struct LoaderBoundary(&'static str);
impl std::fmt::Display for LoaderBoundary {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Native Fragment lifecycle lacks the actual {} receiver", self.0)
    }
}
impl std::error::Error for LoaderBoundary {}
fn loader_boundary(method: &'static str) -> CallbackFailure {
    CallbackFailure::new(LoaderBoundary(method))
}

/// One controller bound to Activity's same HostCallbacks and original Handler identity.
pub struct FragmentController<Host:ActivityHost+'static> {
    host: Arc<FragmentHostCallback<Host>>,
}

impl<Host:ActivityHost+'static> FragmentController<Host> {
    /// New HostCallbacks(Activity.this), then createController, without attaching the manager.
    pub fn new_for_activity(activity: Host, handler: &Handler) -> Self {
        let manager = FragmentManager::new();
        let host = Arc::new(FragmentHostCallback { manager, activity, handler: handler.clone(),
            window_animations: 0, loaders: Mutex::new(LoaderState {
                all_loader_managers: None, retain_loaders: false,
                loader_manager: None, checked_for_loader_manager: false,
                loaders_started: false }) });
        Self { host }
    }

    /// Original attachHost(null): target-SDK lookup occurs after the host fields are assigned.
    pub fn attach_activity_host(&self, target_sdk: impl FnOnce() -> Result<i32, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.host.manager.attach_activity_host(&self.host, target_sdk)
    }

    /// Borrowed getFragmentManager; this subset never exports a manager without its Activity root.
    pub fn manager(&self) -> &Arc<FragmentManager> { &self.host.manager }
    /// Original saveAllState on this same FragmentManager and its original collection.
    pub fn save_all_state(&self) -> Result<Option<crate::native_bundle_object::Parcelable>, CallbackFailure> {
        self.host.manager.save_all_state()
    }

    /// Resolves the original Parcelable from this Bundle and restores it into this Manager.
    pub fn restore_all_state(&self, state: &crate::native_bundle_object::BundleReference,
        non_config: Option<&FragmentNonConfiguration>) -> Result<(), CallbackFailure> {
        self.host.manager.restore_all_state(state, non_config)
    }

    /// The host borrows the exact Handler created before FragmentController construction.
    pub fn handler(&self) -> &Handler { &self.host.handler }

    /// Clears the original manager's saved-state flag.
    pub fn note_state_not_saved(&self)->Result<(),CallbackFailure> { self.host.manager.note_state_not_saved() }
    /// Executes the same manager's pending actions.
    pub fn exec_pending_actions(&self) -> Result<bool, CallbackFailure> {
        self.host.manager.exec_pending_actions()
    }
    /// Dispatches the original created-state transition.
    pub fn dispatch_create(&self) -> Result<(), CallbackFailure> { self.host.manager.dispatch_create() }
    /// Dispatches the original activity-created transition.
    pub fn dispatch_activity_created(&self) -> Result<(), CallbackFailure> {
        self.host.manager.dispatch_activity_created()
    }
    /// Original Activity -> FragmentController -> same FragmentManager trim dispatch.
    pub fn dispatch_trim_memory(&self,level:i32)->Result<(),CallbackFailure>{
        self.host.manager.dispatch_trim_memory(level)
    }
    /// Dispatches the original started-state transition.
    pub fn dispatch_start(&self) -> Result<(), CallbackFailure> { self.host.manager.dispatch_start() }
    /// Dispatches the original resumed-state transition.
    pub fn dispatch_resume(&self) -> Result<(), CallbackFailure> { self.host.manager.dispatch_resume() }
    /// Dispatches the original paused-state transition.
    pub fn dispatch_pause(&self) -> Result<(), CallbackFailure> { self.host.manager.dispatch_pause() }
    /// Dispatches the original stopped-state transition.
    pub fn dispatch_stop(&self) -> Result<(), CallbackFailure> { self.host.manager.dispatch_stop() }
    /// Dispatches the original destroyed-state transition.
    pub fn dispatch_destroy(&self) -> Result<(), CallbackFailure> { self.host.manager.dispatch_destroy() }
    /// Starts this same host's retained LoaderManager lifecycle.
    pub fn do_loader_start(&self) -> Result<(), CallbackFailure> { self.host.do_loader_start() }
    /// Stops or retains this same host's LoaderManager at the original call.
    pub fn do_loader_stop(&self, retain: bool) -> Result<(), CallbackFailure> {
        self.host.do_loader_stop(retain)
    }
    /// Destroys the host's original LoaderManager when present.
    pub fn do_loader_destroy(&self) -> Result<(), CallbackFailure> { self.host.do_loader_destroy() }
    /// Reports the original loader-start completion.
    pub fn report_loader_start(&self) -> Result<(), CallbackFailure> { self.host.report_loader_start() }

    /// Retains the stopped Activity's original fragment/loader state before local recreation.
    pub fn retain_non_configuration(&self)
        -> Result<Option<Arc<FragmentNonConfiguration>>, CallbackFailure>
    {
        let retained = self.host.manager.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .saved_non_configuration.clone();
        if let Some(retained) = &retained {
            retained.mark_retaining();
        }
        self.host.do_loader_start()?;
        self.host.do_loader_stop(true)?;
        let fields = self.host.loaders.lock().unwrap_or_else(|error| error.into_inner());
        if fields.all_loader_managers.as_ref().is_some_and(|loaders| !loaders.is_empty()) {
            return Err(loader_boundary("FragmentHostCallback.retainLoaderNonConfig with active loaders"));
        }
        Ok(retained)
    }

    /// Forwards to this controller's same constructor-owned FragmentManager.
    pub fn dispatch_multi_window_mode_changed(&self, mode: bool,
        configuration: &crate::native_configuration::ConfigurationReference) -> Result<(), CallbackFailure> {
        self.host.manager.dispatch_multi_window_mode_changed(mode, configuration)
    }
    /// Forwards picture-in-picture dispatch without replacing the manager or list.
    pub fn dispatch_picture_in_picture_mode_changed(&self, mode: bool,
        configuration: &crate::native_configuration::ConfigurationReference) -> Result<(), CallbackFailure> {
        self.host.manager.dispatch_picture_in_picture_mode_changed(mode, configuration)
    }

    /// Delivers the original configuration to this host's current added Fragments.
    pub fn dispatch_configuration_changed(&self, configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<(), CallbackFailure> {
        self.host.manager.dispatch_configuration_changed(configuration)
    }
}
