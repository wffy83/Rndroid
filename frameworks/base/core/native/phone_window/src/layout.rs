// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PhoneWindow's original theme application and internal Decor hierarchy.
//! No WindowManager.addView, ViewRoot, Surface or first-frame work is performed here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{DecorResources, DecorView, PhoneWindow, window_unpaired};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{styleables as r, ThemedTypedArray};
use crate::native_view::{View, ViewGroup, ViewObject, ViewReference};
use std::sync::{Arc, Mutex, atomic::Ordering};

/// Exact framework-res IDs consumed by generateLayout/installDecor. These are
/// generated from the same framework-res; absent IDs are never treated as defaults.
pub struct WindowLayoutResources {
    /// R.color.navigation_bar_compatible.
    pub navigation_bar_compatible: u32,
    /// R.color.navigation_bar_default.
    pub navigation_bar_default: u32,
    /// R.bool.config_navBarDefaultTransparent.
    pub navigation_bar_default_transparent: u32,
    /// R.layout.screen_title_icons.
    pub screen_title_icons: u32,
    /// R.layout.screen_progress.
    pub screen_progress: u32,
    /// R.layout.screen_custom_title.
    pub screen_custom_title: u32,
    /// R.layout.screen_action_bar.
    pub screen_action_bar: u32,
    /// R.layout.screen_title.
    pub screen_title: u32,
    /// R.layout.screen_simple_overlay_action_mode.
    pub screen_simple_overlay_action_mode: u32,
    /// R.layout.screen_simple.
    pub screen_simple: u32,
    /// R.id.content, the original ID_ANDROID_CONTENT.
    pub content: i32,
    /// R.id.decor_content_parent.
    pub decor_content_parent: i32,
    /// R.id.title.
    pub title: i32,
    /// R.id.title_container.
    pub title_container: i32,
    /// R.transition.no_transition, compared as an original resource ID.
    pub no_transition: u32,
}

impl PhoneWindow {
    /// Original resource overload: install/remove content before inflating
    /// with this SAME content parent. The callback and explicit-content flag
    /// retain their normal-only suffix after inflation/insets succeeds.
    /// # Safety
    /// Same original Window/Context/component and hierarchy owner through factories.
    pub unsafe fn set_content_view_resource(&self, resource: u32) -> Result<(), CallbackFailure> {
        let content = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_parent.clone();
        if content.is_none() {
            self.install_decor(&framework_decor_resources(), &framework_layout_resources())?;
        } else if !self.window.has_feature(12) {
            content.expect("same previously-read non-null mContentParent").remove_all_views(None)?;
        }
        if self.window.has_feature(12) {
            return Err(window_unpaired("Scene.getSceneForLayout(contentParent, resource)/transitionTo"));
        }
        // Preserve the actual class selected by findViewById, including its LP
        // constructor. Never inflate(null) or reconstruct a base ViewGroup.
        let content = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_parent.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = content.view().reference()?;
        let _ = source.allocation()?;
        self.inflater.inflate(resource, Some(source), true, &crate::native_view::ConstructorResources::framework())?;
        content.view().request_apply_insets()?;
        self.window.dispatch_content_changed()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_parent_explicitly_set = true;
        Ok(())
    }

    /// Original PhoneWindow.setContentView(View) allocates plain MATCH_PARENT
    /// LayoutParams before dispatching the two-argument implementation.
    /// # Safety
    /// The same View/Window/component are live on their serialized calling owner.
    pub unsafe fn set_content_view(&self, view: Option<Arc<dyn ViewObject>>)
        -> Result<(), CallbackFailure> {
        self.set_content_view_with_params(view, Arc::new(crate::native_view::LayoutParams::new(-1, -1)))
    }

