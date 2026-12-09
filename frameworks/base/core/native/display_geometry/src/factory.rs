// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original resource factories, executed in the same shared image as their class caches.
#![allow(missing_docs)]
use crate::native_display_metrics_value;
use crate::native_floating_decimal as native_float_client;
use crate::native_framework_resources::PackageResourcesError;
use crate::native_system_resources::{classify_resource_read_failure, ResourceArray, ResourceReader};
use native_resources_read_abi::ResourceReadError;
use native_system_resources_client::Resources;
mod r {
    include!(concat!(
        env!("OUT_DIR"),
        "/display_geometry_resource_ids.rs"
    ));
}
use r::*;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
#[derive(Debug)]
struct ResourceFailure(ResourceReadError);
impl std::fmt::Display for ResourceFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}
impl std::error::Error for ResourceFailure {}
pub fn resource<T>(value: std::result::Result<T, ResourceReadError>) -> Result<T> {
    value.map_err(|e| Box::new(ResourceFailure(e)) as _)
}
use super::{native_display_shape_create, native_rounded_corners_create, CutoutValue, CutoutParserInfo};
use crate::native_display_geometry_value_client::{Cutout, DefaultCutout, Geometry};
use native_utf16::EncodeUtf16 as _;
use std::sync::{Arc, Mutex};

fn read<T>(result: std::result::Result<T, PackageResourcesError>) -> Result<T> {
    resource(result.map_err(classify_resource_read_failure))
}

