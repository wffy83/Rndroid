// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Framework NavigationBarController and Window.DecorCallback.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use crate::native_abstract_input_method_service::navigation_bar_frame::{self, NavigationBarFrame};
use crate::native_abstract_input_method_service::service::InputMethodService;
use crate::native_abstract_input_method_service::soft_input_window::SoftInputWindowReference;
use native_application_abi::SourceLease;
use native_handler_runtime::{CallbackFailure, CallbackToken};
use native_throwable_sdk::null_pointer_failure;
use crate::native_value_animator::{AnimatorUpdateListener, ValueAnimator};
use crate::native_view::{LayoutParamsObject, QueuedActionRoot, QueuedViewAction, ViewReference};
use crate::native_window::WindowDecorCallback;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;
const GRAVITY_BOTTOM: i32 = 80;
const MATCH_PARENT: i32 = -1;
const SYSTEM_BARS: i32 = 1 | 2 | 4 | 256;
const DISPLAY_CUTOUT: i32 = 128;
const LIGHT_NAVIGATION_BARS: i32 = 16;
const FADE_DURATION_MS: i64 = 1700;

static LEGACY_DECELERATE: once_cell::sync::OnceCell<
    Result<native_interpolator_client::Interpolator>,
> = once_cell::sync::OnceCell::new();

struct Fields {
    destroyed: bool,
    ime_draws_ime_nav_bar: bool,
    show_ime_switcher: bool,
    appearance: i32,
    dark_intensity: f32,
    draw_legacy_background: bool,
    frame: Option<Arc<NavigationBarFrame>>,
    last_insets: Option<[i32; 4]>,
    tint_animator: Option<Arc<ValueAnimator>>,
}

pub(crate) struct NavigationBarController {
    service: Weak<InputMethodService>,
    same: Weak<Self>,
    enabled: bool,
    fields: Mutex<Fields>,
}

impl NavigationBarController {
    pub(crate) fn constructor_prefix() -> Result<bool> {
        let enabled = native_system_properties::get_boolean(
            "persist.sys.ime.can_render_gestural_nav_buttons",
            true,
        )
        .map_err(CallbackFailure::new)?;
        if enabled {
            LEGACY_DECELERATE
                .get_or_init(|| {
                    native_interpolator_client::Interpolator::cubic(0.0, 0.0, 0.2, 1.0)
                        .map_err(CallbackFailure::new)
                })
                .as_ref()
                .map_err(Clone::clone)?;
        }
        Ok(enabled)
    }

    pub(crate) fn new(service: Weak<InputMethodService>, enabled: bool) -> Arc<Self> {
        Arc::new_cyclic(|same| Self {
            service,
            same: same.clone(),
            enabled,
            fields: Mutex::new(Fields {
                destroyed: false,
                ime_draws_ime_nav_bar: false,
                show_ime_switcher: false,
                appearance: 0,
                dark_intensity: 0.0,
                draw_legacy_background: false,
                frame: None,
                last_insets: None,
                tint_animator: None,
            }),
        })
    }

    fn service(&self) -> Result<Arc<InputMethodService>> {
        self.service.upgrade().ok_or_else(null_pointer_failure)
    }

    /// Called on the actual Service MAIN while the Service owns this SoftInputWindow.
    pub(crate) unsafe fn on_soft_input_window_created(
        self: &Arc<Self>,
        soft: &SoftInputWindowReference,
    ) -> Result {
        if !self.enabled {
            return Ok(());
        }
        let window = soft.borrow_on_owner().window();
        lock(&self.fields).appearance = window.system_bar_appearance();
        window.set_decor_callback(Some(self.clone()));
        Ok(())
    }

    pub(crate) fn on_view_initialized(&self) -> Result {
        if !self.enabled || lock(&self.fields).destroyed {
            return Ok(());
        }
        // IMS.initViews is itself confined to the active Service MAIN.
        unsafe { self.install_if_necessary() }
    }

