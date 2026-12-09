// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AnimatedVectorDrawable's original streaming resource consumer.
use super::*;
use super::super::model::animated_vector::PendingAnimator;
use std::sync::Mutex;

pub(super) fn inflate(
    authority: &Arc<super::super::DrawableResourceAuthority>,
    xml: &mut CompiledResourceXml,
    name: Option<String>,
    line: u32,
    stack: &mut Vec<u32>,
    uptime: u64,
) -> Result<super::super::DrawableInstance, DrawableError> {
    let mut instance = super::super::DrawableInstance::uninflated_wrapper(
        Arc::new(simple_constant(
            DrawableKind::NativeAnimatedVector(Arc::new(Mutex::new(None))),
            -1,
            -1,
        )),
        authority.clone(),
        uptime,
    )?;
    let inner_depth = xml.depth()? + 1;
    let mut name = name;
    let mut line = line;
    let mut scale = 1.0;
    loop {
        if matches!(name.as_deref(), Some("animated-vector" | "target")) {
            let node = parse_node_header(xml, authority.theme.as_ref(), name.clone(), line)?;
            let id = |name| {
                framework_attribute_id(name)
                    .and_then(|id| node.styled.get(&id))
                    .map_or(0, |value| value.resource_id)
            };
            if node.name == "animated-vector" {
                let resource = id("drawable");
                if resource != 0 {
                    // This API is Resources.getDrawable(resource, theme), not TypedArray.getDrawable.
                    let child = inflate_live_resource(authority, resource, 0, stack, uptime)?
                        .ok_or_else(||DrawableError::Original(native_throwable_sdk::null_pointer_failure()))?;
                    scale = instance.animated_vector_replace_child(child)?;
                }
            } else {
                let target = match layer::selected(&node, "name").data_type {
                    0 => None,
                    3 => framework_attribute_id("name")
                        .and_then(|id| node.styled.get(&id))
                        .and_then(|value| value.string.clone()),
                    _ => {
                        return Err(node
                            .error("AnimatedVector target name string coercion is not attached"))
                    }
                };
                let resource = id("animation");
                if resource != 0 {
                    if authority.theme.is_some() {
                        return Err(node.error("themed AnimatorInflater and target property attachment are not implemented"));
                    }
                    let state = instance.animated_vector_state();
                    let mut state = state.lock().unwrap();
                    state
                        .as_mut()
                        .unwrap()
                        .pending
                        .get_or_insert_with(|| Vec::with_capacity(1))
                        .push(Arc::new(PendingAnimator {
                            resource_id: resource,
                            path_error_scale: scale,
                            target,
                        }));
                }
            }
        }
        let event = xml.next_event()?;
        if event.kind == CompiledXmlEventKind::EndDocument
            || (event.kind == CompiledXmlEventKind::EndTag && xml.depth()? < inner_depth)
        {
            break;
        }
        name = if event.kind == CompiledXmlEventKind::StartTag {
            event.name
        } else {
            None
        };
        line = event.line_number;
    }
    instance.animated_vector_finish_xml();
    Ok(instance)
}
