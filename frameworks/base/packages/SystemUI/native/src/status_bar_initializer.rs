// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/statusbar/core/StatusBarInitializer.kt
// Copyright (C) 2021 The Android Open Source Project

//! StatusBarInitializer and the collapsed fragment's original window binding.
use crate::{
    collapsed_status_bar_visibility::{CollapsedStatusBarInputs, CollapsedStatusBarVisibility},
    phone_status_bar_transitions::PhoneStatusBarTransitions,
    reference_component_providers::ReferenceSysUIProviders,
    status_bar_content_insets_provider::ids,
    status_bar_icon_controller::IconManager,
    status_bar_window_controller::StatusBarWindowController,
};
use native_fragment_client::{Fragment, FragmentCallbacks, FragmentController, FragmentOverrides};
use native_handler_runtime::{CallbackFailure, Handler};
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{MainValueFactory, View};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::{Arc, Weak}};

const TAG: &str = "CollapsedStatusBarFragment";
const NAME: &str = "com.android.systemui.statusbar.phone.fragment.CollapsedStatusBarFragment";

thread_local! {
    // Only the synchronous Fragment inflater invocation borrows this component.
    static INFLATING_COMPONENT: RefCell<Option<Weak<ReferenceSysUIProviders>>> = const { RefCell::new(None) };
}

pub(super) fn inflating_component() -> Result<Option<Arc<ReferenceSysUIProviders>>, CallbackFailure> {
    INFLATING_COMPONENT.with(|slot| slot.borrow().as_ref()
        .map(|component| component.upgrade().ok_or_else(null_pointer_failure)).transpose())
}

struct RestoreInflatingComponent(Option<Weak<ReferenceSysUIProviders>>);

impl Drop for RestoreInflatingComponent {
    fn drop(&mut self) {
        INFLATING_COMPONENT.with(|slot| slot.replace(self.0.take()));
    }
}

/// Consumer of the original FragmentHostManager's collapsed-view lifecycle.
pub trait OnStatusBarViewInitializedListener {
    /// Same inflated PhoneStatusBarView on the SystemUI MAIN Looper.
    fn on_status_bar_view_initialized(&self, view: &View, transitions: &Rc<PhoneStatusBarTransitions>)
        -> Result<(), CallbackFailure>;
    /// Releases the listener's fields while this fragment still owns its children.
    fn on_status_bar_view_destroyed(&self) -> Result<(), CallbackFailure>;
}

/// MAIN-owned fragment host for the actual StatusBarWindowView.
pub struct StatusBarInitializer {
    host: FragmentController,
    window: Arc<StatusBarWindowController>,
    component: Weak<ReferenceSysUIProviders>,
    values: MainValueFactory,
    creation_listeners: Rc<[Rc<dyn OnStatusBarViewInitializedListener>]>,
    inputs: Arc<dyn CollapsedStatusBarInputs>,
    display: i32,
}

impl StatusBarInitializer {
    /// Original FragmentHostManager creation for the status-bar window.
    /// # Safety
    /// Use the actual SystemUI MAIN Handler and Application value issuer.
    pub unsafe fn new(window: Arc<StatusBarWindowController>, component: &Arc<ReferenceSysUIProviders>,
        handler: &Handler, values: MainValueFactory,
        display: i32, inputs: Arc<dyn CollapsedStatusBarInputs>,
        creation_listeners: Vec<Rc<dyn OnStatusBarViewInitializedListener>>)
        -> Result<Self, CallbackFailure> {
        let host = unsafe { window.window_view().with_rooted(|root|
            FragmentController::create(root.view(), handler)) }?;
        host.attach_host()?;
        host.dispatch_create()?;
        host.dispatch_start()?;
        host.dispatch_resume()?;
        Ok(Self { host, window, component: Arc::downgrade(component), values, inputs, display,
            creation_listeners: creation_listeners.into() })
    }

    /// Original initializeStatusBar queues a replace against the actual status_bar_container.
    pub fn initialize_status_bar(&self) -> Result<(), CallbackFailure> {
        let fragment = CollapsedStatusBarFragment::new(self.values, self.component.clone(),
            self.display, self.inputs.clone(),
            self.creation_listeners.clone())?;
        let transaction = self.host.begin_transaction()?;
        let tag = TAG.encode_utf16().collect::<Vec<_>>();
        transaction.replace(ids::STATUS_BAR_CONTAINER as i32, &fragment, Some(&tag))?;
        transaction.commit()?;
        Ok(())
    }

    /// The original window controller used by CentralSurfaces.
    pub fn window_controller(&self) -> &Arc<StatusBarWindowController> { &self.window }

    /// Host teardown destroys the fragment view and releases its registrations.
    pub fn destroy(self) -> Result<(), CallbackFailure> {
        self.host.dispatch_pause()?;
        self.host.dispatch_stop()?;
        self.host.dispatch_destroy()
    }
}