    unsafe fn install_if_necessary(&self) -> Result {
        let (draws, present, switcher, legacy, appearance) = {
            let fields = lock(&self.fields);
            (
                fields.ime_draws_ime_nav_bar,
                fields.frame.is_some(),
                fields.show_ime_switcher,
                fields.draw_legacy_background,
                fields.appearance,
            )
        };
        if !draws || present {
            return Ok(());
        }
        let service = self.service()?;
        let (_, _source) = service.active()?;
        let decor = service.decor_view()?;
        let allocation = decor.allocation()?;
        let Some(parent) = allocation.inherited_group() else {
            return Ok(());
        };
        let insets = system_insets(&decor)?;
        let frame = NavigationBarFrame::new(&service.navigation_inflater()?, self.service.clone())?;
        frame.set_switcher(switcher)?;
        frame.set_legacy_background(legacy)?;
        let dark = target_dark_intensity(appearance, legacy);
        frame.set_dark_intensity(dark)?;
        let height = insets.map_or(MATCH_PARENT, |value| value[3]);
        let gravity = if insets.is_some() { GRAVITY_BOTTOM } else { -1 };
        let params = crate::native_frame_layout::LayoutParams::new(MATCH_PARENT, height);
        params.set_frame_gravity(gravity)?;
        parent.add_view_in_source(Some(frame.allocation()), -1, params, None, Some(&decor))?;
        let mut fields = lock(&self.fields);
        fields.frame = Some(frame);
        fields.last_insets = insets;
        fields.dark_intensity = dark;
        Ok(())
    }

    unsafe fn uninstall_if_necessary(&self) -> Result {
        let Some(frame) = lock(&self.fields).frame.clone() else {
            return Ok(());
        };
        let service = self.service()?;
        let (_, _source) = service.active()?;
        if let Some(group) = frame
            .view()
            .parent()?
            .and_then(|parent| parent.inherited_group())
        {
            let decor = service.decor_view()?;
            group.remove_view(Some(frame.allocation()), Some(&decor), None)?;
        }
        let retired = {
            let mut fields = lock(&self.fields);
            fields.last_insets = None;
            fields.frame.take()
        };
        drop(retired);
        Ok(())
    }