    /// Actual View overload, with feature checks only after installDecor crystalizes
    /// the theme. A callback failure leaves content/insets and the flag prefix intact.
    /// # Safety
    /// Invoke Views and the same Window.Callback on their original synchronous owner.
    pub unsafe fn set_content_view_with_params(&self, view: Option<Arc<dyn ViewObject>>,
        params: Arc<dyn crate::native_view::LayoutParamsObject>) -> Result<(), CallbackFailure> {
        let content = self.fields.lock().unwrap_or_else(|error| error.into_inner()).content_parent.clone();
        if content.is_none() {
            self.install_decor(&framework_decor_resources(), &framework_layout_resources())?;
        } else if !self.window.has_feature(12) {
            content.expect("same previously-read non-null mContentParent").remove_all_views(None)?;
        }
        let content = self.fields.lock().unwrap_or_else(|error| error.into_inner()).content_parent.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if self.window.has_feature(12) {
            let view = view.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            view.inherited_view().set_layout_params(Some(params))?;
            return Err(window_unpaired("Scene(contentParent, view)/transitionTo"));
        }
        content.add_view(view, -1, params)?;
        content.view().request_apply_insets()?;
        self.window.dispatch_content_changed()?;
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).content_parent_explicitly_set = true;
        Ok(())
    }

    /// Original Window.getDecorView, using this same product's generated framework IDs.
    /// # Safety
    /// Invoke on the original serialized View/component owner and retain its image.
    pub unsafe fn get_decor_view(&self)
        -> Result<ViewReference, CallbackFailure> {
        self.decor_view(&framework_decor_resources(), &framework_layout_resources())
    }

    /// PhoneWindow's actual feature override, including the no-title dominance
    /// before delegating to the original Window feature fields.
    pub fn request_feature(&self, feature: i32) -> Result<bool, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .content_parent_explicitly_set {
            return Err(window_android_runtime("requestFeature() must be called before adding content"));
        }
        let features = self.window.features();
        let new_features = features | 1_i32.wrapping_shl(feature as u32);
        // DEFAULT_FEATURES, CUSTOM_TITLE, CONTENT/ACTIVITY_TRANSITIONS, ACTION_MODE_OVERLAY.
        let custom_compatible = 0x41 | (1 << 7) | (1 << 12) | (1 << 13) | (1 << 10);
        if new_features & (1 << 7) != 0 && new_features & !custom_compatible != 0 {
            return Err(window_android_runtime("You cannot combine custom titles with other title features"));
        }
        if features & (1 << 1) != 0 && feature == 8 { return Ok(false); }
        if features & (1 << 8) != 0 && feature == 1 { self.window.remove_feature(8)?; }
        if feature == 5 {
            let context = self.context.upgrade().ok_or_else(||
                CallbackFailure::new(super::ReleasedPhoneWindowOwner))?;
            if context.has_watch_feature()? {
                return Err(window_android_runtime("You cannot use indeterminate progress on a watch."));
            }
        }
        self.window.request_feature(feature)
    }

    /// Original getter performs installDecor when either original guard is true,
    /// then returns an outward lease to that same hierarchy/component and image.
    /// # Safety
    /// Construct and access Views on their original serialized component owner.
    pub unsafe fn decor_view(&self, decor_ids: &DecorResources, ids: &WindowLayoutResources)
        -> Result<ViewReference, CallbackFailure> {
        let install = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.decor.is_none() || fields.force_decor_install
        };
        if install { self.install_decor(decor_ids, ids)?; }
        let decor = self.fields.lock().unwrap_or_else(|error| error.into_inner()).decor.clone()
            .expect("installDecor published its real Decor before later setup");
        decor.view().reference()
    }

    unsafe fn install_decor(&self, decor_ids: &DecorResources, ids: &WindowLayoutResources)
        -> Result<(), CallbackFailure> {
        // Original findViewById locals stay strong across all following
        // callbacks, including after a reentrant removal from this hierarchy.
        let mut sources: [Option<ViewReference>; 4] = [None, None, None, None];
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).force_decor_install = false;
        let existing = self.fields.lock().unwrap_or_else(|error| error.into_inner()).decor.clone();
        let decor = match existing {
            None => {
                let decor = self.generate_decor(-1, decor_ids)?;
                // Original mDecor assignment precedes both superclass initialization calls.
                self.store_view_member(super::PhoneViewStore::Decor(decor.clone()))?;
                decor.group().set_descendant_focusability(0x40000)?;
                decor.view().set_is_root_namespace(true);
                self.post_panel_invalidation()?;
                decor
            }
            Some(decor) => {
                let context = self.context.upgrade().ok_or_else(||
                    CallbackFailure::new(super::ReleasedPhoneWindowOwner))?;
                decor.set_window(&self.window, &context, &self.fields, self.payload_binding.get().cloned())?;
                decor
            }
        };
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).content_parent.is_some() {
            return Ok(());
        }
        let (content, content_source) = self.generate_layout(&decor, decor_ids, ids)?;
        sources[0] = Some(content_source);
        self.store_view_member(super::PhoneViewStore::Content(content.clone()))?;
        // Decor inherits ViewGroup: mark this SAME hierarchy through its
        // virtual recursive method, not only the superclass View field.
        decor.make_framework_optional_fits_system_windows()?;
        let allocation: Arc<dyn ViewObject> = decor.clone();
        sources[1] = View::find_view_by_id(&allocation, ids.decor_content_parent)?;
        if let Some(parent) = &sources[1] {
            let view = parent.allocation()?;
            let overlay = view.native_action_bar_overlay_layout()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .decor_content_parent.replace(parent.inward_binding());
            drop(retired);
            let toolbar = overlay.decor_toolbar()?;
            toolbar.set_callback(self.window.callback()?.map(|owner| owner.inward_binding()));
            if toolbar.title().is_none() {
                let title = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).title.clone();
                toolbar.set_window_title(title.map(crate::native_spannable::PlainText::from_owned))?;
            }
            let features = self.window.local_features();
            for feature in 0..=13 {
                if features & (1 << feature) != 0 { overlay.init_feature(feature)?; }
            }
            let options = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ui_options;
            overlay.set_ui_options(options)?;
            if !toolbar.has_icon() {
                toolbar.install_default_icon()?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_icon_fallback = true;
            }
            if !self.window.is_destroyed() && self.window.attributes().window_type.load(Ordering::Relaxed) != 3
                && self.panel(0)?.is_none_or(|panel| panel.menu().is_none()) {
                self.invalidate_panel(8)?;
            }
        } else {
            let title = View::find_view_by_id(&allocation, ids.title)?;
            sources[2] = title.clone();
            self.store_view_member(super::PhoneViewStore::Title(title.as_ref()
                .map(ViewReference::allocation).transpose()?))?;
            if let Some(title) = title {
                if self.window.local_features() & (1 << 1) != 0 {
                    let container = View::find_view_by_id(&allocation, ids.title_container)?;
                    sources[3] = container.clone();
                    container.unwrap_or(title).view().set_visibility(8)?;
                    content.view().set_foreground(None)?;
                } else {
                    return Err(window_unpaired("TextView.setText(mTitle)"));
                }
            }
        }
        let fallback = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .background_fallback_drawable.clone();
        if decor.original_background().is_none() && fallback.is_some() {
            return Err(window_unpaired("DecorView.setBackgroundFallback"));
        }
        if self.window.has_feature(13) {
            self.install_transitions(ids.no_transition)?;
        }
        Ok(())
    }

    unsafe fn generate_layout(&self, decor: &Arc<DecorView>, decor_ids: &DecorResources,
        ids: &WindowLayoutResources) -> Result<(Arc<ViewGroup>, ViewReference), CallbackFailure> {
        let context = self.context.upgrade().ok_or_else(||
            CallbackFailure::new(super::ReleasedPhoneWindowOwner))?;
        let mut content_source = None;
        let result = self.window.with_window_style(&context, |array| {
            let floating = array.get_boolean_classified(r::WINDOW_WINDOWISFLOATING, false)?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).is_floating = floating;
            let flags_to_update = (0x100 | 0x10000) & !self.window.forced_window_flags();
            if floating {
                self.window.set_layout(-2, -2)?;
                self.window.set_flags(0, flags_to_update)?;
            } else {
                self.window.set_flags(0x100 | 0x10000, flags_to_update)?;
                self.window.attributes().fit_insets_sides.store(0, Ordering::Relaxed);
                self.window.attributes().fit_insets_types.store(0, Ordering::Relaxed);
            }
            if array.get_boolean_classified(r::WINDOW_WINDOWNOTITLE, false)? {
                self.request_feature(1)?;
            } else if array.get_boolean_classified(r::WINDOW_WINDOWACTIONBAR, false)? {
                self.request_feature(8)?;
            }
            if array.get_boolean_classified(r::WINDOW_WINDOWACTIONBAROVERLAY, false)? {
                self.request_feature(9)?;
            }
            if array.get_boolean_classified(r::WINDOW_WINDOWACTIONMODEOVERLAY, false)? {
                self.request_feature(10)?;
            }
            for (index, flag) in [
                (r::WINDOW_WINDOWFULLSCREEN, 0x400),
                (r::WINDOW_WINDOWTRANSLUCENTSTATUS, 0x0400_0000),
                (r::WINDOW_WINDOWTRANSLUCENTNAVIGATION, 0x0800_0000),
                (r::WINDOW_WINDOWSHOWWALLPAPER, 0x0010_0000),
            ] {
                if array.get_boolean_classified(index, false)? {
                    self.window.set_flags(flag, flag & !self.window.forced_window_flags())?;
                }
            }
            // The fallback argument performs its own real ApplicationInfo query before
            // TypedArray.getBoolean, even if the attribute is present.
            let split_touch = array.get_boolean_classified(r::WINDOW_WINDOWENABLESPLITTOUCH,
                context.application_target_sdk()? >= 11)?;
            if split_touch { self.window.set_flags(0x0080_0000,
                0x0080_0000 & !self.window.forced_window_flags())?; }

            let (major, minor) = {
                let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                (fields.min_width_major.clone(), fields.min_width_minor.clone())
            };
            unsafe { crate::native_system_resources::styled_value(&array, r::WINDOW_WINDOWMINWIDTHMAJOR, &major) }?;
            unsafe { crate::native_system_resources::styled_value(&array, r::WINDOW_WINDOWMINWIDTHMINOR, &minor) }?;
            // DEBUG is the original compile-time false; neither coerceToString is evaluated.
            self.read_fixed_values(array)?;
            if array.get_boolean_classified(r::WINDOW_WINDOWCONTENTTRANSITIONS, false)? {
                self.request_feature(12)?;
            }
            if array.get_boolean_classified(r::WINDOW_WINDOWACTIVITYTRANSITIONS, false)? {
                self.request_feature(13)?;
            }
            let translucent = array.get_boolean_classified(r::WINDOW_WINDOWISTRANSLUCENT, false)?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).is_translucent = translucent;

            let target = context.application_target_sdk()?;
            if !self.fields.lock().unwrap_or_else(|error| error.into_inner()).forced_status_bar_color {
                let color = array.get_color(r::WINDOW_STATUSBARCOLOR, 0xff00_0000_u32 as i32)?;
                self.fields.lock().unwrap_or_else(|error| error.into_inner()).status_bar_color = color;
            }
            if !self.fields.lock().unwrap_or_else(|error| error.into_inner()).forced_navigation_bar_color {
                let compatible = context.context_color(ids.navigation_bar_compatible)?;
                let default = context.context_color(ids.navigation_bar_default)?;
                let color = array.get_color(r::WINDOW_NAVIGATIONBARCOLOR, default)?;
                let color = if color == default && !context.resources()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .boolean(ids.navigation_bar_default_transparent).map_err(resource_failure)? {
                    compatible
                } else { color };
                self.fields.lock().unwrap_or_else(|error| error.into_inner()).navigation_bar_color = color;
                let divider = array.get_color(r::WINDOW_NAVIGATIONBARDIVIDERCOLOR, 0)?;
                self.fields.lock().unwrap_or_else(|error| error.into_inner()).navigation_bar_divider_color = divider;
            }
            if target >= 29 {
                let status = array.get_boolean_classified(r::WINDOW_ENFORCESTATUSBARCONTRAST, false)?;
                self.fields.lock().unwrap_or_else(|error| error.into_inner()).ensure_status_bar_contrast = status;
                let navigation = array.get_boolean_classified(r::WINDOW_ENFORCENAVIGATIONBARCONTRAST, true)?;
                self.fields.lock().unwrap_or_else(|error| error.into_inner()).ensure_navigation_bar_contrast = navigation;
            }
            let params = self.window.attributes();
            if !floating {
                if target >= 21 && array.get_boolean_classified(r::WINDOW_WINDOWDRAWSSYSTEMBARBACKGROUNDS, false)? {
                    self.window.set_flags(i32::MIN, i32::MIN & !self.window.forced_window_flags())?;
                }
                if decor.force_window_draws_bar_backgrounds() {
                    params.private_flags.fetch_or(0x8000, Ordering::Relaxed);
                }
                params.private_flags.fetch_or(0x40, Ordering::Relaxed);
            }
            if array.get_boolean_classified(r::WINDOW_WINDOWNOMOVEANIMATION, false)? {
                params.private_flags.fetch_or(0x40, Ordering::Relaxed);
            }
            let visibility = decor.view().system_ui_visibility();
            let status = if array.get_boolean_classified(r::WINDOW_WINDOWLIGHTSTATUSBAR, false)? { 0x2000 } else { 0 };
            let navigation = if array.get_boolean_classified(r::WINDOW_WINDOWLIGHTNAVIGATIONBAR, false)? { 0x10 } else { 0 };
            decor.view().set_system_ui_visibility((visibility & !(0x2000 | 0x10)) | status | navigation)?;
            if array.has_value_classified(r::WINDOW_WINDOWLAYOUTINDISPLAYCUTOUTMODE)? {
                let mode = array.get_int(r::WINDOW_WINDOWLAYOUTINDISPLAYCUTOUTMODE, -1)?;
                if !(0..=3).contains(&mode) {
                    let string = array.get_string_units_classified(r::WINDOW_WINDOWLAYOUTINDISPLAYCUTOUTMODE)?
                        .unwrap_or_else(|| "null".to_utf16_vec());
                    let mut message: Vec<u16> = "Unknown windowLayoutInDisplayCutoutMode: ".to_utf16_vec();
                    message.extend(string);
                    return Err(native_throwable_sdk::unsupported_operation_message(Some(&message)));
                }
                params.layout_in_display_cutout_mode.store(mode, Ordering::Relaxed);
            }
            let always_read_close = self.fields.lock().unwrap_or_else(|error| error.into_inner()).always_read_close_on_touch;
            if (always_read_close || context.application_target_sdk()? >= 11)
                && array.get_boolean_classified(r::WINDOW_WINDOWCLOSEONTOUCHOUTSIDE, false)? {
                self.window.set_close_on_touch_outside_if_not_set(true);
            }
            if !self.window.has_soft_input_mode() {
                let mode = array.get_int(r::WINDOW_WINDOWSOFTINPUTMODE,
                    params.soft_input_mode.load(Ordering::Relaxed))?;
                params.soft_input_mode.store(mode, Ordering::Relaxed);
            }
            if array.get_boolean_classified(r::WINDOW_BACKGROUNDDIMENABLED, floating)? {
                if self.window.forced_window_flags() & 2 == 0 { params.flags.fetch_or(2, Ordering::Relaxed); }
                if !self.window.have_dim_amount() {
                    let amount = array.get_float_classified(r::WINDOW_BACKGROUNDDIMAMOUNT, 0.5)?;
                    *params.dim_amount.lock().unwrap_or_else(|error| error.into_inner()) = amount;
                }
            }
            if array.get_boolean_classified(r::WINDOW_WINDOWBLURBEHINDENABLED, false)? {
                if self.window.forced_window_flags() & 4 == 0 { params.flags.fetch_or(4, Ordering::Relaxed); }
                let radius = array.get_dimension_pixel_size(r::WINDOW_WINDOWBLURBEHINDRADIUS, 0)?;
                params.blur_behind_radius.store(radius, Ordering::Relaxed);
            }
            let radius = array.get_dimension_pixel_size(r::WINDOW_WINDOWBACKGROUNDBLURRADIUS, 0)?;
            self.set_background_blur_radius(decor, radius)?;
            if params.window_animations.load(Ordering::Relaxed) == 0 {
                let resource = array.get_resource_id_classified(r::WINDOW_WINDOWANIMATIONSTYLE, 0)?;
                params.window_animations.store(resource, Ordering::Relaxed);
            }
            if self.window.container().is_none() { self.read_top_level_style(array)?; }
            let features = self.window.local_features();
            let layout = self.select_layout(array, features, floating, ids)?;
            decor.start_changing();
            decor.on_resources_loaded(&self.inflater, layout, &decor_ids.view)?;
            let allocation: Arc<dyn ViewObject> = decor.clone();
            let content = View::find_view_by_id(&allocation, ids.content)?
                .ok_or_else(|| native_throwable_sdk::runtime_exception_message(Some(
                    &"Window couldn't find content container view".to_utf16_vec())))?;
            content_source = Some(content.clone());
            let group = content.allocation()?.inherited_group().ok_or_else(||
                window_unpaired("findViewById content ViewGroup class-cast"))?;
            if features & (1 << 5) != 0 {
                return Err(window_unpaired("getCircularProgressBar/setIndeterminate"));
            }
            if self.window.container().is_none() {
                let background = self.fields.lock().unwrap_or_else(|error| error.into_inner()).background_drawable.clone();
                decor.set_window_background(background)?;
                let frame = self.fields.lock().unwrap_or_else(|error| error.into_inner()).frame_resource;
                let frame = if frame != 0 {
                    context.context_drawable(frame)?.map(|drawable| Arc::new(Mutex::new(drawable)))
                } else { None };
                decor.set_window_frame(frame)?;
                let elevation = self.fields.lock().unwrap_or_else(|error| error.into_inner()).elevation;
                decor.view().set_elevation(elevation)?;
                let clip = self.fields.lock().unwrap_or_else(|error| error.into_inner()).clip_to_outline;
                decor.view().set_clip_to_outline(clip)?;
                let title = self.fields.lock().unwrap_or_else(|error| error.into_inner()).title.clone();
                if let Some(title) = title { self.set_title(Some(&title))?; }
                let color = {
                    let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                    if fields.title_color == 0 { fields.title_color = fields.text_color; }
                    fields.title_color
                };
                self.set_title_color(color)?;
            }
            decor.finish_changing()?;
            Ok((group, content))
        });
        result
    }

    fn read_fixed_values(&self, array: &ThemedTypedArray) -> Result<(), CallbackFailure> {
        for (index, slot) in [
            (r::WINDOW_WINDOWFIXEDWIDTHMAJOR, 0), (r::WINDOW_WINDOWFIXEDWIDTHMINOR, 1),
            (r::WINDOW_WINDOWFIXEDHEIGHTMAJOR, 2), (r::WINDOW_WINDOWFIXEDHEIGHTMINOR, 3),
        ] {
            if array.has_value_classified(index)? {
                let value = {
                    let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                    let field = match slot { 0 => &mut fields.fixed_width_major,
                        1 => &mut fields.fixed_width_minor, 2 => &mut fields.fixed_height_major,
                        _ => &mut fields.fixed_height_minor };
                    field.get_or_insert_with(|| Arc::new(Mutex::new(Default::default()))).clone()
                };
                unsafe { crate::native_system_resources::styled_value(array, index, &value) }?;
            }
        }
        Ok(())
    }

    fn read_top_level_style(&self, array: &ThemedTypedArray) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).background_drawable.is_none() {
            if self.fields.lock().unwrap_or_else(|error| error.into_inner()).frame_resource == 0 {
                let frame = array.get_resource_id_classified(r::WINDOW_WINDOWFRAME, 0)?;
                self.fields.lock().unwrap_or_else(|error| error.into_inner()).frame_resource = frame as u32;
            }
            if array.has_value_classified(r::WINDOW_WINDOWBACKGROUND)? {
                let background = crate::native_system_resources::styled_drawable(&array, r::WINDOW_WINDOWBACKGROUND)?
                    .map(|drawable| Arc::new(Mutex::new(drawable)));
                self.fields.lock().unwrap_or_else(|error| error.into_inner()).background_drawable = background;
            }
        }
        if array.has_value_classified(r::WINDOW_WINDOWBACKGROUNDFALLBACK)? {
            let fallback = crate::native_system_resources::styled_drawable(&array, r::WINDOW_WINDOWBACKGROUNDFALLBACK)?
                .map(|drawable| Arc::new(Mutex::new(drawable)));
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).background_fallback_drawable = fallback;
        }
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).load_elevation {
            let elevation = array.get_dimension_classified(r::WINDOW_WINDOWELEVATION, 0.0)?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).elevation = elevation;
        }
        let clip = array.get_boolean_classified(r::WINDOW_WINDOWCLIPTOOUTLINE, false)?;
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).clip_to_outline = clip;
        let color = array.get_color(r::WINDOW_TEXTCOLOR, 0)?;
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).text_color = color;
        Ok(())
    }

    fn select_layout(&self, array: &ThemedTypedArray, features: i32, floating: bool,
        ids: &WindowLayoutResources) -> Result<u32, CallbackFailure> {
        if features & ((1 << 3) | (1 << 4)) != 0 {
            if floating { return Err(window_unpaired("dialogTitleIconsDecorLayout Theme.resolveAttribute")); }
            self.window.remove_feature(8)?;
            Ok(ids.screen_title_icons)
        } else if features & ((1 << 2) | (1 << 5)) != 0 && features & (1 << 8) == 0 {
            Ok(ids.screen_progress)
        } else if features & (1 << 7) != 0 {
            if floating { return Err(window_unpaired("dialogCustomTitleDecorLayout Theme.resolveAttribute")); }
            self.window.remove_feature(8)?;
            Ok(ids.screen_custom_title)
        } else if features & (1 << 1) == 0 {
            if floating { Err(window_unpaired("dialogTitleDecorLayout Theme.resolveAttribute")) }
            else if features & (1 << 8) != 0 {
                Ok(array.get_resource_id_classified(r::WINDOW_WINDOWACTIONBARFULLSCREENDECORLAYOUT,
                    ids.screen_action_bar as i32)? as u32)
            } else { Ok(ids.screen_title) }
        } else if features & (1 << 10) != 0 { Ok(ids.screen_simple_overlay_action_mode) }
        else { Ok(ids.screen_simple) }
    }

    unsafe fn set_background_blur_radius(&self, decor: &DecorView, radius: i32)
        -> Result<(), CallbackFailure> {
        // Window.setBackgroundBlurRadius is the original empty superclass body.
        // The shared original class snapshot is read even for a zero radius.
        if decor.cross_window_blur_supported() {
            let radius = radius.max(0);
            let changed = {
                let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                if fields.background_blur_radius == radius { false }
                else { fields.background_blur_radius = radius; true }
            };
            if changed { decor.set_background_blur_radius(radius)?; }
        }
        Ok(())
    }
}