fn index(context: &ResourceReader<'_>, id: &str) -> Result<i32> {
    read(crate::native_display_utils::display_unique_id_config_index(Some(id),
        |array_id| context.string_array(array_id)))
}
fn array(context: &ResourceReader<'_>, id: u32) -> Result<ResourceArray> {
    read(context.typed_array(id))
}
fn selected(context: &ResourceReader<'_>, id: &str, array_id: u32) -> Result<(i32, ResourceArray)> {
    let index = index(context, id)?;
    Ok((index, array(context, array_id)?))
}
fn present(index: i32, array: &ResourceArray) -> Result<bool> {
    Ok(index >= 0 && index < read(array.length())?)
}
fn boolean(context: &ResourceReader<'_>, id: &str, array_id: u32, fallback: u32) -> Result<bool> {
    let (index, array) = selected(context, id, array_id)?;
    if present(index, &array)? {
        read(array.boolean(index, false))
    } else {
        read(context.boolean(fallback))
    }
}
fn dimension(context: &ResourceReader<'_>, id: &str, array_id: u32, fallback: u32) -> Result<i32> {
    let (index, array) = selected(context, id, array_id)?;
    if present(index, &array)? {
        read(array.dimension(index, 0))
    } else {
        read(context.dimension(fallback))
    }
}
fn string_array(
    context: &ResourceReader<'_>,
    id: &str,
    array_id: u32,
    fallback: u32,
) -> Result<Option<String>> {
    let index = index(context, id)?;
    let values = read(context.string_array(array_id))?;
    if index >= 0 && (index as usize) < values.len() {
        Ok(values[index as usize].clone())
    } else {
        read(context.string(fallback)).map(Some)
    }
}
pub fn mask_cutout(resources: &Resources, id: &str) -> Result<bool> {
    let context = &ResourceReader::new(resources);
    boolean(
        context,
        id,
        CONFIG_MASKBUILTINDISPLAYCUTOUTARRAY,
        CONFIG_MASKMAINBUILTINDISPLAYCUTOUT,
    )
}
pub fn cutout(resources: &Resources, id: &str, physical_width: i32, physical_height: i32,
    width: i32, height: i32) -> Result<Option<Cutout>> {
    let context = &ResourceReader::new(resources);
    let path = string_array(
        context,
        id,
        CONFIG_DISPLAYCUTOUTPATHARRAY,
        CONFIG_MAINBUILTINDISPLAYCUTOUT,
    )?;
    let rect = string_array(
        context,
        id,
        CONFIG_DISPLAYCUTOUTAPPROXIMATIONRECTARRAY,
        CONFIG_MAINBUILTINDISPLAYCUTOUTRECTAPPROXIMATION,
    )?;
    // Original density argument is evaluated BEFORE getWaterfallInsets, even on NULL_PAIR.
    let density = native_display_metrics_value::stable_density() as f32 / 160.0;
    let (index, outer) = selected(context, id, CONFIG_WATERFALLCUTOUTARRAY)?;
    let insets = if present(index, &outer)? && read(outer.resource_id(index, 0))? > 0 {
        let inner = array(context, read(outer.resource_id(index, 0))? as u32)?;
        [
            read(inner.dimension(0, 0))?,
            read(inner.dimension(1, 0))?,
            read(inner.dimension(2, 0))?,
            read(inner.dimension(3, 0))?,
        ]
    } else {
        [
            read(context.dimension(WATERFALL_DISPLAY_LEFT_EDGE_SIZE))?,
            read(context.dimension(WATERFALL_DISPLAY_TOP_EDGE_SIZE))?,
            read(context.dimension(WATERFALL_DISPLAY_RIGHT_EDGE_SIZE))?,
            read(context.dimension(WATERFALL_DISPLAY_BOTTOM_EDGE_SIZE))?,
        ]
    };
    drop(outer);
    let spec = rect.as_deref().or(path.as_deref()).unwrap_or_default();
    if spec.is_empty() && insets == [0; 4] {
        return Ok(None);
    }
    let ratio = pixel_ratio(physical_width, physical_height, width, height);
    let mutex = |cache: &'static Mutex<Option<CachedCutout>>|
        cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(cached) = mutex(&CUTOUT_CACHE).as_ref() {
        if cached.spec == spec && cached.width == width && cached.height == height
            && cached.density == density && cached.ratio == ratio && cached.waterfall == insets {
            return Ok(Some(cached.value.clone()));
        }
    }

    let trim = |c: char| c <= '\u{20}';
    let spec = spec.trim_matches(trim);
    let parsed = super::cutout_specification::parse(spec, physical_width, physical_height, density, ratio)?;
    let safe = std::array::from_fn(|side| parsed.safe[side].max(insets[side]));
    let value = CutoutValue { safe, waterfall: insets, bounds: parsed.bounds,
        parser: CutoutParserInfo { display_width: width, display_height: height, physical_width,
            physical_height, density, spec: path.as_deref().unwrap_or_default()
                .trim_matches(trim).to_utf16_vec().into(),
            rotation: 0, scale: 1.0, physical_ratio: ratio } };
    let value = Cutout(unsafe { DefaultCutout::adopt(Arc::into_raw(Arc::new(value)).cast()) });
    *mutex(&CUTOUT_CACHE) = Some(CachedCutout { spec: spec.to_owned(), width, height, density,
        ratio, waterfall: insets, value: value.clone() });
    Ok(Some(value))
}

struct CachedCutout {
    spec: String,
    width: i32,
    height: i32,
    density: f32,
    ratio: f32,
    waterfall: [i32; 4],
    value: Cutout,
}

