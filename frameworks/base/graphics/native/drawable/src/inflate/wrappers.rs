// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DrawableWrapper.inflate followed by the original InsetDrawable/ScaleDrawable update order.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use super::super::model::{InsetState, InsetValue, ScaleState, WrapperConstantState, WrapperState};
use native_framework_resources::typed_array::{self, AttributeValue};
use std::sync::Mutex;

pub(crate) const INSET: &[&str] = &["visible", "drawable", "inset", "insetLeft", "insetRight", "insetTop", "insetBottom"];
pub(crate) const SCALE: &[&str] = &["scaleWidth", "scaleHeight", "scaleGravity", "level", "drawable", "useIntrinsicSizeAsMinimum"];


fn numeric(value: Option<&Value>) -> AttributeValue {
    value.map_or_else(AttributeValue::default, |value| AttributeValue {
        data_type: u32::from(value.data_type),
        data: value.data,
        native_configurations: value.changing_configurations,
    })
}

fn selected<'a>(node: &'a XmlNode, name: &str) -> Option<&'a Value> {
    framework_attribute_id(name).and_then(|id| node.styled.get(&id))
}

pub(super) fn inflate(
    authority: &Arc<super::super::DrawableResourceAuthority>,
    node: &XmlNode,
    density_override: i32,
    stack: &mut Vec<u32>,
    tag: WrapperTag,
    xml: &mut CompiledResourceXml,
    uptime: u64,
) -> Result<super::super::DrawableInstance, DrawableError> {
    let resources = &authority.resources;
    let kind = match tag {
        WrapperTag::Inset => WrapperKind::Inset(InsetState {
            edges: std::array::from_fn(|_| Arc::new(InsetValue::new(0.0, 0))),
            theme_attrs: None,
        }),
        WrapperTag::Scale => WrapperKind::Scale(ScaleState {
            width: -1.0,
            height: -1.0,
            gravity: 3,
            use_intrinsic_size_as_min: false,
            initial_level: 0,
            theme_attrs: None,
        }),
        _ => return Err(node.error("this wrapper's live inflation owner is not attached")),
    };
    let state = Arc::new(std::sync::Mutex::new(WrapperConstantState {
        kind,
        child: None,
        base: WrapperState {
            theme_attrs: None,
            density: 160,
            source_density_override: 0,
        },
        changing_configurations: 0,
    }));
    // This is the original no-arg construction, not newDrawable on the result of inflation.
    let mut instance = super::super::DrawableInstance::uninflated_wrapper(
        Arc::new(simple_constant(
            DrawableKind::Wrapper {
                state: Arc::clone(&state),
            },
            -1,
            -1,
        )),
        Arc::clone(authority),
        uptime,
    )?;
    instance.source_density_override = density_override;

    // Drawable.inflate assigns mVisible directly, without setVisible's callback.
    instance.visible = typed_array::get_boolean(numeric(selected(node, "visible")), true)?;
    let drawable_value = selected(node, "drawable");
    let mut base_values = [numeric(drawable_value)];
    let configurations = typed_array::changing_configurations(&base_values);
    let base_theme_attrs = typed_array::extract_theme_attrs(&mut base_values);
    let density = resources.density_dpi();
    let density = if density == 0 { 160 } else { density };
    {
        let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
        // No-arg Inset dimensions are all zero, so the initial density change scales no values.
        state.set_density(density);
        state.base.source_density_override = instance.source_density_override;
        state.base.theme_attrs = base_theme_attrs.map(Arc::from);
        state.changing_configurations |= configurations;
    }
    if base_values[0].data_type != 0 || base_values[0].data == 1 {
        let child = if base_values[0].data_type == 0 {
            None
        } else {
            let value = drawable_value
                .and_then(|value| value.source.as_ref())
                .ok_or_else(|| {
                    node.error("wrapper drawable has no originating TypedArray value")
                })?;
            inflate_live_resolved(
                authority,
                value.as_resolved_value(),
                density_override,
                stack,
                uptime,
            )?.map(Box::new)
        };
        // The attribute's child is attached now, before seeking any nested XML tags.
        instance.attach_wrapped(child, uptime)?;
    }

    // DrawableWrapper.inflateChildDrawable constructs every nested child in stream order,
    // then attaches only the last one. The attribute child remains attached until this point.
    let mut last_child = None;
    let outer_depth = xml.depth()?;
    loop {
        let event = xml.next_event()?;
        match event.kind {
            CompiledXmlEventKind::StartTag => {
                last_child = Some(Box::new(inflate_live_current_tag(
                    authority,
                    xml,
                    event.name,
                    event.line_number,
                    density_override,
                    stack,
                    uptime,
                )?))
            }
            CompiledXmlEventKind::EndTag if xml.depth()? <= outer_depth => break,
            CompiledXmlEventKind::EndDocument => break,
            _ => {}
        }
    }
    if let Some(child) = last_child {
        instance.attach_wrapped(Some(child), uptime)?;
    }

    update_subclass(&state, node, &mut |unit, value| resources.apply_dimension(unit, value))?;
    if let Some(tag) = missing_required(&state, instance.wrapped.is_some()) {
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        {
            let mut message = xml.position_description().unwrap_or_else(|| "null".to_utf16_vec());
            message.extend(required_suffix(tag).encode_utf16());
            return Err(DrawableError::Original(xml_exception(&message)?.into_callback_failure()));
        }
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        return Err(node.error(&format!("<{}> requires a drawable", tag)));
    }
    let initial_level = match &state.lock().unwrap().kind {
        WrapperKind::Scale(scale) => Some(scale.initial_level), _ => None,
    };
    if let Some(level) = initial_level { instance.set_level(level)?; }
    Ok(instance)
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) fn base_theme_row(state:&Arc<Mutex<WrapperConstantState>>,node:&XmlNode)->AttributeValue {
    let mut values=[numeric(selected(node,"drawable"))];
    let changes=typed_array::changing_configurations(&values);
    let themes=typed_array::extract_theme_attrs(&mut values).map(Arc::from);
    let retired={let mut state=state.lock().unwrap();state.changing_configurations|=changes;
        std::mem::replace(&mut state.base.theme_attrs,themes)};drop(retired);values[0]
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) fn drawable_source(node:&XmlNode)->Result<&StyledResourceValue,DrawableError>{
    selected(node,"drawable").and_then(|value|value.source.as_ref())
        .ok_or_else(||node.error("wrapper drawable has no original TypedArray source"))
}