    pub(crate) fn on_window_shown(&self) -> Result {
        if let Some(frame) = self.current_frame() {
            let service = self.service()?;
            let (_, _source) = service.active()?;
            unsafe {
                let decor = service.decor_view()?;
                if let Some(insets) = system_insets(&decor)? {
                    self.relayout(&decor, &frame, insets)?;
                    frame.view().set_visibility(0)?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn on_destroy(&self) -> Result {
        if !self.enabled {
            return Ok(());
        }
        let animator = {
            let mut fields = lock(&self.fields);
            if fields.destroyed {
                return Ok(());
            }
            fields.destroyed = true;
            fields.tint_animator.take()
        };
        if let Some(animator) = animator {
            animator.cancel()?;
        }
        // Decor owns the attached child until the original SoftInputWindow teardown.
        let retired = lock(&self.fields).frame.take();
        drop(retired);
        Ok(())
    }

    pub(crate) fn update_touchable_insets(
        &self,
        original: &crate::native_abstract_input_method_service::insets::Insets,
        destination: &crate::native_view_tree_observer::InternalInsetsInfo,
    ) -> Result {
        let Some(frame) = self.current_frame() else {
            return Ok(());
        };
        let service = self.service()?;
        let (_, _source) = service.active()?;
        unsafe {
            let decor = service.decor_view()?;
            let Some(insets) = system_insets(&decor)? else {
                return Ok(());
            };
            if !service.is_extract_view_shown() {
                let region = destination.touchable_region();
                let mut region = lock(&region);
                let mut populated = false;
                if original.touchable_insets() == 3 {
                    original.copy_region_to(&mut region);
                    populated = true;
                } else if let Some(input) = service.navigation_input_frame() {
                    if input.visibility() == 0 {
                        let mut position = [0; 2];
                        input.location_in_window(Some(&mut position))?;
                        let [left, top] = position;
                        let content_top = match original.touchable_insets() {
                            1 => original.content_top(),
                            2 => original.visible_top(),
                            _ => top,
                        };
                        region.set_rect(
                            left,
                            content_top,
                            left + input.width(),
                            top + input.height(),
                        );
                        populated = true;
                    }
                }

                let [left, _, right, bottom] = decor.view().bounds();
                if populated {
                    // Region.Op.UNION. Keep the original InternalInsetsInfo-owned Region.
                    region.op_rect(left, bottom - insets[3], right, bottom, 2);
                } else {
                    region.set_rect(left, bottom - insets[3], right, bottom);
                }
                destination.set_touchable_insets(3);
            }

            if self.needs_relayout(&decor, &frame, insets)? {
                self.schedule_relayout(&frame)?;
            }
        }
        Ok(())
    }

    pub(crate) fn on_nav_button_flags_changed(&self, flags: i32) -> Result {
        if !self.enabled {
            return Ok(());
        }
        let (draws, change_switcher, switcher) = {
            let mut fields = lock(&self.fields);
            if fields.destroyed {
                return Ok(());
            }
            let draws = flags & 1 != 0;
            let switcher = flags & 2 != 0;
            fields.ime_draws_ime_nav_bar = draws;
            let previous = std::mem::replace(&mut fields.show_ime_switcher, switcher);
            (draws, previous != switcher, switcher)
        };
        unsafe {
            if draws {
                self.install_if_necessary()?;
                if change_switcher {
                    if let Some(frame) = self.current_frame() {
                        frame.set_switcher(switcher)?;
                    }
                }
            } else {
                self.uninstall_if_necessary()?;
            }
        }
        Ok(())
    }

    fn current_frame(&self) -> Option<Arc<NavigationBarFrame>> {
        let fields = lock(&self.fields);
        if self.enabled && !fields.destroyed && fields.ime_draws_ime_nav_bar {
            fields.frame.clone()
        } else {
            None
        }
    }

    unsafe fn is_behind_background(
        &self,
        decor: &ViewReference,
        frame: &NavigationBarFrame,
    ) -> Result<bool> {
        let resources = decor
            .view()
            .context()
            .ok_or_else(null_pointer_failure)?
            .view_resources()?
            .ok_or_else(null_pointer_failure)?;
        let id = navigation_bar_frame::resource(&resources, "id", "navigationBarBackground")?;
        let Some(background) = decor.find_view_by_id(id as i32)? else {
            return Ok(false);
        };
        let Some(group) = decor.allocation()?.inherited_group() else {
            return Ok(false);
        };
        Ok(group.index_of_child(&background.allocation()?)
            > group.index_of_child(&frame.allocation()))
    }

    unsafe fn needs_relayout(
        &self,
        decor: &ViewReference,
        frame: &NavigationBarFrame,
        insets: [i32; 4],
    ) -> Result<bool> {
        let changed = lock(&self.fields).last_insets != Some(insets);
        Ok(changed || self.is_behind_background(decor, frame)?)
    }

    unsafe fn relayout(
        &self,
        decor: &ViewReference,
        frame: &NavigationBarFrame,
        insets: [i32; 4],
    ) -> Result {
        let changed = lock(&self.fields).last_insets != Some(insets);
        if changed {
            let params = crate::native_frame_layout::LayoutParams::new(MATCH_PARENT, insets[3]);
            params.set_frame_gravity(GRAVITY_BOTTOM)?;
            frame.view().set_layout_params(Some(params))?;
            lock(&self.fields).last_insets = Some(insets);
        }
        if self.is_behind_background(decor, frame)? {
            if let Some(group) = decor.allocation()?.inherited_group() {
                group.bring_child_to_front(&frame.allocation())?;
            }
        }
        Ok(())
    }

    unsafe fn schedule_relayout(&self, frame: &Arc<NavigationBarFrame>) -> Result {
        let view = frame.view().reference()?;
        view.post_queued_action(
            Arc::new(Relayout {
                controller: self.same.clone(),
                frame: Arc::downgrade(frame),
                token: CallbackToken::new(),
            }),
            0,
        )
        .map(|_| ())
    }

    unsafe fn appearance_changed(
        &self,
        appearance: i32,
        source: &native_application_abi::SharedReference,
    ) -> Result {
        let (frame, retired, from, to) = {
            let mut fields = lock(&self.fields);
            if fields.destroyed {
                return Ok(());
            }
            fields.appearance = appearance;
            let Some(frame) = fields.frame.clone() else {
                return Ok(());
            };
            let to = target_dark_intensity(appearance, fields.draw_legacy_background);
            (
                frame,
                fields.tint_animator.take(),
                fields.dark_intensity,
                to,
            )
        };
        if let Some(retired) = retired {
            retired.cancel()?;
        }
        let animator = ValueAnimator::of_float_pair(from, to);
        let interpolator = LEGACY_DECELERATE
            .get()
            .expect("constructed original interpolation")
            .as_ref()
            .map_err(Clone::clone)?
            .clone();
        animator.set_duration(FADE_DURATION_MS)?;
        animator.set_start_delay(0);
        animator.set_interpolator(Some(interpolator));
        animator.add_update_listener(Arc::new(Tint {
            controller: self.same.clone(),
            frame: Arc::downgrade(&frame),
        }));
        lock(&self.fields).tint_animator = Some(animator.clone());
        animator.start(&SourceLease::Foreign(source.clone()))
    }
}

fn target_dark_intensity(appearance: i32, legacy: bool) -> f32 {
    if !legacy && appearance & LIGHT_NAVIGATION_BARS != 0 {
        1.0
    } else {
        0.0
    }
}

unsafe fn system_insets(decor: &ViewReference) -> Result<Option<[i32; 4]>> {
    let Some(insets) = decor.view().get_root_window_insets()? else {
        return Ok(None);
    };
    let stable = insets.get_insets_ignoring_visibility(SYSTEM_BARS)?;
    let current = insets.get_insets(SYSTEM_BARS | DISPLAY_CUTOUT);
    Ok(Some([
        current.left.min(stable.left),
        current.top.min(stable.top),
        current.right.min(stable.right),
        current.bottom.min(stable.bottom),
    ]))
}

struct Relayout {
    controller: Weak<NavigationBarController>,
    frame: Weak<NavigationBarFrame>,
    token: CallbackToken,
}

impl QueuedViewAction for Relayout {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        let controller = self.controller.upgrade().ok_or_else(null_pointer_failure)?;
        let frame = self.frame.upgrade().ok_or_else(null_pointer_failure)?;
        let service = controller.service()?;
        let source = service.callbacks()?.active_reference()?;
        Ok(Some(QueuedActionRoot::new(
            Arc::new((controller, frame, service)),
            Some(SourceLease::Foreign(source)),
        )))
    }

    unsafe fn run(&self) -> Result {
        let (Some(owner), Some(frame)) = (self.controller.upgrade(), self.frame.upgrade()) else {
            return Ok(());
        };
        let is_current = owner
            .current_frame()
            .is_some_and(|current| Arc::ptr_eq(&current, &frame));
        if !is_current || !frame.view().is_attached_to_window() {
            return Ok(());
        }
        let service = owner.service()?;
        let (_, _source) = service.active()?;
        let decor = service.decor_view()?;
        if let Some(insets) = system_insets(&decor)? {
            owner.relayout(&decor, &frame, insets)?;
        }
        Ok(())
    }
}

struct Tint {
    controller: Weak<NavigationBarController>,
    frame: Weak<NavigationBarFrame>,
}

impl AnimatorUpdateListener for Tint {
    fn on_update(&self, animator: &Arc<ValueAnimator>) -> Result {
        let (Some(owner), Some(frame)) = (self.controller.upgrade(), self.frame.upgrade()) else {
            return Ok(());
        };
        if !owner
            .current_frame()
            .is_some_and(|current| Arc::ptr_eq(&current, &frame))
        {
            return Ok(());
        }
        let intensity = animator.animated_value();
        lock(&owner.fields).dark_intensity = intensity;
        // The animator admitted the exact Service before it posted to this MAIN Looper.
        unsafe { frame.set_dark_intensity(intensity) }
    }
}

impl WindowDecorCallback for NavigationBarController {
    unsafe fn on_system_bar_appearance_changed(&self, appearance: i32) -> Result {
        let service = self.service()?;
        let source = service.callbacks()?.active_reference()?;
        self.appearance_changed(appearance, &source)
    }

    unsafe fn on_draw_legacy_navigation_bar_background_changed(&self, draw: bool) -> Result<bool> {
        let (frame, appearance) = {
            let mut fields = lock(&self.fields);
            if fields.destroyed {
                return Ok(false);
            }
            if fields.draw_legacy_background == draw {
                return Ok(draw);
            }
            fields.draw_legacy_background = draw;
            (fields.frame.clone(), fields.appearance)
        };
        let service = self.service()?;
        let source = service.callbacks()?.active_reference()?;
        if let Some(frame) = frame {
            frame.set_legacy_background(draw)?;
            self.schedule_relayout(&frame)?;
        }
        self.appearance_changed(appearance, &source)?;
        Ok(draw)
    }
}

fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> {
    fields.lock().unwrap_or_else(PoisonError::into_inner)
}
