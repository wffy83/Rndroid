// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.settings.homepage.SettingsHomepageActivity implementation.
use crate::{
    homepage_resources as r,
    homepage_views::{self, AppBarScrollCoordinator},
    top_level_settings::TopLevelSettings,
};
use native_activity_client::Activity;
use native_context_sdk::WindowInsets;
use native_handler_runtime::CallbackFailure;
use native_settings_app_sdk::NativeAppContextSettingsClient;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::object_abi::WindowInsetsValue;
use native_view_client::toolbar::Toolbar;
use native_view_client::{ConstructorContext, InsetsAction, ScopedViewResult, ViewResult};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::Arc,
};

const TAG: &str = "SettingsHomepageActivity";
const SYSTEM_BARS_TYPE_MASK: i32 = 1 | 2 | 4; // STATUS_BARS | NAVIGATION_BARS | CAPTION_BAR
const SYSTEM_FLAG_HIDE_NON_SYSTEM_OVERLAY_WINDOWS: i32 = 0x0008_0000;
const IMPORTANT_FOR_ACCESSIBILITY_NO: i32 = 2;

/// The real derived SettingsHomepageActivity allocation.
pub struct SettingsHomepageActivity {
    pub(crate) base: Activity,
    self_weak: Weak<Self>,
    scroll_coordinator: Arc<AppBarScrollCoordinator>,
    top_level: RefCell<Option<TopLevelSettings>>,
    settings_client: RefCell<Option<NativeAppContextSettingsClient>>,
}

/// Resident Arc metadata used by Framework's ActivityInflationCallbacks for declared XML Views.
pub struct HomepageInflationResident {
    scroll_coordinator: Arc<AppBarScrollCoordinator>,
}

impl HomepageInflationResident {
    /// The same declared-View support bound to one Activity's app-bar scroll coordination.
    pub fn new(scroll_coordinator: Arc<AppBarScrollCoordinator>) -> Self { Self { scroll_coordinator } }

    pub fn create_declared_view(
        &self,
        name: &[u16],
        context: &ConstructorContext,
        attributes: &XmlParserSdkView,
    ) -> Result<Option<ViewResult>, CallbackFailure> {
        homepage_views::create_declared_view(name, context, attributes, &self.scroll_coordinator)
    }
}

impl SettingsHomepageActivity {
    /// Original constructor: calls Activity() base constructor once.
    pub fn new() -> Result<Rc<Self>, CallbackFailure> {
        let base = Activity::new()?;
        Ok(Rc::new_cyclic(|this| Self {
            base,
            self_weak: this.clone(),
            scroll_coordinator: AppBarScrollCoordinator::new(),
            top_level: RefCell::new(None),
            settings_client: RefCell::new(None),
        }))
    }

    pub(crate) fn weak(&self) -> Weak<Self> { self.self_weak.clone() }

    pub fn inflation_resident(&self) -> Arc<HomepageInflationResident> {
        Arc::new(HomepageInflationResident {
            scroll_coordinator: self.scroll_coordinator.clone(),
        })
    }

    pub fn create_declared_view(
        &self,
        name: &[u16],
        context: &ConstructorContext,
        attributes: &XmlParserSdkView,
    ) -> Result<Option<ViewResult>, CallbackFailure> {
        homepage_views::create_declared_view(name, context, attributes, &self.scroll_coordinator)
    }

    pub(crate) fn on_create(&self, restoring: bool) -> Result<(), CallbackFailure> {
        // 1. setupEdgeToEdge()
        self.setup_edge_to_edge()?;

        // 2. setContentView(R.layout.settings_homepage_container)
        let inflater = self.base.layout_inflater()?;
        let root = inflater.inflate(r::LAYOUT_SETTINGS_HOMEPAGE_CONTAINER, None)?;
        self.base.set_content_view(Some(root.view()))?;

        // 3. updateAppBarMinHeight()
        self.update_app_bar_min_height(root.view())?;

        // 4. initHomepageContainer()
        if let Some(container) = root.view().find_view_by_id(r::ID_HOMEPAGE_CONTAINER as i32)? {
            container.view().set_focusable_in_touch_mode(true)?;
            let _ = container.view().request_focus()?;
        }

        // Prepare shared SettingsProvider client for device_provisioned & controller reads.
        let settings_client = self.init_settings_client();

        // 5. initSearchBarView()
        self.init_search_bar_view(root.view(), settings_client.as_ref())?;

        // 6. Mount TopLevelSettings into R.id.main_content
        if let Some(main_content) = root.view().find_view_by_id(r::ID_MAIN_CONTENT as i32)? {
            let ctor_ctx = self.base.constructor_context()?;
            let top_level = TopLevelSettings::mount(
                self,
                &ctor_ctx,
                &inflater,
                main_content.view(),
                settings_client.as_ref(),
                restoring,
            )?;
            *self.top_level.borrow_mut() = Some(top_level);
        }

        *self.settings_client.borrow_mut() = settings_client;
        Ok(())
    }

