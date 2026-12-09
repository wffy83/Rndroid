// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StateListDrawable's direct-item streaming consumer (not an eager XML tree).
use super::*;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::super::model::container::ContainerOwnerState;
use native_framework_resources::typed_array as ta;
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
    let animated = name.as_deref() == Some("animated-selector");
    let mut state = ContainerOwnerState::new();
    if animated {
        state.state_list_mut().animated =
            Some(super::super::model::animated_selector::AnimatedState::default());
    }
    let mut instance = super::super::DrawableInstance::uninflated_wrapper(
        Arc::new(simple_constant(
            DrawableKind::LiveContainer(Arc::new(Mutex::new(state))),
            -1,
            -1,
        )),
        authority.clone(),
        uptime,
    )?;
    instance.source_density_override = density_override;
    let root = parse_node_header(xml, authority.theme.as_ref(), name, line)?;
    instance.visible = ta::get_boolean(layer::selected(&root, "visible"), true)?;
    let (configurations, themes) = layer::row(&root, attribute_names_for_tag("selector"));
    let shared = instance.selector_state();
    {
        let mut state = shared.lock().unwrap();
        state.changing_configurations |= configurations;
        if let Some(animated) = &mut state.state_list_mut().animated {
            animated.theme_attrs = themes;
        } else {
            state.state_list_mut().theme_attrs = themes;
        }
        state.variable_padding = ta::get_boolean(
            gradient_attribute(&root, "variablePadding"),
            state.variable_padding,
        )?;
        state.constant_size = ta::get_boolean(
            gradient_attribute(&root, "constantSize"),
            state.constant_size,
        )?;
        state.enter_fade = ta::get_int(
            gradient_attribute(&root, "enterFadeDuration"),
            state.enter_fade,
        )?;
        state.exit_fade = ta::get_int(
            gradient_attribute(&root, "exitFadeDuration"),
            state.exit_fade,
        )?;
        if !animated {
            state.dither = ta::get_boolean(gradient_attribute(&root, "dither"), state.dither)?;
            state.auto_mirrored = ta::get_boolean(
                gradient_attribute(&root, "autoMirrored"),
                state.auto_mirrored,
            )?;
        }
    }
    if animated {
        let dither = shared.lock().unwrap().dither;
        instance.set_dither(ta::get_boolean(
            gradient_attribute(&root, "dither"),
            dither,
        )?)?;
        let mirrored = shared.lock().unwrap().auto_mirrored;
        instance.set_auto_mirrored(ta::get_boolean(
            gradient_attribute(&root, "autoMirrored"),
            mirrored,
        )?)?;
    }
    {
        let mut state = shared.lock().unwrap();
        let density = authority.resources.density_dpi();
        state.density = if density == 0 { 160 } else { density };
        state.source_resources = Some(authority.resources.clone());
    }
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
        if event.kind != CompiledXmlEventKind::StartTag
            || depth != inner_depth
            || (event.name.as_deref() != Some("item")
                && !(animated && event.name.as_deref() == Some("transition")))
        {
            continue;
        }
        let item = parse_node_header(xml, authority.theme.as_ref(), event.name, event.line_number)?;
        let transition = item.name == "transition";
        let resource_id = |name: &str| {
            framework_attribute_id(name)
                .and_then(|id| item.styled.get(&id))
                .map_or(0, |value| value.resource_id as i32)
        };
        // The two original typed rows are read before getDrawable and parser movement.
        let (id, from, to, reversible) = if transition {
            (
                0,
                resource_id("fromId"),
                resource_id("toId"),
                ta::get_boolean(layer::selected(&item, "reversible"), false)?,
            )
        } else if animated {
            (resource_id("id"), 0, 0, false)
        } else {
            (0, 0, 0, false)
        };
        // getDrawable precedes raw state extraction, which precedes nested parser movement.
        let value = layer::selected(&item, "drawable");
        if value.data_type == 2 {
            return Err(item.error("getDrawable cannot resolve a theme attribute"));
        }
        let mut child = if value.data_type == 0 {
            None
        } else {
            let source = framework_attribute_id("drawable")
                .and_then(|id| item.styled.get(&id))
                .and_then(|v| v.source.as_ref())
                .ok_or_else(|| item.error("selector drawable lacks its TypedArray value"))?;
            inflate_live_resolved(
                authority,
                source.as_resolved_value(),
                0,
                stack,
                uptime,
            )?
        };
        let states = if transition {
            None
        } else {
            Some(
                item.raw_attrs
                    .iter()
                    .filter_map(|attr| {
                        let id = attr.name_resource_id;
                        if id == 0
                            || Some(id) == framework_attribute_id("drawable")
                            || Some(id) == framework_attribute_id("id")
                        {
                            None
                        } else {
                            let enabled = matches!(attr.data_type, TYPE_INT_DEC..=TYPE_LAST_COLOR)
                                && attr.data != 0;
                            Some(if enabled {
                                id as i32
                            } else {
                                (id as i32).wrapping_neg()
                            })
                        }
                    })
                    .collect(),
            )
        };
        if child.is_none() {
            let mut event = xml.next_event()?;
            while event.kind == CompiledXmlEventKind::Text {
                event = xml.next_event()?;
            }
            if event.kind != CompiledXmlEventKind::StartTag {
                return Err(item.error("<item> tag requires a drawable attribute or child tag"));
            }
            child = Some(inflate_live_current_tag(
                authority,
                xml,
                event.name,
                event.line_number,
                0,
                stack,
                uptime,
            )?);
        }
        let index = instance.selector_add_child(child.unwrap(), states, uptime)?;
        if animated {
            let animated_state = shared
                .lock()
                .unwrap()
                .state_list()
                .animated
                .clone()
                .unwrap();
            if transition {
                animated_state.add_transition(from, to, index, reversible);
            } else {
                animated_state.state_ids.lock().unwrap().insert(index, id);
            }
        }
    }
    instance.selector_on_state_change(uptime)?;
    Ok(instance)
}
