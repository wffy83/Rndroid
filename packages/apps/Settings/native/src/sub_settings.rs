// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/apps/Settings/src/com/android/settings/SubSettings.java
// Copyright (C) 2011 The Android Open Source Project

//! Original com.android.settings.SubSettings: SettingsBaseActivity.onCreate's collapsing
//! toolbar content, SettingsActivity.createUiFromIntent and the DashboardFragment page named
//! by EXTRA_SHOW_FRAGMENT.
//!
//! Local deviation (BACKLOG): the shared-axis window transitions are not ported.
use crate::homepage_activity::HomepageInflationResident;
use crate::homepage_resources as r;
use crate::homepage_views::{self, AppBarScrollCoordinator, CollapsingToolbarLayout};
use crate::preference_screen::{self, MountedPage};
use crate::sub_controllers::ControllerContext;
use crate::sub_setting_launcher::EXTRA_SHOW_FRAGMENT;
use native_activity_client::Activity;
use native_handler_runtime::CallbackFailure;
use native_settings_app_sdk::NativeAppContextSettingsClient;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{ConstructorContext, ViewResult};
use std::{cell::RefCell, rc::{Rc, Weak}, sync::Arc};

const TAG: &str = "SubSettings";

fn log(message: &str) {
    let tag: Vec<u16> = TAG.encode_utf16().collect();
    let message: Vec<u16> = message.encode_utf16().collect();
    let _ = native_log_output::println(3, Some(&tag), Some(&message));
}

/// The real derived SubSettings allocation.
pub struct SubSettings {
    base: Activity,
    self_weak: Weak<Self>,
    scroll_coordinator: Arc<AppBarScrollCoordinator>,
    page: RefCell<Option<MountedPage>>,
}

impl SubSettings {
    /// Original constructor: calls the Activity base constructor once.
    pub fn new() -> Result<Rc<Self>, CallbackFailure> {
        let base = Activity::new()?;
        Ok(Rc::new_cyclic(|this| Self { base, self_weak: this.clone(),
            scroll_coordinator: AppBarScrollCoordinator::new(), page: RefCell::new(None) }))
    }

    /// CollapsingToolbarDelegate sends the title to the collapsing layout when present.
    fn set_title(&self, root: &native_view_client::View, title: &str) -> Result<(), CallbackFailure> {
        let title: Vec<u16> = title.encode_utf16().collect();
        if let Some(collapsing) = root.find_view_by_id(r::ID_COLLAPSING_TOOLBAR as i32)? {
            CollapsingToolbarLayout::set_title(collapsing.view(), &title)?;
        } else {
            let sequence = native_spannable_client::CharSequence::new_spannable_string(&title)?;
            self.base.set_title(Some(&sequence))?;
        }
        Ok(())
    }
}

impl SubSettings {
    pub(crate) fn base(&self) -> &Activity { &self.base }
    pub(crate) fn weak(&self) -> Weak<Self> { self.self_weak.clone() }
    pub(crate) fn inflation_resident(&self) -> Arc<HomepageInflationResident> {
        Arc::new(HomepageInflationResident::new(self.scroll_coordinator.clone()))
    }
    pub(crate) fn create_declared_view(&self, name: &[u16], context: &ConstructorContext,
        attributes: &XmlParserSdkView) -> Result<Option<ViewResult>, CallbackFailure> {
        homepage_views::create_declared_view(name, context, attributes, &self.scroll_coordinator)
    }