    fn init_settings_client(&self) -> Option<NativeAppContextSettingsClient> {
        let resolver = self.base.content_resolver().ok()?;
        NativeAppContextSettingsClient::from_resolver_client(resolver, 0).ok()
    }

    fn setup_edge_to_edge(&self) -> Result<(), CallbackFailure> {
        if let Some(window) = self.base.window()? {
            window.set_decor_fits_system_windows(false)?;
            let decor = window.decor_view()?;
            if let Some(content) = decor.find_view_by_id(r::ANDROID_ID_CONTENT)? {
                content.view().set_insets_action(Some(Rc::new(EdgeToEdgeInsets)))?;
            }
        }
        Ok(())
    }

    fn update_app_bar_min_height(&self, root: &native_view_client::View) -> Result<(), CallbackFailure> {
        let Some(resources) = self.base.resources()? else {
            return Ok(());
        };
        let search_bar_h = resources
            .dimension(r::DIMEN_SEARCH_BAR_HEIGHT)
            .unwrap_or(0);
        let margin = resources
            .dimension(r::DIMEN_SEARCH_BAR_MARGIN)
            .unwrap_or(0);
        if let Some(app_bar_container) = root.find_view_by_id(r::ID_APP_BAR_CONTAINER as i32)? {
            app_bar_container.view().set_minimum_height(search_bar_h + margin * 2)?;
        }
        Ok(())
    }

    fn init_search_bar_view(
        &self,
        root: &native_view_client::View,
        settings_client: Option<&NativeAppContextSettingsClient>,
    ) -> Result<(), CallbackFailure> {
        let Some(toolbar) = root.find_view_by_id(r::ID_SEARCH_ACTION_BAR as i32)? else {
            return Ok(());
        };
        let provisioned = settings_client
            .and_then(|s| s.global_int("device_provisioned", 1).ok())
            .map_or(true, |v| v != 0);
        if !provisioned {
            if let Some(parent) = toolbar.view().parent()? {
                if let Some(parent_view) = parent.as_view()? {
                    parent_view.view().set_visibility(8)?; // GONE
                }
            }
            return Ok(());
        }

        // Exact AOSP SearchFeatureProvider.initSearchToolbar:
        // Make navigation icon non-clickable and remove its background ripple so the card handles clicks.
        if let Some(nav_view) = Toolbar::navigation_view(toolbar.view())? {
            nav_view.view().set_clickable(false)?;
            nav_view.view().set_important_for_accessibility(IMPORTANT_FOR_ACCESSIBILITY_NO)?;
            nav_view.view().set_background(None)?;
        }

        let listener = native_view_client::ClickListener::new(std::rc::Rc::new(SearchClick));
        toolbar.view().set_click_listener(Some(&listener))?;
        Ok(())
    }

    pub fn on_start(&self) -> Result<(), CallbackFailure> {
        self.base.on_start()?;
        // HideNonSystemOverlayMixin.onStart
        if let Some(window) = self.base.window()? {
            let _ = window.add_private_flags(SYSTEM_FLAG_HIDE_NON_SYSTEM_OVERLAY_WINDOWS);
        }
        Ok(())
    }

    pub fn on_resume(&self) -> Result<(), CallbackFailure> {
        self.base.on_resume()?;
        if let Some(top_level) = self.top_level.borrow().as_ref() {
            let settings = self.settings_client.borrow();
            top_level.resume(&self.base, settings.as_ref())?;
        }
        Ok(())
    }

    pub fn on_pause(&self) -> Result<(), CallbackFailure> {
        self.base.on_pause()
    }

    pub fn on_stop(&self) -> Result<(), CallbackFailure> {
        self.base.on_stop()
    }

    pub fn on_destroy(&self) -> Result<(), CallbackFailure> {
        self.top_level.borrow_mut().take();
        self.settings_client.borrow_mut().take();
        self.base.on_destroy()
    }

    pub(crate) fn on_new_intent(&self, _intent: &native_intent_sdk::Intent) -> Result<(), CallbackFailure> {
        Ok(())
    }
}

struct EdgeToEdgeInsets;

impl InsetsAction for EdgeToEdgeInsets {
    fn apply(&self, view: &ScopedViewResult<'_>, insets: Option<&WindowInsetsValue>)
        -> Result<Option<WindowInsetsValue>, CallbackFailure> {
        if let Some(insets) = insets {
            let insets = WindowInsets::borrowed(insets);
            if let Ok(bars) = insets.get_insets(SYSTEM_BARS_TYPE_MASK) {
                view.view().set_padding(bars.values())?;
            }
        }
        Ok(Some(WindowInsets::consumed().into_value()))
    }
}

struct SearchClick;

impl native_view_client::ClickAction for SearchClick {
    fn click(&self, _view: &native_view_client::ScopedViewResult<'_>) -> Result<(), CallbackFailure> {
        let msg: Vec<u16> = "Search bar clicked (SettingsIntelligence search UI not yet ported)"
            .encode_utf16().collect();
        let tag: Vec<u16> = TAG.encode_utf16().collect();
        let _ = native_log_output::println(4, Some(&tag), Some(&msg));
        Ok(())
    }
}
