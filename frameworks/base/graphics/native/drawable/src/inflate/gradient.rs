// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original GradientDrawable constructor and direct-child streaming inflation.
use super::*;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_framework_resources::{typed_array as ta, typed_value as tv};
use std::ffi::{c_char, CString};
use std::sync::Mutex;

extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, text: *const c_char) -> i32;
}

pub(super) fn inflate(
    authority: &Arc<super::super::DrawableResourceAuthority>,
    xml: &mut CompiledResourceXml,
    name: Option<String>,
    line: u32,
    density_override: i32,
    uptime: u64,
) -> Result<super::super::DrawableInstance, DrawableError> {
    let shared = Arc::new(Mutex::new(GradientState::new()));
    let mut instance = super::super::DrawableInstance::uninflated_wrapper(
        Arc::new(simple_constant(
            DrawableKind::Gradient(shared.clone()),
            -1,
            -1,
        )),
        authority.clone(),
        uptime,
    )?;
    instance.source_density_override = density_override;
    let node = parse_node_header(xml, authority.theme.as_ref(), name, line)?;
    // Drawable.inflate reads visibility before GradientDrawable extracts its themes.
    let visible = framework_attribute_id("visible").and_then(|id| node.styled.get(&id));
    let visible = visible.map_or_else(ta::AttributeValue::default, |value| ta::AttributeValue {
        data_type: u32::from(value.data_type),
        data: value.data,
        native_configurations: value.changing_configurations,
    });
    instance.visible = ta::get_boolean(visible, true)?;
    let density = authority.resources.density_dpi();
    shared
        .lock()
        .unwrap()
        .set_density(if density == 0 { 160 } else { density });
    update(authority, None, &shared, &node, 0)?;
    let inner_depth = xml.depth()? + 1;
    loop {
        let event = xml.next_event()?;
        if event.kind == CompiledXmlEventKind::EndDocument {
            break;
        }
        let depth = xml.depth()?;
        if event.kind == CompiledXmlEventKind::EndTag && depth < inner_depth {
            break;
        }
        if event.kind != CompiledXmlEventKind::StartTag || depth != inner_depth {
            continue;
        }
        let row = match event.name.as_deref() {
            Some("size") => 1,
            Some("gradient") => 2,
            Some("solid") => 3,
            Some("stroke") => 4,
            Some("corners") => 5,
            Some("padding") => 6,
            _ => {
                let message = CString::new(format!(
                    "Bad element under <shape>: {}",
                    event.name.as_deref().unwrap_or("")
                ))
                .map_err(|_| node.error("XML element name contains NUL"))?;
                // SAFETY: Both C strings live for this synchronous original liblog call.
                unsafe { __android_log_write(5, b"drawable\0".as_ptr().cast(), message.as_ptr()) };
                continue;
            }
        };
        let child =
            parse_node_header(xml, authority.theme.as_ref(), event.name, event.line_number)?;
        if update(authority, None, &shared, &child, row)? {
            instance.gradient_update(&child.name)?;
        }
    }
    instance.gradient_update("finish")?;
    Ok(instance)
}

pub(super) fn color(
    authority: &super::super::DrawableResourceAuthority,
    node: &XmlNode,
    name: &str,
) -> Result<Option<ColorStateList>, DrawableError> {
    color_with_theme(authority, None, node, name)
}

fn color_with_theme(
    authority: &super::super::DrawableResourceAuthority,
    theme: Option<super::super::DrawableThemeRef<'_>>,
    node: &XmlNode,
    name: &str,
) -> Result<Option<ColorStateList>, DrawableError> {
    let value = gradient_attribute(node, name);
    if value.data_type == 0 {
        return Ok(None);
    }
    if (28..=31).contains(&value.data_type) {
        return Ok(Some(ColorStateList::value_of(value.data)));
    }
    if let Some(theme) = theme {
        let value = framework_attribute_id(name)
            .and_then(|id| node.styled.get(&id))
            .and_then(|value| value.source.as_ref())
            .ok_or_else(|| node.error("color has no originating TypedArray value"))?;
        return theme.load_color(&value.as_resolved_value()).map(Some)
            .map_err(DrawableError::Resource);
    }
    if authority.theme.is_some() {
        return Err(node.error("themed ResourcesImpl color loader is not attached"));
    }
    let value = framework_attribute_id(name)
        .and_then(|id| node.styled.get(&id))
        .and_then(|value| value.source.as_ref())
        .ok_or_else(|| node.error("color has no originating TypedArray value"))?;
    if let Some(resources) = &authority.color_resources {
        return resources.load_color(&value.as_resolved_value()).map(Some)
            .map_err(DrawableError::Resource);
    }
    super::load_system_color(&value.as_resolved_value()).map(Some).map_err(DrawableError::Resource)
}