static CUTOUT_CACHE: Mutex<Option<CachedCutout>> = Mutex::new(None);
pub fn pixel_ratio(physical_width: i32, physical_height: i32, width: i32, height: i32) -> f32 {
    crate::native_display_utils::physical_pixel_display_size_ratio(physical_width, physical_height,
        width, height)
}
pub fn rounded_corners(
    resources: &Resources,
    id: &str,
    physical_width: i32,
    physical_height: i32,
    width: i32,
    height: i32,
) -> Result<Option<Geometry>> {
    let context = &ResourceReader::new(resources);
    let default = dimension(
        context,
        id,
        CONFIG_ROUNDEDCORNERRADIUSARRAY,
        ROUNDED_CORNER_RADIUS,
    )?;
    let top = dimension(
        context,
        id,
        CONFIG_ROUNDEDCORNERTOPRADIUSARRAY,
        ROUNDED_CORNER_RADIUS_TOP,
    )?;
    let bottom = dimension(
        context,
        id,
        CONFIG_ROUNDEDCORNERBOTTOMRADIUSARRAY,
        ROUNDED_CORNER_RADIUS_BOTTOM,
    )?;
    if default == 0 && top == 0 && bottom == 0 {
        return Ok(None);
    }
    let ratio = pixel_ratio(physical_width, physical_height, width, height);
    let value = unsafe {
        native_rounded_corners_create(
            if top > 0 { top } else { default },
            if bottom > 0 { bottom } else { default },
            width,
            height,
            ratio,
        )
    };
    Ok(Some(unsafe { Geometry::adopt(value.cast_mut(), 1) }.expect("RoundedCorners allocation")))
}
/// ScreenDecorationsUtils reads each independent RoundedCorners value in declaration order.
/// Keep each DisplayUtils index lookup and TypedArray recycle inside `dimension`.
pub fn window_corner_radius(resources: &Resources, id: &str) -> Result<f32> {
    let context = &ResourceReader::new(resources);
    let default = dimension(
        context,
        id,
        CONFIG_ROUNDEDCORNERRADIUSARRAY,
        ROUNDED_CORNER_RADIUS,
    )? as f32
        - dimension(
            context,
            id,
            CONFIG_ROUNDEDCORNERRADIUSADJUSTMENTARRAY,
            ROUNDED_CORNER_RADIUS_ADJUSTMENT,
        )? as f32;
    let top = dimension(
        context,
        id,
        CONFIG_ROUNDEDCORNERTOPRADIUSARRAY,
        ROUNDED_CORNER_RADIUS_TOP,
    )? as f32
        - dimension(
            context,
            id,
            CONFIG_ROUNDEDCORNERTOPRADIUSADJUSTMENTARRAY,
            ROUNDED_CORNER_RADIUS_TOP_ADJUSTMENT,
        )? as f32;
    let bottom = dimension(
        context,
        id,
        CONFIG_ROUNDEDCORNERBOTTOMRADIUSARRAY,
        ROUNDED_CORNER_RADIUS_BOTTOM,
    )? as f32
        - dimension(
            context,
            id,
            CONFIG_ROUNDEDCORNERBOTTOMRADIUSADJUSTMENTARRAY,
            ROUNDED_CORNER_RADIUS_BOTTOM_ADJUSTMENT,
        )? as f32;
    Ok((if top == 0.0 { default } else { top }).min(if bottom == 0.0 { default } else { bottom }))
}
pub fn shape(
    resources: &Resources,
    id: &str,
    physical_width: i32,
    physical_height: i32,
    width: i32,
    height: i32,
) -> Result<Geometry> {
    let context = &ResourceReader::new(resources);
    let round = boolean(
        context,
        id,
        CONFIG_BUILTINDISPLAYISROUNDARRAY,
        CONFIG_MAINBUILTINDISPLAYISROUND,
    )?;
    let (index, array) = selected(context, id, CONFIG_DISPLAYSHAPEARRAY)?;
    let spec = if present(index, &array)? {
        read(array.string(index))?
    } else {
        Some(read(context.string(CONFIG_MAINDISPLAYSHAPE))?)
    };
    drop(array);
    let (spec, ratio) = if spec.as_ref().map_or(true, |v| v.is_empty()) {
        let spec = if round {
            let x = native_float_client::to_string(width as f32 / 2.0);
            let y = native_float_client::to_string(height as f32 / 2.0);
            format!("M0,{y} A{x},{y} 0 1,1 {width},{y} A{x},{y} 0 1,1 0,{y} Z")
        } else {
            format!("M0,0 L{width},0 L{width},{height} L0,{height} Z")
        };
        (spec, 1.0)
    } else {
        (
            spec.unwrap(),
            pixel_ratio(physical_width, physical_height, width, height),
        )
    };
    let value =
        unsafe { native_display_shape_create(spec.as_ptr(), spec.len(), width, height, ratio) };
    Ok(unsafe { Geometry::adopt(value.cast_mut(), 0) }.expect("DisplayShape allocation"))
}
