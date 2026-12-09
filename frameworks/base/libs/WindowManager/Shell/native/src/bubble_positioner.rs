// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BubblePositioner constructor/update and initial geometry/resource state.
//! This does not construct, attach or draw a bubble/overflow view.
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, Insets, WindowBounds, WindowManager};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use std::sync::{Arc, Mutex, MutexGuard};

pub(crate) mod resources {
    include!(concat!(env!("OUT_DIR"), "/bubble_resource_ids.rs"));
}
struct Fields {
    screen_rect: Option<Arc<Mutex<[i32; 4]>>>,
    position_rect: Option<Arc<Mutex<[i32; 4]>>>,
    rotation: i32,
    insets: Option<Insets>,
    large_screen: bool,
    small_tablet: bool,
    _ime_visible: bool,
    _ime_height: i32,
    default_max: i32,
    max: i32,
    bubble_size: i32,
    spacing: i32,
    expanded_padding: i32,
    _padding_top: i32,
    _offscreen: i32,
    _stack_offset: i32,
    large_screen_width: i32,
    closest_inset: i32,
    furthest_inset: i32,
    _overflow_width: i32,
    _pointer_width: i32,
    _pointer_height: i32,
    _pointer_margin: i32,
    _pointer_overlap: i32,
    _manage_button_height: i32,
    _min_height: i32,
    _overflow_height: i32,
    _minimum_flyout_width: i32,
    _resting_stack_position: Option<Arc<Mutex<[f32; 2]>>>,
    _paddings: [i32; 4],
    showing_in_bar: bool,
    _bubbles_on_home: bool,
    _bar_size: i32,
    _home_adjustment: i32,
    _bar_position: Arc<Mutex<[f32; 2]>>,
}
/// Same original Shell geometry owner and actual provided WindowManager lease.
/// The two own mutable Rects are independent original constructor copies.
pub struct BubblePositioner {
    context: InwardApplicationContext,
    window_manager: WindowManager,
    fields: Mutex<Fields>,
}
impl BubblePositioner {
    /// Original zero/null fields, int[4]/PointF allocation, assignments, then update().
    pub fn new(
        context: InwardApplicationContext,
        window_manager: WindowManager,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self {
            context,
            window_manager,
            fields: Mutex::new(Fields {
                screen_rect: None,
                position_rect: None,
                rotation: 0,
                insets: None,
                large_screen: false,
                small_tablet: false,
                _ime_visible: false,
                _ime_height: 0,
                default_max: 0,
                max: 0,
                bubble_size: 0,
                spacing: 0,
                expanded_padding: 0,
                _padding_top: 0,
                _offscreen: 0,
                _stack_offset: 0,
                large_screen_width: 0,
                closest_inset: 0,
                furthest_inset: 0,
                _overflow_width: 0,
                _pointer_width: 0,
                _pointer_height: 0,
                _pointer_margin: 0,
                _pointer_overlap: 0,
                _manage_button_height: 0,
                _min_height: 0,
                _overflow_height: 0,
                _minimum_flyout_width: 0,
                _resting_stack_position: None,
                _paddings: [0; 4],
                showing_in_bar: false,
                _bubbles_on_home: false,
                _bar_size: 0,
                _home_adjustment: 0,
                _bar_position: Arc::new(Mutex::new([0.0; 2])),
            }),
        });
        owner.update()?;
        Ok(owner)
    }
    /// Original metrics/insets/bounds/configuration order and real dp predicates.
    /// The selected canonical WindowManagerImpl returns a nonnull WindowMetrics;
    /// this SDK does not replace it with Context's independently-created metrics.
    pub fn update(&self) -> Result<(), CallbackFailure> {
        (|| {
            let metrics = self
                .window_manager
                .current_window_metrics()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            let insets = metrics
                .window_insets()
                .map_err(native_context_sdk::Error::into_callback_failure)?
                .insets_ignoring_visibility(1 | 2 | 128)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            let bounds = metrics
                .bounds()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            let configuration = self.resources()?.configuration()?;
            let large = configuration.smallest_screen_width_dp()? >= 600;
            lock(&self.fields).large_screen = large;
            let small = if lock(&self.fields).large_screen {
                let width = configuration.screen_width_dp()?;
                let height = configuration.screen_height_dp()?;
                (width.max(height) as f32) < 960.0
            } else {
                false
            };
            lock(&self.fields).small_tablet = small;
            // BubbleDebugConfig.DEBUG_POSITIONER is the original compile-time false.
            let rotation = lock(&self.fields).rotation;
            self.update_internal(rotation, insets, &bounds)
        })()
    }
    fn update_internal(
        &self,
        rotation: i32,
        insets: Insets,
        bounds: &WindowBounds,
    ) -> Result<(), CallbackFailure> {
        lock(&self.fields).rotation = rotation;
        let old = lock(&self.fields).insets.replace(insets);
        drop(old);
        // TWO original new Rect(bounds) calls. Do not retain the same mutable
        // bound as both fields, or infer its origin from width/height.
        let screen = Arc::new(Mutex::new(bounds.copy_coordinates()));
        let old = lock(&self.fields).screen_rect.replace(screen);
        drop(old);
        let position = Arc::new(Mutex::new(bounds.copy_coordinates()));
        let old = lock(&self.fields).position_rect.replace(position.clone());
        drop(old);
        let values = lock(&self.fields)
            .insets
            .as_ref()
            .expect("original insets assignment")
            .values();
        {
            let mut rect = lock(&position);
            rect[0] = rect[0].wrapping_add(values[0]);
        }
        {
            let mut rect = lock(&position);
            rect[1] = rect[1].wrapping_add(values[1]);
        }
        {
            let mut rect = lock(&position);
            rect[2] = rect[2].wrapping_sub(values[2]);
        }
        {
            let mut rect = lock(&position);
            rect[3] = rect[3].wrapping_sub(values[3]);
        }
        let resources = self.resources()?;
        let value = dimension(&resources, resources::BUBBLE_SIZE)?;
        lock(&self.fields).bubble_size = value;
        let value = dimension(&resources, resources::BUBBLE_SPACING)?;
        lock(&self.fields).spacing = value;
        let value = resources
            .integer(resources::BUBBLES_MAX_RENDERED)
            .map_err(|error| error.into_callback_failure())?;
        lock(&self.fields).default_max = value;
        let value = dimension(&resources, resources::BUBBLE_EXPANDED_VIEW_PADDING)?;
        lock(&self.fields).expanded_padding = value;
        let value = lock(&self.fields).expanded_padding / 2;
        lock(&self.fields)._home_adjustment = value;
        let value = dimension(&resources, resources::BUBBLE_PADDING_TOP)?;
        lock(&self.fields)._padding_top = value;
        let value = dimension(&resources, resources::BUBBLE_STACK_OFFSCREEN)?;
        lock(&self.fields)._offscreen = value;
        let value = dimension(&resources, resources::BUBBLE_STACK_OFFSET)?;
        lock(&self.fields)._stack_offset = value;
        let value = dimension(&resources, resources::BUBBLEBAR_SIZE)?;
        lock(&self.fields)._bar_size = value;
        let percent = if lock(&self.fields).showing_in_bar {
            if self.is_landscape()? {
                0.4
            } else {
                0.7
            }
        } else if lock(&self.fields).small_tablet {
            0.72
        } else if self.is_landscape()? {
            0.48
        } else {
            0.70
        };
        let value = (bounds.width() as f32 * percent) as i32;
        lock(&self.fields).large_screen_width = value;
        if lock(&self.fields).large_screen {
            if self.is_landscape()? && !lock(&self.fields).small_tablet {
                let value = dimension(
                    &resources,
                    resources::BUBBLE_EXPANDED_VIEW_LARGESCREEN_LANDSCAPE_PADDING,
                )?;
                lock(&self.fields).closest_inset = value;
                let closest = lock(&self.fields).closest_inset;
                let width = lock(&self.fields).large_screen_width;
                lock(&self.fields).furthest_inset =
                    bounds.width().wrapping_sub(closest).wrapping_sub(width);
            } else {
                let width = lock(&self.fields).large_screen_width;
                let value = bounds.width().wrapping_sub(width) / 2;
                lock(&self.fields).closest_inset = value;
                lock(&self.fields).furthest_inset = value;
            }
        } else {
            let padding = lock(&self.fields).expanded_padding;
            lock(&self.fields).closest_inset = padding;
            let padding = lock(&self.fields).expanded_padding;
            lock(&self.fields).furthest_inset = padding;
        }
        let value = dimension(&resources, resources::BUBBLE_EXPANDED_VIEW_OVERFLOW_WIDTH)?;
        lock(&self.fields)._overflow_width = value;
        let value = dimension(&resources, resources::BUBBLE_POINTER_WIDTH)?;
        lock(&self.fields)._pointer_width = value;
        let value = dimension(&resources, resources::BUBBLE_POINTER_HEIGHT)?;
        lock(&self.fields)._pointer_height = value;
        let value = dimension(&resources, resources::BUBBLE_POINTER_MARGIN)?;
        lock(&self.fields)._pointer_margin = value;
        let value = dimension(&resources, resources::BUBBLE_POINTER_OVERLAP)?;
        lock(&self.fields)._pointer_overlap = value;
        let value = dimension(&resources, resources::BUBBLE_MANAGE_BUTTON_TOTAL_HEIGHT)?;
        lock(&self.fields)._manage_button_height = value;
        let value = dimension(&resources, resources::BUBBLE_EXPANDED_DEFAULT_HEIGHT)?;
        lock(&self.fields)._min_height = value;
        let value = dimension(&resources, resources::BUBBLE_OVERFLOW_HEIGHT)?;
        lock(&self.fields)._overflow_height = value;
        let value = dimension(&resources, resources::BUBBLES_FLYOUT_MIN_WIDTH_LARGE_SCREEN)?;
        lock(&self.fields)._minimum_flyout_width = value;
        let value = self.calculate_max_bubbles()?;
        lock(&self.fields).max = value;
        Ok(())
    }
    fn calculate_max_bubbles(&self) -> Result<i32, CallbackFailure> {
        let padding = if self.show_bubbles_vertically()? {
            0
        } else {
            lock(&self.fields).expanded_padding.wrapping_mul(2)
        };
        let rect = lock(&self.fields)
            .position_rect
            .clone()
            .expect("original position rect");
        let width = {
            let rect = lock(&rect);
            rect[2].wrapping_sub(rect[0])
        };
        let height = {
            let rect = lock(&rect);
            rect[3].wrapping_sub(rect[1])
        };
        let size = lock(&self.fields).bubble_size;
        let available = width.min(height).wrapping_sub(padding).wrapping_sub(size);
        let divisor = {
            let fields = lock(&self.fields);
            fields.bubble_size.wrapping_add(fields.spacing)
        };
        if divisor == 0 {
            return Err(native_throwable_sdk::arithmetic_message(Some(
                &"/ by zero".encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let fits = available.wrapping_div(divisor);
        let default = lock(&self.fields).default_max;
        Ok(if fits < default {
            fits
        } else {
            lock(&self.fields).default_max
        })
    }
    /// Original real configuration orientation read on each call.
    pub fn is_landscape(&self) -> Result<bool, CallbackFailure> {
        Ok(self.resources()?.configuration()?.orientation() == 2)
    }
    /// Original short-circuit landscape OR previously computed large-screen value.
    pub fn show_bubbles_vertically(&self) -> Result<bool, CallbackFailure> {
        Ok(self.is_landscape()? || lock(&self.fields).large_screen)
    }
    /// Original getMaxBubbles reads this same owner state after constructor update.
    pub fn max_bubbles(&self) -> i32 {
        lock(&self.fields).max
    }
    /// Original bubble-size field used by other same-owner constructor bindings.
    pub fn bubble_size(&self) -> i32 {
        lock(&self.fields).bubble_size
    }
    /// Original previously-computed large-screen field used by BubbleController.
    /// This does not re-query Configuration or move the geometry owner state.
    pub fn is_large_screen(&self) -> bool {
        lock(&self.fields).large_screen
    }
    /// Original pinned-task IME callback stores its two values in this owner.
    /// No geometry update/view is introduced by this setter.
    pub fn set_ime_visible(&self, visible: bool, height: i32) {
        lock(&self.fields)._ime_visible = visible;
        lock(&self.fields)._ime_height = height;
    }
    fn resources(&self) -> Result<Resources, CallbackFailure> {
        let context = self.context.rooted()?;
        crate::display_layout::context_resources(&Context::from_borrowed(context.as_abi()))
    }
}
fn dimension(resources: &Resources, id: u32) -> Result<i32, CallbackFailure> {
    resources
        .dimension(id)
        .map_err(|error| error.into_callback_failure())
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