fn float_or_fraction(node: &XmlNode, name: &str, fallback: f32) -> f32 {
    let value = gradient_attribute(node, name);
    match value.data_type {
        0 => fallback,
        6 => tv::complex_to_fraction(value.data, 1.0, 1.0),
        _ => f32::from_bits(value.data),
    }
}

// GradientDrawable.applyTheme on the same live object. Resource/Theme calls and the actual
// invalidateSelf boundary are outside additional Rust instance/state guards. Resolved rows
// use the original update body also used by streaming XML inflation.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) fn apply_theme(instance: &Mutex<super::super::DrawableInstance>, theme: super::super::DrawableThemeRef<'_>)
    -> Result<(), DrawableError> {
    let (shared, authority) = {
        let instance = instance.lock().unwrap();
        let DrawableKind::Gradient(shared) = &instance.constant.kind else { unreachable!() };
        (shared.clone(), instance.resource_authority()?.clone())
    };
    let density = theme.resources().density_dpi();
    shared.lock().unwrap().set_density(if density == 0 { 160 } else { density });
    let root = shared.lock().unwrap().theme_rows[0].clone();
    if let Some(values) = root {
        let node = resolve_theme_row("shape", &values, theme)?;
        update(&authority, Some(theme), &shared, &node, 0)?;
    }
    // obtainForTheme writes each original field immediately; later failures preserve it.
    for field in 0..3 {
        let color = {
            let state = shared.lock().unwrap();
            match field { 0 => state.tint.clone(), 1 => state.solid.clone(),
                _ => state.stroke_color.clone() }
        };
        if let Some(color) = color {
            if color.can_apply_theme() {
                let color = theme.obtain_color(&color)?;
                let mut state = shared.lock().unwrap();
                match field { 0 => state.tint = Some(color), 1 => state.solid = Some(color),
                    _ => state.stroke_color = Some(color) }
            }
        }
    }
    let count = shared.lock().unwrap().gradient_colors.as_ref().map_or(0, Vec::len);
    for index in 0..count {
        let color = shared.lock().unwrap().gradient_colors.as_ref().unwrap()[index].clone();
        if color.can_apply_theme() {
            let color = theme.obtain_color(&color)?;
            shared.lock().unwrap().gradient_colors.as_mut().unwrap()[index] = color;
        }
    }
    for (row, name) in [(1, "size"), (2, "gradient"), (3, "solid"), (4, "stroke"),
        (5, "corners"), (6, "padding")] {
        let values = shared.lock().unwrap().theme_rows[row].clone();
        if let Some(values) = values {
            let node = resolve_theme_row(name, &values, theme)?;
            if update(&authority, Some(theme), &shared, &node, row)? {
                let callback = {
                    let mut instance = instance.lock().unwrap();
                    if instance.gradient_update_fields(name)? { instance.background_callback() }
                    else { None }
                };
                if let Some(callback) = callback {
                    // The caller retains this original raw Arc allocation throughout the call.
                    unsafe { callback.invalidate((instance as *const Mutex<super::super::DrawableInstance>).cast()) }
                        .map_err(DrawableError::Original)?;
                }
            }
        }
    }
    // updateLocalState evaluates the same Theme Resources again at the original final point.
    let _resources = theme.resources();
    instance.lock().unwrap().gradient_update_fields("finish")?;
    Ok(())
}

