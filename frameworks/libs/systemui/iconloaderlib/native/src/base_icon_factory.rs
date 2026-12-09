// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseIconFactory ctor and clear around the actual Frame Canvas/filter.
use crate::color_extractor::ColorExtractor;
use native_application_client::{ApplicationContext, InwardApplicationContext};
use native_canvas_sdk::{PaintFlagsDrawFilter, RasterCanvas};
use native_context_sdk::{Context, PackageManager};
use native_handler_runtime::CallbackFailure;
use std::{
    any::Any,
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// Original BaseIconFactory superclass, retaining the same Application Context,
/// cached PackageManager, Canvas and ColorExtractor, not an icon-rendering copy.
pub struct BaseIconFactory {
    _old_bounds: Mutex<[i32; 4]>,
    _is_user_badged: Mutex<BTreeMap<i32, bool>>,
    _context: InwardApplicationContext,
    _canvas: RasterCanvas,
    _pm: PackageManager,
    _color_extractor: ColorExtractor,
    _fill_resource_icon_dpi: i32,
    _icon_bitmap_size: i32,
    _monochrome_icon_enabled: bool,
    _normalizer: Option<Arc<dyn Any + Send + Sync>>,
    _shadow_generator: Option<Arc<dyn Any + Send + Sync>>,
    _shape_detection: bool,
    _white_shadow_layer: Option<Arc<dyn Any + Send + Sync>>,
    _wrapper_icon: Option<Arc<dyn Any + Send + Sync>>,
    wrapper_background: Mutex<i32>,
}
impl BaseIconFactory {
    /// Original three-argument constructor delegates shapeDetection=false. It
    /// performs no normalizer, shadow generator, icon/bitmap load or drawing.
    pub fn new(
        context: &InwardApplicationContext,
        fill_dpi: i32,
        icon_size: i32,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let root = context.rooted()?;
        // Actual Context.getApplicationContext; do not use currentApplication
        // or silently substitute the supplied Context for a null result.
        let application = ApplicationContext::from_context(root.as_abi())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = application.into_inward(context.source_binding())?;
        let parent = context.rooted()?;
        let sdk = Context::from_borrowed(parent.as_abi());
        let pm = sdk
            .package_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let color_extractor = ColorExtractor::new();
        let canvas = RasterCanvas::new()?;
        let filter = PaintFlagsDrawFilter::new(4, 2)?;
        canvas.with_canvas(|canvas| canvas.set_draw_filter(Some(filter.as_draw_filter())))?;
        let owner = Arc::new(Self {
            _old_bounds: Mutex::new([0; 4]),
            _is_user_badged: Mutex::new(BTreeMap::new()),
            _context: context,
            _canvas: canvas,
            _pm: pm,
            _color_extractor: color_extractor,
            _fill_resource_icon_dpi: fill_dpi,
            _icon_bitmap_size: icon_size,
            _monochrome_icon_enabled: false,
            _normalizer: None,
            _shadow_generator: None,
            _shape_detection: false,
            _white_shadow_layer: None,
            _wrapper_icon: None,
            wrapper_background: Mutex::new(-1),
        });
        owner.clear();
        Ok(owner)
    }
    /// Original clear sets DEFAULT_WRAPPER_BACKGROUND=Color.WHITE only. It
    /// does not recycle/create a canvas, bitmap, normalizer or cache.
    pub fn clear(&self) {
        *self
            .wrapper_background
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = -1;
    }
}
