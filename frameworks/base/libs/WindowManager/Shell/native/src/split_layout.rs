// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/split/SplitLayout.java
// Copyright (C) 2020 The Android Open Source Project

//! Original SplitLayout initial geometry and inactive configuration/insets lifetime.
//! Divider inflation and active split UI remain explicit unfinished branches.
use crate::{display_controller::DisplayController, display_ime_controller::DisplayImeController,
    display_insets_controller::OnInsetsChangedListener, shell_task_organizer::ShellTaskOrganizer};
use native_configuration_client::Configuration;
use native_context_sdk::{Context, Error, Resources};
use native_divider_snap_algorithm_sdk::DividerSnapAlgorithm;
use native_handler_runtime::CallbackFailure;
use native_insets_state_sdk::InsetsState;
use native_windowless_window_manager_sdk::WindowlessWindowManager;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
mod ids { include!(concat!(env!("OUT_DIR"), "/split_layout_resource_ids.rs")); }
mod framework_ids { include!(concat!(env!("OUT_DIR"), "/split_layout_framework_resource_ids.rs")); }
type Rect = [i32; 4];
/// Original Shell Interpolators class cohort, supplied once by the same Root.
pub struct ClassFields { dim: OnceCell<native_interpolator_client::Interpolator> }
impl ClassFields {
    /// Declaration storage; no unevaluated animation branch is eagerly constructed.
    pub fn new() -> Arc<Self> { Arc::new(Self { dim: OnceCell::new() }) }
    fn dim(&self, fraction: f32) -> Result<f32, CallbackFailure> {
        self.dim.get_or_try_init(|| native_interpolator_client::Interpolator::cubic(0.23, 0.87, 0.52, -0.11)
            .map_err(CallbackFailure::new)).map(|curve| curve.get_interpolation(fraction))
    }
}
struct SplitWindowManager<P: Send + Sync + 'static> {
    base: WindowlessWindowManager, context: Mutex<Context>, _parent: Arc<P>, _window_name: String,
    _view_host: Option<native_application_abi::LocalFieldValue>,
    _leash: Option<native_surface_control_sdk::SurfaceControl>,
    _divider_view: Option<native_view_client::ViewMember>,
    _sync_transaction: Option<native_surface_control_sdk::Transaction>,
}
impl<P: Send + Sync + 'static> SplitWindowManager<P> {
    fn new(name: &str, context: &Context, configuration: &Configuration, parent: Arc<P>) -> Result<Self, CallbackFailure> {
        let base = WindowlessWindowManager::new_null_surface(Some(configuration))?;
        let context = context.create_configuration_context(Some(configuration)).map_err(Error::into_callback_failure)?;
        Ok(Self { base, context: Mutex::new(context), _parent: parent, _window_name: name.to_owned(),
            _view_host: None, _leash: None, _divider_view: None, _sync_transaction: None })
    }
    fn set_configuration(&self, configuration: &Configuration) -> Result<(), CallbackFailure> {
        self.base.set_configuration(Some(configuration))?;
        let context = lock(&self.context).clone();
        let next = context.create_configuration_context(Some(configuration)).map_err(Error::into_callback_failure)?;
        let retired = std::mem::replace(&mut *lock(&self.context), next); drop(retired); Ok(())
    }
}
struct ResizingEffectPolicy {
    _parallax_type: i32, shrink_side: i32, dismissing_side: i32, parallax: [i32; 2], dim_value: f32,
    content: Rect, surface: Rect,
}
struct ImePositionProcessor {
    _display_id: i32, _ime_shown: bool, _has_ime_focus: bool, _last_dim1: f32, _last_dim2: f32,
    _target_dim1: f32, _target_dim2: f32, _dim1: f32, _dim2: f32,
    _last_offset: i32, _target_offset: i32, _y_offset: i32, _start_top: i32, _end_top: i32,
}
struct Fields {
    context: Context, orientation: i32, rotation: i32, density: i32, ui_mode: i32,
    root: Rect, temp: Rect, divider: Rect, bounds1: Rect, bounds2: Rect, invisible: Rect,
    win_bounds1: Rect, win_bounds2: Rect, win_token1: Option<native_task_organizer_sdk::WindowContainerToken>,
    win_token2: Option<native_task_organizer_sdk::WindowContainerToken>, position: i32,
    divider_insets: i32, divider_size: i32, divider_window_width: i32, snap: DividerSnapAlgorithm,
    initialized: bool, freeze_divider: bool, effect: ResizingEffectPolicy,
}
/// Original two actual callback types remain typed inputs; no positive virtual is replaced.
pub struct SplitLayout<H: Send + Sync + 'static, P: Send + Sync + 'static> {
    fields: Mutex<Fields>, _handler: Weak<H>, window: SplitWindowManager<P>,
    display: Weak<DisplayController>, _ime: Weak<DisplayImeController>, _organizer: Weak<ShellTaskOrganizer>,
    _ime_processor: ImePositionProcessor, insets: InsetsState, _dim_non_ime_side: bool,
    _divider_fling_animator: Option<native_value_animator_client::ValueAnimator>, classes: Arc<ClassFields>,
}
impl<H: Send + Sync + 'static, P: Send + Sync + 'static> SplitLayout<H, P> {
    /// Exact constructor order, including both distinct createConfigurationContext calls,
    /// WWM/session construction, four rounded-corner reads and original policy targets.
    #[allow(clippy::too_many_arguments)]
    pub fn new(name: &str, context: &Context, configuration: &Configuration, handler: Weak<H>, parent: Arc<P>,
        display: &Arc<DisplayController>, ime: &Arc<DisplayImeController>, organizer: &Arc<ShellTaskOrganizer>,
        parallax_type: i32, classes: Arc<ClassFields>) -> Result<Arc<Self>, CallbackFailure> {
        // Original final InsetsState field initializer executes before constructor body.
        let insets = InsetsState::new()?;
        let context = context.create_configuration_context(Some(configuration)).map_err(Error::into_callback_failure)?;
        let orientation = configuration.orientation();
        let rotation = configuration.window_rotation()?;
        let density = configuration.density_dpi()?;
        let window = SplitWindowManager::new(name, &context, configuration, parent)?;
        let ime_display = context.display_id().map_err(Error::into_callback_failure)?;
        let (divider_insets, divider_size, divider_window_width) = divider_config(&context)?;
        let root = configuration.window_bounds()?;
        let snap = snap_algorithm(&context, root, divider_size, display)?;
        let position = snap.positions()[4];
        let mut fields = Fields { context, orientation, rotation, density, ui_mode: 0, root, temp: [0; 4],
            divider: [0; 4], bounds1: [0; 4], bounds2: [0; 4], invisible: [0; 4], win_bounds1: [0; 4], win_bounds2: [0; 4],
            win_token1: None, win_token2: None, position, divider_insets, divider_size, divider_window_width, snap,
            initialized: false, freeze_divider: false, effect: ResizingEffectPolicy { _parallax_type: parallax_type,
                shrink_side: -1, dismissing_side: -1, parallax: [0; 2], dim_value: 0.0, content: [0; 4], surface: [0; 4] } };
        update_bounds(&mut fields, &classes)?;
        fields.win_token1 = None; fields.win_token2 = None; fields.win_bounds1 = [0; 4]; fields.win_bounds2 = [0; 4];
        let dim_non_ime_side = resources(&fields.context)?.boolean(ids::CONFIG_DIMNONIMEATTACHEDSIDE)
            .map_err(|error| error.into_callback_failure())?;
        invisible_bounds(&mut fields);
        Ok(Arc::new(Self { fields: Mutex::new(fields), _handler: handler, window, display: Arc::downgrade(display),
            _ime: Arc::downgrade(ime), _organizer: Arc::downgrade(organizer), _ime_processor: ImePositionProcessor {
                _display_id: ime_display, _ime_shown: false, _has_ime_focus: false, _last_dim1: 0.0, _last_dim2: 0.0,
                _target_dim1: 0.0, _target_dim2: 0.0, _dim1: 0.0, _dim2: 0.0, _last_offset: 0, _target_offset: 0,
                _y_offset: 0, _start_top: 0, _end_top: 0 }, insets, _dim_non_ime_side: dim_non_ime_side,
            _divider_fling_animator: None, classes }))
    }
    /// Original current invisible bounds copied only at this reached getter.
    pub fn invisible_bounds(&self) -> Rect { lock(&self.fields).invisible }
    pub(crate) fn stage_bounds(&self) -> (Rect, Rect) {
        let fields = lock(&self.fields);
        (fields.bounds1, fields.bounds2)
    }
    /// Original isDensityChanged, not a cached Context configuration query.
    pub fn density_changed(&self, density: i32) -> bool { lock(&self.fields).density != density }
    /// Original inactive release branch. Active divider release is intentionally not supplied.
    pub fn release(&self) -> Result<(), CallbackFailure> {
        if !lock(&self.fields).initialized { return Ok(()); }
        Err(unfinished("SplitLayout active divider/IME release"))
    }
    /// Original field reads, short-circuit no-change branch and sequential partial commits.
    /// No active divider inflate/update is implicitly performed.
    pub fn update_configuration(&self, configuration: &Configuration) -> Result<bool, CallbackFailure> {
        let rotation = configuration.window_rotation()?;
        let root = configuration.window_bounds()?;
        let orientation = configuration.orientation();
        let density = configuration.density_dpi()?;
        let ui_mode = configuration.ui_mode();
        let context = { let fields = lock(&self.fields);
            if fields.orientation == orientation && fields.rotation == rotation && fields.density == density
                && fields.ui_mode == ui_mode && fields.root == root { return Ok(false); }
            fields.context.clone() };
        let next = context.create_configuration_context(Some(configuration)).map_err(Error::into_callback_failure)?;
        let retired = std::mem::replace(&mut lock(&self.fields).context, next); drop(retired);
        self.window.set_configuration(configuration)?;
        { let mut fields = lock(&self.fields); fields.orientation = orientation; fields.temp = fields.root;
            fields.root = root; fields.rotation = rotation; fields.density = density; fields.ui_mode = ui_mode; }
        let display = self.display.upgrade().ok_or_else(|| unfinished("SplitLayout original DisplayController retired"))?;
        let (context, root, old_size) = { let fields = lock(&self.fields); (fields.context.clone(), fields.root, fields.divider_size) };
        let snap = snap_algorithm(&context, root, old_size, &display)?;
        let retired = std::mem::replace(&mut lock(&self.fields).snap, snap); drop(retired);
        let (divider_insets, divider_size, divider_window_width) = divider_config(&context)?;
        { let mut fields = lock(&self.fields); fields.divider_insets = divider_insets; fields.divider_size = divider_size;
            fields.divider_window_width = divider_window_width;
            let old = fields.temp;
            let ratio = fields.position as f32 / if landscape(old) { width(old) as f32 } else { height(old) as f32 };
            let length = if landscape(root) { width(root) } else { height(root) } as f32;
            fields.position = fields.snap.non_dismissing_position((length * ratio) as i32); }
        // No private fields guard is held over the Framework interpolation call.
        self.update_bounds()?;
        invisible_bounds(&mut lock(&self.fields)); Ok(true)
    }
    fn update_bounds(&self) -> Result<(), CallbackFailure> {
        // The native curve call is non-reentrant and owns no callback into this component.
        update_bounds(&mut lock(&self.fields), &self.classes)
    }
}
impl<H: Send + Sync + 'static, P: Send + Sync + 'static> OnInsetsChangedListener for SplitLayout<H, P> {
    fn insets_changed(&self, state: Option<&InsetsState>) -> Result<(), CallbackFailure> {
        self.insets.set(state, false)?;
        let fields = lock(&self.fields);
        if !fields.initialized || fields.freeze_divider { return Ok(()); }
        drop(fields); Err(unfinished("SplitWindowManager active divider insets"))
    }
    fn insets_control_changed(&self, state: Option<&InsetsState>, _controls: Option<&native_display_window_insets_sdk::ControlArray>)
        -> Result<(), CallbackFailure> {
        if !self.insets.equals(state)? { self.insets_changed(state)?; } Ok(())
    }
}
fn resources(context: &Context) -> Result<Resources, CallbackFailure> {
    context.context_resources().map_err(|error| error.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn divider_config(context: &Context) -> Result<(i32, i32, i32), CallbackFailure> {
    let resources = resources(context)?;
    let display = context.display()?;
    let inset = resources.dimension(framework_ids::DOCKED_STACK_DIVIDER_INSETS).map_err(|error| error.into_callback_failure())?;
    let display = display.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut radius = 0;
    for position in 0..4 { if let Some(value) = display.rounded_corner_radius(position)? { radius = radius.max(value); } }
    let inset = inset.max(radius);
    let size = resources.dimension(ids::SPLIT_DIVIDER_BAR_WIDTH).map_err(|error| error.into_callback_failure())?;
    Ok((inset, size, size.wrapping_add(2_i32.wrapping_mul(inset))))
}
fn snap_algorithm(context: &Context, root: Rect, size: i32, display: &DisplayController) -> Result<DividerSnapAlgorithm, CallbackFailure> {
    let id = context.display_id().map_err(Error::into_callback_failure)?;
    let mut insets = match display.get_display_layout(id) { Some(layout) => layout.stable_insets(),
        None => context.maximum_window_metrics().map_err(Error::into_callback_failure)?
            .window_insets().map_err(Error::into_callback_failure)?
            .insets_ignoring_visibility(519 | 128).map_err(Error::into_callback_failure)?.values() };
    let landscape = landscape(root);
    if !landscape { let larger = insets[1].max(insets[3]); insets[1] = larger; insets[3] = larger; }
    DividerSnapAlgorithm::new(Some(&resources(context)?), width(root), height(root), size, !landscape, insets, if landscape { 1 } else { 2 })
}
fn update_bounds(fields: &mut Fields, classes: &ClassFields) -> Result<(), CallbackFailure> {
    let landscape = landscape(fields.root);
    let position = fields.position.wrapping_add(if landscape { fields.root[0] } else { fields.root[1] });
    fields.divider = fields.root; fields.bounds1 = fields.root; fields.bounds2 = fields.root;
    if landscape { fields.divider[0] = position.wrapping_sub(fields.divider_insets);
        fields.divider[2] = fields.divider[0].wrapping_add(fields.divider_window_width); fields.bounds1[2] = position;
        fields.bounds2[0] = position.wrapping_add(fields.divider_size); }
    else { fields.divider[1] = position.wrapping_sub(fields.divider_insets);
        fields.divider[3] = fields.divider[1].wrapping_add(fields.divider_window_width); fields.bounds1[3] = position;
        fields.bounds2[1] = position.wrapping_add(fields.divider_size); }
    sanitize(&mut fields.bounds1, true); sanitize(&mut fields.bounds2, false);
    let targets = fields.snap.positions();
    fields.effect.dismissing_side = -1; fields.effect.parallax = [0; 2]; fields.effect.dim_value = 0.0;
    let mut distance = 0;
    if position < targets[0] { fields.effect.dismissing_side = if landscape { 1 } else { 2 }; distance = targets[2].wrapping_sub(targets[0]); }
    else if position > targets[1] { fields.effect.dismissing_side = if landscape { 3 } else { 4 }; distance = targets[1].wrapping_sub(targets[3]); }
    let shrink_top_left = position < fields.win_bounds1[if landscape { 2 } else { 3 }];
    fields.effect.shrink_side = if shrink_top_left { if landscape { 1 } else { 2 } } else if landscape { 3 } else { 4 };
    fields.effect.content = if shrink_top_left { fields.win_bounds1 } else { fields.win_bounds2 };
    fields.effect.surface = if shrink_top_left { fields.bounds1 } else { fields.bounds2 };
    if fields.effect.dismissing_side != -1 {
        let raw_fraction = fields.snap.dismissing_fraction(position);
        let fraction = if raw_fraction.is_nan() { raw_fraction } else { raw_fraction.max(0.0).min(1.0) };
        fields.effect.dim_value = classes.dim(fraction)?;
        if fields.effect._parallax_type == 1 {
            // This constructor's real Stage consumer selects ALIGN_CENTER (2).
            // The distinct dismissing interpolator remains explicitly unimplemented.
            let _ = distance; return Err(unfinished("SplitLayout PARALLAX_DISMISSING curve"));
        }
    }
    if fields.effect._parallax_type == 2 { let axis = usize::from(!landscape);
        fields.effect.parallax[axis] = if landscape { width(fields.effect.surface).wrapping_sub(width(fields.effect.content)) / 2 }
            else { height(fields.effect.surface).wrapping_sub(height(fields.effect.content)) / 2 }; }
    Ok(())
}
fn invisible_bounds(fields: &mut Fields) {
    let root = fields.root; let landscape = landscape(root);
    fields.invisible = [root[0], root[1], if landscape { root[2] / 2 } else { root[2] }, if landscape { root[3] } else { root[3] / 2 }];
    let x = if landscape { root[2] } else { 0 }; let y = if landscape { 0 } else { root[3] };
    fields.invisible[0] = fields.invisible[0].wrapping_add(x); fields.invisible[2] = fields.invisible[2].wrapping_add(x);
    fields.invisible[1] = fields.invisible[1].wrapping_add(y); fields.invisible[3] = fields.invisible[3].wrapping_add(y);
}
fn sanitize(rect: &mut Rect, top_left: bool) {
    if top_left {
        if rect[0] >= rect[2] { rect[0] = rect[2].wrapping_sub(1); }
        if rect[1] >= rect[3] { rect[1] = rect[3].wrapping_sub(1); }
    } else {
        if rect[2] <= rect[0] { rect[2] = rect[0].wrapping_add(1); }
        if rect[3] <= rect[1] { rect[3] = rect[1].wrapping_add(1); }
    }
}
fn width(rect: Rect) -> i32 { rect[2].wrapping_sub(rect[0]) }
fn height(rect: Rect) -> i32 { rect[3].wrapping_sub(rect[1]) }
fn landscape(rect: Rect) -> bool { width(rect) > height(rect) }
fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> { fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
fn unfinished(path: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, format!("NativeBoundary: unimplemented original {path}")))
}