fn update(
    authority: &super::super::DrawableResourceAuthority,
    theme: Option<super::super::DrawableThemeRef<'_>>,
    shared: &Arc<Mutex<GradientState>>,
    node: &XmlNode,
    row: usize,
) -> Result<bool, DrawableError> {
    let resources = &authority.resources;
    let (configurations, theme_attrs) = gradient_theme_row(node);
    {
        let mut state = shared.lock().unwrap();
        state.changing_configurations |= configurations;
        state.theme_rows[row] = theme_attrs;
    }
    // Never hold the state lock while resolving a color through another owner.
    let mut st = shared.lock().unwrap().clone();
    let mut action = true;
    let integer = |name, fallback| ta::get_int(gradient_attribute(node, name), fallback);
    let boolean = |name, fallback| ta::get_boolean(gradient_attribute(node, name), fallback);
    let float = |name, fallback| ta::get_float(gradient_attribute(node, name), fallback);
    let dimension = |name, fallback| -> Result<f32, DrawableError> {
        Ok(ta::get_dimension(gradient_attribute(node, name), fallback, |unit, value|
            match theme { Some(theme) => theme.apply_dimension(unit, value),
                None => resources.apply_dimension(unit, value) })?)
    };
    let size = |name, fallback| -> Result<i32, DrawableError> {
        Ok(ta::get_dimension_pixel_size(gradient_attribute(node, name), fallback, |unit, value|
            match theme { Some(theme) => theme.apply_dimension(unit, value),
                None => resources.apply_dimension(unit, value) })?)
    };
    match row {
        0 => {
            let old_shape = match st.shape {
                ShapeType::Rectangle => 0,
                ShapeType::Oval => 1,
                ShapeType::Line => 2,
                ShapeType::Ring => 3,
                ShapeType::Unknown(value) => value,
            };
            st.shape = match integer("shape", old_shape)? {
                0 => ShapeType::Rectangle,
                1 => ShapeType::Oval,
                2 => ShapeType::Line,
                3 => ShapeType::Ring,
                value => ShapeType::Unknown(value),
            };
            st.dither = boolean("dither", st.dither)?;
            if st.shape == ShapeType::Ring {
                st.inner_radius = size("innerRadius", st.inner_radius)?;
                if st.inner_radius == -1 {
                    st.inner_radius_ratio = float("innerRadiusRatio", st.inner_radius_ratio)?;
                }
                st.thickness = size("thickness", st.thickness)?;
                if st.thickness == -1 {
                    st.thickness_ratio = float("thicknessRatio", st.thickness_ratio)?;
                }
                st.use_level_for_shape = boolean("useLevel", st.use_level_for_shape)?;
            }
            let mode = integer("tintMode", -1)?;
            if mode != -1 {
                st.blend_mode = Some(match mode {
                    3 | 5 | 9 => mode,
                    14 => 13, // PorterDuff multiply is BlendMode.MODULATE.
                    15 => 14, // SCREEN
                    16 => 12, // PLUS
                    _ => 5,
                });
            }
            if let Some(tint) = color_with_theme(authority, theme, node, "tint")? {
                st.tint = Some(tint);
            }
            st.optical_insets = Insets {
                left: size("opticalInsetLeft", st.optical_insets.left)?,
                top: size("opticalInsetTop", st.optical_insets.top)?,
                right: size("opticalInsetRight", st.optical_insets.right)?,
                bottom: size("opticalInsetBottom", st.optical_insets.bottom)?,
            };
        }
        1 => {
            st.width = size("width", st.width)?;
            st.height = size("height", st.height)?;
        }
        2 => {
            st.center_x = float_or_fraction(node, "centerX", st.center_x);
            st.center_y = float_or_fraction(node, "centerY", st.center_y);
            st.use_level = boolean("useLevel", st.use_level)?;
            let old_type = match st.gradient_type {
                GradientType::Linear => 0,
                GradientType::Radial => 1,
                GradientType::Sweep => 2,
                GradientType::Unknown(value) => value,
            };
            st.gradient_type = match integer("type", old_type)? {
                0 => GradientType::Linear,
                1 => GradientType::Radial,
                2 => GradientType::Sweep,
                value => GradientType::Unknown(value),
            };
            let start = color_with_theme(authority, theme, node, "startColor")?;
            let center = color_with_theme(authority, theme, node, "centerColor")?;
            let end = color_with_theme(authority, theme, node, "endColor")?;
            let previous = st.gradient_colors.as_deref().unwrap_or(&[]);
            let had_center = previous.len() == 3;
            let start_color = previous.first().map_or(0, ColorStateList::default_color);
            let center_color = if had_center {
                previous[1].default_color()
            } else {
                0
            };
            let end_color = previous.last().map_or(0, ColorStateList::default_color);
            let has_center = gradient_attribute(node, "centerColor").data_type != 0 || had_center;
            let mut colors = vec![start.unwrap_or_else(|| ColorStateList::value_of(start_color))];
            if has_center {
                colors.push(center.unwrap_or_else(|| ColorStateList::value_of(center_color)));
                st.positions = Some(vec![
                    0.0,
                    if st.center_x != 0.5 {
                        st.center_x
                    } else {
                        st.center_y
                    },
                    1.0,
                ]);
            }
            colors.push(end.unwrap_or_else(|| ColorStateList::value_of(end_color)));
            st.gradient_colors = Some(colors);
            let angle = float("angle", st.angle as f32)? as i32;
            st.angle = if super::super::wrap_negative_angle_measurements() {
                ((angle % 360) + 360) % 360
            } else {
                angle % 360
            };
            if matches!(st.angle, 0 | 45 | 90 | 135 | 180 | 225 | 270 | 315) {
                st.orientation_angle = st.angle;
            } else if st.angle < 0 {
                st.orientation_angle = 270;
            }
            let radius = gradient_attribute(node, "gradientRadius");
            match radius.data_type {
                0 => {}
                6 => {
                    st.radius = tv::complex_to_fraction(radius.data, 1.0, 1.0);
                    st.radius_type = if radius.data & 0xf == 1 { 2 } else { 1 };
                }
                5 => {
                    st.radius = dimension("gradientRadius", st.radius)?;
                    st.radius_type = 0;
                }
                _ => {
                    st.radius = f32::from_bits(radius.data);
                    st.radius_type = 0;
                }
            }
        }
        3 => {
            if let Some(solid) = color_with_theme(authority, theme, node, "color")? {
                st.solid = Some(solid);
                st.gradient_colors = None;
                st.compute_opacity();
            } else {
                action = false;
            }
        }
        4 => {
            st.stroke_width = size("width", st.stroke_width.max(0))?;
            st.dash_width = dimension("dashWidth", st.dash_width)?;
            if let Some(color) = color_with_theme(authority, theme, node, "color")? {
                st.stroke_color = Some(color);
            }
            if st.dash_width != 0.0 {
                st.dash_gap = dimension("dashGap", st.dash_gap)?;
            } else {
                st.dash_gap = 0.0;
            }
            st.compute_opacity();
        }
        5 => {
            let radius = size("radius", st.corner_radius as i32)?;
            st.corner_radius = radius.max(0) as f32;
            st.corner_radii = None;
            let tl = size("topLeftRadius", radius)?;
            let tr = size("topRightRadius", radius)?;
            let bl = size("bottomLeftRadius", radius)?;
            let br = size("bottomRightRadius", radius)?;
            if [tl, tr, bl, br].iter().any(|value| *value != radius) {
                st.corner_radii = Some([
                    tl as f32, tl as f32, tr as f32, tr as f32, br as f32, br as f32, bl as f32,
                    bl as f32,
                ]);
            }
            st.compute_opacity();
        }
        6 => {
            let padding = st
                .padding
                .get_or_insert_with(|| Arc::new(Mutex::new(Insets::default())));
            let old = *padding.lock().unwrap();
            let offset = |name, fallback| {
                ta::get_dimension_pixel_offset(
                    gradient_attribute(node, name),
                    fallback,
                    |unit, value| match theme { Some(theme) => theme.apply_dimension(unit, value),
                        None => resources.apply_dimension(unit, value) },
                )
            };
            let new = Insets {
                left: offset("left", old.left)?,
                top: offset("top", old.top)?,
                right: offset("right", old.right)?,
                bottom: offset("bottom", old.bottom)?,
            };
            *padding.lock().unwrap() = new;
        }
        _ => unreachable!(),
    }
    *shared.lock().unwrap() = st;
    Ok(action)
}