/// One retained subclass state; field commits precede subsequent fallible getters.
pub(crate) fn update_subclass(
    state: &Arc<Mutex<WrapperConstantState>>, node: &XmlNode,
    dimension: &mut dyn FnMut(u32, f32) -> Result<f32, native_framework_resources::PackageResourcesError>,
) -> Result<(), DrawableError> {
    let names = match &state.lock().unwrap().kind {
        WrapperKind::Inset(_) => INSET, WrapperKind::Scale(_) => SCALE,
        _ => return Err(node.error("this wrapper attribute owner is not attached")),
    };
    let mut ordered = names.to_vec();
    ordered.sort_unstable_by_key(|name| framework_attribute_id(name));
    let mut values: Vec<_> = ordered.iter().map(|name| numeric(selected(node, name))).collect();
    let changes = typed_array::changing_configurations(&values);
    let themes = typed_array::extract_theme_attrs(&mut values).map(Arc::from);
    let retired = {
        let mut state = state.lock().unwrap(); state.changing_configurations |= changes;
        match &mut state.kind {
            WrapperKind::Inset(inset) => std::mem::replace(&mut inset.theme_attrs, themes),
            WrapperKind::Scale(scale) => std::mem::replace(&mut scale.theme_attrs, themes),
            _ => unreachable!(),
        }
    }; drop(retired);
    let get = |name: &str| ordered.iter().position(|candidate| *candidate == name)
        .map_or_else(AttributeValue::default, |index| values[index]);
    let inset = matches!(state.lock().unwrap().kind, WrapperKind::Inset(_));
    if inset {
        if get("inset").data_type != 0 {
            let all = get_inset(get("inset"), &Arc::new(InsetValue::new(0.0, 0)), dimension)?;
            let retired = { let mut state = state.lock().unwrap();
                let WrapperKind::Inset(inset) = &mut state.kind else { unreachable!() };
                std::mem::replace(&mut inset.edges, std::array::from_fn(|_| all.clone())) };
            drop(retired);
        }
        for (index, name) in ["insetLeft", "insetTop", "insetRight", "insetBottom"].iter().enumerate() {
            let old = { let state = state.lock().unwrap();
                let WrapperKind::Inset(inset) = &state.kind else { unreachable!() }; inset.edges[index].clone() };
            let value = get_inset(get(name), &old, dimension)?;
            let retired = { let mut state = state.lock().unwrap();
                let WrapperKind::Inset(inset) = &mut state.kind else { unreachable!() };
                std::mem::replace(&mut inset.edges[index], value) }; drop(retired); drop(old);
        }
    } else {
        for name in ["scaleWidth", "scaleHeight", "scaleGravity", "useIntrinsicSizeAsMinimum", "level"] {
            // Retain only original primitive parameters across TypedArray/Float calls.
            let (width,height,gravity,initial_level,use_intrinsic_size_as_min) = { let state = state.lock().unwrap();
                let WrapperKind::Scale(scale) = &state.kind else { unreachable!() };
                (scale.width,scale.height,scale.gravity,scale.initial_level,scale.use_intrinsic_size_as_min) };
            match name {
                "scaleWidth" | "scaleHeight" => {
                    let default = if name == "scaleWidth" { width } else { height };
                    let value = get_percent(node, get(name), selected(node, name), default)?;
                    let mut state = state.lock().unwrap();
                    let WrapperKind::Scale(scale) = &mut state.kind else { unreachable!() };
                    if name == "scaleWidth" { scale.width = value; } else { scale.height = value; }
                }
                "scaleGravity" | "level" => {
                    let default = if name == "level" { initial_level } else { gravity };
                    let value = typed_array::get_int(get(name), default)?;
                    let mut state = state.lock().unwrap();
                    let WrapperKind::Scale(scale) = &mut state.kind else { unreachable!() };
                    if name == "level" { scale.initial_level = value; } else { scale.gravity = value; }
                }
                _ => {
                    let value = typed_array::get_boolean(get(name), use_intrinsic_size_as_min)?;
                    let mut state = state.lock().unwrap();
                    let WrapperKind::Scale(scale) = &mut state.kind else { unreachable!() };
                    scale.use_intrinsic_size_as_min = value;
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn missing_required(state: &Arc<Mutex<WrapperConstantState>>, has_child: bool) -> Option<&'static str> {
    if has_child { return None; }
    let state = state.lock().unwrap();
    let (tag, names, attrs) = match &state.kind {
        WrapperKind::Inset(inset) => ("inset", INSET, &inset.theme_attrs),
        WrapperKind::Scale(scale) => ("scale", SCALE, &scale.theme_attrs),
        _ => return None,
    };
    let drawable = framework_attribute_id("drawable");
    let index = names.iter().filter(|name| framework_attribute_id(name) < drawable).count();
    if attrs.as_ref().map_or(true, |attrs| attrs[index] == 0) { Some(tag) } else { None }
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) fn required_suffix(tag: &str) -> String {
    format!(": <{}> tag requires a 'drawable' attribute or child tag defining a drawable", tag)
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) fn xml_exception(message: &[u16]) -> Result<native_throwable_sdk::Throwable, DrawableError> {
    native_core_libart::native_xml_pull_parser_exception::new_message(Some(message)).map_err(DrawableError::Original)
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) fn theme_required_failure(tag: &str) -> Result<(), DrawableError> {
    let message = format!("<internal>{}", required_suffix(tag)).to_utf16_vec();
    let xml = xml_exception(&message)?;
    let outer = native_throwable_sdk::runtime_exception_cause_checked(xml.into_cause())
        .map_err(DrawableError::Original)?;
    // This is the fresh Core error above; no readout has escaped its owner.
    let outer = unsafe { super::super::suppress_native_diagnostic_trace(outer) }?;
    Err(DrawableError::Original(outer.into_callback_failure()))
}

fn get_inset(
    value: AttributeValue,
    default: &Arc<InsetValue>,
    dimension: &mut dyn FnMut(u32, f32) -> Result<f32, native_framework_resources::PackageResourcesError>,
) -> Result<Arc<InsetValue>, DrawableError> {
    if value.data_type == u32::from(TYPE_FRACTION) {
        let fraction = typed_array::get_fraction(value, 1, 1, 0.0)?;
        if fraction >= 1.0 {
            return Err(DrawableError::Original(native_throwable_sdk::illegal_state_message(Some(
                &"Fraction cannot be larger than 1".to_utf16_vec()))));
        }
        return Ok(Arc::new(InsetValue::new(fraction, 0)));
    }
    let dimension = typed_array::get_dimension_pixel_offset(value, 0, dimension)?;
    // An explicit 0dp leaves the inherited inset in place. A fractional zero does not.
    if dimension == 0 {
        Ok(Arc::clone(default))
    } else {
        Ok(Arc::new(InsetValue::new(0.0, dimension)))
    }
}

fn get_percent(
    node: &XmlNode,
    value: AttributeValue,
    original: Option<&Value>,
    default: f32,
) -> Result<f32, DrawableError> {
    if value.data_type == 0 || value.data_type == u32::from(TYPE_FRACTION) {
        return Ok(typed_array::get_fraction(value, 1, 1, default)?);
    }
    let string = if value.data_type == u32::from(TYPE_STRING) {
        original.and_then(|value| value.string.clone())
    } else {
        native_framework_resources::typed_value::coerce_to_string(value.data_type as u8, value.data)
            .map_err(|_| {
                node.error("ScaleDrawable non-string floating point coercion is not attached")
            })?
    };
    let Some(number) = string.as_deref().and_then(|value| value.strip_suffix('%')) else {
        return Ok(default);
    };
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    {
        let units = number.to_utf16_vec();
        native_core_oj::native_float_parse_sdk_owner::parse_float(Some(&units))
            .map(|value| value / 100.0).map_err(DrawableError::Original)
    }
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    {
    // ScaleDrawable's reached string percentages are decimal. Preserve Java trim/suffix and
    // special-value spelling; do not accept Rust-only inf or silently default a malformed value.
    let number = number.trim_matches(|c: char| c <= '\u{20}');
    let unsigned = number.strip_prefix(['+', '-']).unwrap_or(number);
    if unsigned == "NaN" {
        return Ok(f32::NAN);
    }
    if unsigned == "Infinity" {
        return Ok(if number.starts_with('-') {
            f32::NEG_INFINITY
        } else {
            f32::INFINITY
        });
    }
    if unsigned.starts_with("0x") || unsigned.starts_with("0X") {
        return Err(
            node.error("ScaleDrawable hexadecimal floating point string branch is not attached")
        );
    }
    let number = number.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(number);
    if !number
        .bytes()
        .all(|c| c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'.' | b'e' | b'E'))
    {
        return Err(node.error("invalid ScaleDrawable percentage"));
    }
    number
        .parse::<f32>()
        .map(|value| value / 100.0)
        .map_err(|_| node.error("invalid ScaleDrawable percentage"))
}
}