    pub(crate) fn on_create(&self) -> Result<(), CallbackFailure> {
        // SettingsActivity.onCreate: getMetaData/two-pane deep link do not apply to SubSettings.
        log("Starting onCreate");
        // SettingsBaseActivity.onCreate: isToolbarEnabled() outside setup wizard.
        let intent = self.base.intent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let setup = intent.get_boolean_extra("isSetupFlow", false)?;
        let inflater = self.base.layout_inflater()?;
        let layout = if setup { r::LAYOUT_SETTINGS_BASE_LAYOUT } else { r::LAYOUT_COLLAPSING_TOOLBAR_BASE_LAYOUT };
        let root = inflater.inflate(layout, None)?;
        self.base.set_content_view(Some(root.view()))?;
        // SettingsActivity.createUiFromIntent: getInitialFragmentName(intent).
        let toolbar = root.view().find_view_by_id(r::ID_ACTION_BAR as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if setup {
            toolbar.view().set_visibility(8)?;
        } else {
            self.base.set_action_bar(Some(toolbar.view()))?;
            if let Some(bar) = self.base.action_bar()? {
                bar.set_display_home_as_up_enabled(true)?;
                bar.set_home_button_enabled(true)?;
                bar.set_display_show_title_enabled(true)?;
            }
        }
        let fragment = intent.get_string_extra(Some(EXTRA_SHOW_FRAGMENT))?.map(|name| String::from_utf16_lossy(&name));
        // setContentView(R.layout.settings_main_prefs): SettingsBaseActivity's override inflates
        // into R.id.content_frame after removing its views.
        let content_frame = root.view().find_view_by_id(r::ID_CONTENT_FRAME as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        content_frame.view().remove_all_views()?;
        inflater.inflate_with_attach(r::LAYOUT_SETTINGS_MAIN_PREFS, Some(content_frame.view()), true)?;
        // launchSettingFragment: a SubSettings intent always names its fragment.
        let Some(fragment) = fragment else {
            let uri = intent.to_uri(0).map(|uri| String::from_utf16_lossy(&uri)).unwrap_or_default();
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("SubSettings started without EXTRA_SHOW_FRAGMENT: {uri}").encode_utf16().collect::<Vec<_>>())));
        };
        // SubSettings.isValidFragment logs and accepts every fragment.
        log(&format!("Launching fragment {fragment}"));
        log(&format!("Switching to fragment {fragment}"));
        let definition = preference_screen::page_definition(&fragment).ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                format!("Settings fragment {fragment} is not ported"))))?;
        let main_content = root.view().find_view_by_id(r::ID_MAIN_CONTENT as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = self.base.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let settings = self.base.content_resolver().ok().and_then(|resolver|
            NativeAppContextSettingsClient::from_resolver_client(resolver, 0).ok());
        let ctx = ControllerContext { activity: &self.base, resources: &resources, settings: settings.as_ref() };
        let model = preference_screen::parse(&resources, definition.xml, &ctx)?;
        // InstrumentedPreferenceFragment.updateActivityTitleWithScreenTitle.
        if let Some(title) = model.title().filter(|title| !title.is_empty()).map(str::to_owned) {
            self.set_title(root.view(), &title)?;
        }
        let context = self.base.constructor_context()?;
        let mounted = preference_screen::mount(self, &context, &inflater, main_content.view(),
            &definition, model, self.scroll_coordinator.clone(), settings)?;
        log("Executed frag manager pendingTransactions");
        *self.page.borrow_mut() = Some(mounted);
        Ok(())
    }
    pub(crate) fn on_start(&self) -> Result<(), CallbackFailure> { self.base.on_start() }
    pub(crate) fn on_resume(&self) -> Result<(), CallbackFailure> {
        self.base.on_resume()?;
        if let Some(page) = self.page.borrow().as_ref() {
            page.refresh(&self.base)?;
        }
        Ok(())
    }
    pub(crate) fn on_pause(&self) -> Result<(), CallbackFailure> { self.base.on_pause() }
    pub(crate) fn on_stop(&self) -> Result<(), CallbackFailure> { self.base.on_stop() }
    pub(crate) fn on_destroy(&self) -> Result<(), CallbackFailure> {
        self.page.borrow_mut().take();
        self.base.on_destroy()
    }
    pub(crate) fn on_new_intent(&self, _intent: &native_intent_sdk::Intent) -> Result<(), CallbackFailure> { Ok(()) }

    pub(crate) fn navigate_up(&self) -> Result<bool, CallbackFailure> {
        if !self.base.on_navigate_up()? { self.base.finish_after_transition()?; }
        Ok(true)
    }
}