pub(super) fn framework_decor_resources() -> DecorResources {
    DecorResources {
        view: crate::native_view::ConstructorResources::framework(),
        show_interpolator: r::LINEAR_OUT_SLOW_IN,
        hide_interpolator: r::FAST_OUT_LINEAR_IN,
        bar_enter_exit_duration: r::DOCK_ENTER_EXIT_DURATION,
        force_window_draws_bar_backgrounds: r::CONFIG_FORCEWINDOWDRAWSSTATUSBARBACKGROUND,
        semi_transparent_bar_color: r::SYSTEM_BAR_BACKGROUND_SEMI_TRANSPARENT,
    }
}

fn framework_layout_resources() -> WindowLayoutResources {
    WindowLayoutResources {
        navigation_bar_compatible: r::NAVIGATION_BAR_COMPATIBLE,
        navigation_bar_default: r::NAVIGATION_BAR_DEFAULT,
        navigation_bar_default_transparent: r::CONFIG_NAVBARDEFAULTTRANSPARENT,
        screen_title_icons: r::SCREEN_TITLE_ICONS,
        screen_progress: r::SCREEN_PROGRESS,
        screen_custom_title: r::SCREEN_CUSTOM_TITLE,
        screen_action_bar: r::SCREEN_ACTION_BAR,
        screen_title: r::SCREEN_TITLE,
        screen_simple_overlay_action_mode: r::SCREEN_SIMPLE_OVERLAY_ACTION_MODE,
        screen_simple: r::SCREEN_SIMPLE,
        content: r::CONTENT as i32,
        decor_content_parent: r::DECOR_CONTENT_PARENT as i32,
        title: r::TITLE as i32,
        title_container: r::TITLE_CONTAINER as i32,
        no_transition: r::NO_TRANSITION,
    }
}

fn resource_failure(mut error: native_system_resources_client::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

fn window_android_runtime(message: &str) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    unsafe {
        extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
        let units = message.to_utf16_vec();
        let description = native_throwable_text_abi::Description::utf16(
            "android.util.AndroidRuntimeException", Some(&units))
            .with_catch_membership(native_throwable_text_abi::CatchMembership::Other)
            .with_parcel_exception_code(0);
        let data = leaf::native_throwable_leaf_create(description,
            native_stack_trace_capture());
        native_throwable_sdk::constructor_failure(ConstructorResult {
            reference: ThrowableReference { data,
                retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
                readout: BorrowedException { context: data, operations: LocalExceptionReadout { print_no_args: None,
                    describe: None, print_stack: Some(leaf::native_throwable_leaf_print),
                    leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
                    runtime_exception: true, java_error: false, thread_death: false,
                    unknown_host: false, dead_system: false,
                } },
            }, failure: std::ptr::null_mut(),
        })
    }
}
