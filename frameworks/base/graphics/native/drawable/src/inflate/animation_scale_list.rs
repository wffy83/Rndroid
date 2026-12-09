// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original internal AnimationScaleListDrawable direct-item XML consumer.
use super::*;
use super::super::model::container::{ContainerOwnerState, ContainerSelection, ContainerState};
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
    let state = ContainerOwnerState {
        selection: ContainerSelection::AnimationScaleList(Default::default()),
        base: ContainerState::new(),
    };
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
    // Original root styleable is empty: no inherited selector visibility/theme fields.
    let _root =
        parse_node_header_with_styleable(xml, authority.theme.as_ref(), name, line, Some(&[]))?;
    {
        let shared = instance.selector_state();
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
            || event.name.as_deref() != Some("item")
        {
            continue;
        }
        let item = parse_node_header_with_styleable(
            xml,
            authority.theme.as_ref(),
            event.name,
            event.line_number,
            Some(&["drawable"]),
        )?;
        let value = layer::selected(&item, "drawable");
        if value.data_type == 2 {
            return Err(item.error("getDrawable cannot resolve a theme attribute"));
        }
        let mut child = if value.data_type != 0 {
            let source = framework_attribute_id("drawable")
                .and_then(|id| item.styled.get(&id))
                .and_then(|value| value.source.as_ref())
                .ok_or_else(|| item.error("drawable lacks its TypedArray value"))?;
            inflate_live_resolved(authority, source.as_resolved_value(), 0, stack, uptime)?
        } else {None};
        if child.is_none(){
            let mut event = xml.next_event()?;
            while event.kind == CompiledXmlEventKind::Text {
                event = xml.next_event()?;
            }
            if event.kind != CompiledXmlEventKind::StartTag {
                return Err(item.error("<item> tag requires a drawable attribute or child tag"));
            }
            child=Some(inflate_live_current_tag(
                authority,
                xml,
                event.name,
                event.line_number,
                0,
                stack,
                uptime,
            )?);
        }
        instance.selector_add_child(child.unwrap(), None, uptime)?;
    }
    instance.selector_on_state_change(uptime)?;
    Ok(instance)
}
