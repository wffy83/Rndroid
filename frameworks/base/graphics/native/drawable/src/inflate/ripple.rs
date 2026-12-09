// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RippleDrawable's saved root attributes around original LayerDrawable inflation.
use super::*;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::super::model::{layer::LayerState, ripple::RippleState};
use native_framework_resources::typed_array::{self as ta, AttributeValue};
use std::sync::Mutex;

pub(super) fn inflate(
    authority: &Arc<super::super::DrawableResourceAuthority>,
    xml: &mut CompiledResourceXml,
    name: Option<String>,
    line: u32,
    density_override: i32,
    stack: &mut Vec<u32>,
    uptime: u64,
) -> Result<super::super::DrawableInstance, DrawableError> {
    // Argument construction precedes the implicit LayerDrawable constructor and body copy.
    let mut state = LayerState::new();
    state.ripple = Some(RippleState::new());
    let mut instance = super::super::DrawableInstance::uninflated_wrapper(
        Arc::new(simple_constant(
            DrawableKind::Ripple(Arc::new(Mutex::new(state))),
            -1,
            -1,
        )),
        authority.clone(),
        uptime,
    )?;
    instance.source_density_override = density_override;
    let root = parse_node_header(xml, authority.theme.as_ref(), name, line)?;
    instance.layer_state().lock().unwrap().padding_mode = 1;
    layer::inflate_existing(authority, &mut instance, xml, &root, stack, uptime)?;

    let mut ids = ["color", "effectColor", "radius"]
        .iter()
        .filter_map(|name| framework_attribute_id(name))
        .collect::<Vec<_>>();
    ids.sort_unstable();
    let mut values = ids
        .iter()
        .map(|id| {
            root.styled
                .get(id)
                .map_or_else(AttributeValue::default, |value| AttributeValue {
                    data_type: u32::from(value.data_type),
                    data: value.data,
                    native_configurations: value.changing_configurations,
                })
        })
        .collect::<Vec<_>>();
    let changes = ta::changing_configurations(&values);
    let themes = ta::extract_theme_attrs(&mut values).map(Arc::from);
    let shared = instance.layer_state();
    {
        let mut state = shared.lock().unwrap();
        state.changing_configurations |= changes;
        state.ripple.as_mut().unwrap().touch_theme_attrs = themes;
    }
    // Do not hold LayerState while the original ResourcesImpl resolves a complex color.
    if let Some(color) = color(authority, &root, "color")? {
        shared.lock().unwrap().ripple.as_mut().unwrap().color = color;
    }
    if let Some(color) = color(authority, &root, "effectColor")? {
        shared.lock().unwrap().ripple.as_mut().unwrap().effect_color = color;
    }
    let radius = shared.lock().unwrap().ripple.as_ref().unwrap().radius;
    let radius = gradient_dimension_pixel_size(&authority.resources, &root, "radius", radius)?;
    shared.lock().unwrap().ripple.as_mut().unwrap().radius = radius;
    // Constructor mColor is always non-null; missing/unresolved XML retains MAGENTA.
    // Thus verifyRequiredAttributes cannot fail in this constructor-only entry.
    instance.ripple_update_mask();
    Ok(instance)
}

fn color(
    authority: &super::super::DrawableResourceAuthority,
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
    let value = framework_attribute_id(name)
        .and_then(|id| node.styled.get(&id))
        .and_then(|value| value.source.as_ref())
        .ok_or_else(|| node.error("ripple color has no originating TypedArray value"))?;
    if let Some(resources) = &authority.color_resources {
        return resources.load_color(&value.as_resolved_value()).map(Some)
            .map_err(DrawableError::Resource);
    }
    super::load_system_color(&value.as_resolved_value()).map(Some).map_err(DrawableError::Resource)
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) fn apply_theme(shared:&Arc<Mutex<LayerState>>,theme:super::super::DrawableThemeRef<'_>)
    ->Result<(),DrawableError>{
    let themes=shared.lock().unwrap().ripple.as_ref().unwrap().touch_theme_attrs.clone();
    if let Some(values)=themes{
        let node=super::layer::resolve_row("ripple",&["color","effectColor","radius"],&values,theme)?;
        let(changes,themes)=super::layer::row(&node,&["color","effectColor","radius"]);
        let old={let mut state=shared.lock().unwrap();state.changing_configurations|=changes;
            std::mem::replace(&mut state.ripple.as_mut().unwrap().touch_theme_attrs,themes)};drop(old);
        for(name,effect)in[("color",false),("effectColor",true)]{
            let value=gradient_attribute(&node,name);
            if value.data_type==0{continue;}
            let color=if(28..=31).contains(&value.data_type){ColorStateList::value_of(value.data)}else{
                let source=framework_attribute_id(name).and_then(|id|node.styled.get(&id))
                    .and_then(|value|value.source.as_ref()).ok_or_else(||node.error("ripple color has no TypedArray value"))?;
                theme.load_color(&source.as_resolved_value())?};
            let old={let mut state=shared.lock().unwrap();let ripple=state.ripple.as_mut().unwrap();
                if effect{std::mem::replace(&mut ripple.effect_color,color)}else{
                    std::mem::replace(&mut ripple.color,color)}};drop(old);
        }
        let old=shared.lock().unwrap().ripple.as_ref().unwrap().radius;
        let radius=ta::get_dimension_pixel_size(gradient_attribute(&node,"radius"),old,
            |unit,value|theme.apply_dimension(unit,value))?;
        shared.lock().unwrap().ripple.as_mut().unwrap().radius=radius;
        // Constructor's mColor is non-null MAGENTA; verifyRequiredAttributes
        // cannot throw for this represented field, including unresolved rows.
    }
    let color=shared.lock().unwrap().ripple.as_ref().unwrap().color.clone();
    if color.can_apply_theme(){let color=theme.obtain_color(&color)?;
        let old=std::mem::replace(&mut shared.lock().unwrap().ripple.as_mut().unwrap().color,color);drop(old);}
    Ok(())
}