struct CollapsedStatusBarFragment {
    component: Weak<ReferenceSysUIProviders>,
    initialized: Rc<[Rc<dyn OnStatusBarViewInitializedListener>]>,
    inputs: Arc<dyn CollapsedStatusBarInputs>,
    display: i32,
    visibility: RefCell<Option<Arc<CollapsedStatusBarVisibility>>>,
    transitions: RefCell<Option<Rc<PhoneStatusBarTransitions>>>,
    icon_manager: RefCell<Option<Arc<dyn IconManager>>>,
    notified_listeners: Cell<usize>,
}

impl CollapsedStatusBarFragment {
    fn new(values: MainValueFactory, component: Weak<ReferenceSysUIProviders>,
        display: i32, inputs: Arc<dyn CollapsedStatusBarInputs>,
        initialized: Rc<[Rc<dyn OnStatusBarViewInitializedListener>]>) -> Result<Fragment, CallbackFailure> {
        let fields = values.create_typed(Rc::new(Self {
            component, initialized, display, inputs, visibility: RefCell::new(None),
            transitions: RefCell::new(None), icon_manager: RefCell::new(None), notified_listeners: Cell::new(0),
        }))?;
        let name: Vec<u16> = NAME.encode_utf16().collect();
        let (fragment, _) = Fragment::new::<_, Self>(&name, fields)?;
        Ok(fragment)
    }

    unsafe fn attach_view(&self, view: &View) -> Result<(), CallbackFailure> {
        let attached = (|| {
            let component = self.component.upgrade().ok_or_else(null_pointer_failure)?;
            let window = component.status_bar_window_controller()?;
            let background = window.background_view()?.ok_or_else(null_pointer_failure)?;
            let transitions = PhoneStatusBarTransitions::new(view, background.view())?;
            self.transitions.replace(Some(transitions.clone()));
            let manager = component.attach_collapsed_status_icons(view)?;
            self.icon_manager.replace(Some(manager));
            let queue = component.command_queue()?;
            let visibility = CollapsedStatusBarVisibility::new(self.display, view, &queue,
                self.inputs.clone(), component.bouncer_icon_manager()?, &component.status_bar_state_controller()?)?;
            self.visibility.replace(Some(visibility));
            for (index, listener) in self.initialized.iter().enumerate() {
                // Include a partially bound listener in error cleanup.
                self.notified_listeners.set(index + 1);
                listener.on_status_bar_view_initialized(view, &transitions)?;
            }
            Ok(())
        })();
        if attached.is_err() {
            if let Err(cleanup) = unsafe { self.detach_view() } {
                native_log_output::warning_record(native_log_output::MAIN, TAG,
                    &format!("Could not release a partially created status bar: {cleanup}"));
            }
        }
        attached
    }

    unsafe fn detach_view(&self) -> Result<(), CallbackFailure> {
        let visibility = self.visibility.borrow_mut().take();
        let mut retired = visibility.map_or(Ok(()), |visibility| visibility.destroy_view());
        let manager = self.icon_manager.borrow_mut().take();
        if let (Some(manager), Some(component)) = (manager, self.component.upgrade()) {
            retired = retired.and(component.status_bar_icon_controller()
                .and_then(|controller| controller.remove_icon_group(&manager)));
        }
        let transitions = self.transitions.borrow_mut().take();
        retired = retired.and(transitions.map_or(Ok(()), |transitions| transitions.destroy()));
        let count = self.notified_listeners.replace(0);
        for listener in self.initialized[..count].iter() {
            retired = retired.and(listener.on_status_bar_view_destroyed());
        }
        retired
    }
}

impl FragmentOverrides<CollapsedStatusBarFragment> for CollapsedStatusBarFragment {
    const CALLBACKS: FragmentCallbacks<Self> = FragmentCallbacks {
        on_create_view: Some(|fields, _fragment, inflater, container, _saved| {
            let _scope = RestoreInflatingComponent(INFLATING_COMPONENT.with(|slot|
                slot.replace(Some(fields.component.clone()))));
            inflater.retain().inflate_with_attach(ids::STATUS_BAR, container, false).map(Some)
        }),
        on_view_created: Some(|fields, _fragment, view, _saved| unsafe { fields.attach_view(view) }),
        on_resume: Some(|fields, fragment, _saved| {
            fragment.super_on_resume()?;
            let visibility = fields.visibility.borrow().clone().ok_or_else(null_pointer_failure)?;
            visibility.resume()
        }),
        on_pause: Some(|fields, fragment, _saved| {
            fragment.super_on_pause()?;
            let visibility = fields.visibility.borrow().clone().ok_or_else(null_pointer_failure)?;
            visibility.pause();
            Ok(())
        }),
        on_destroy_view: Some(|fields, fragment, _saved| {
            fragment.super_on_destroy_view()?;
            unsafe { fields.detach_view() }
        }),
        ..FragmentCallbacks::INHERITED
    };
}
