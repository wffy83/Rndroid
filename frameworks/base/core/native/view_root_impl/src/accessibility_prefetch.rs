// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilityInteractionController's bounded prefetch of real View nodes.
use super::{AccessibilityNode, AttachInfo, Result, ViewBinding, ViewRootImpl, PREFETCH_UNINTERRUPTIBLE};
use std::{collections::VecDeque, sync::Arc};

const PREFETCH_ANCESTORS: i32 = 1;
const PREFETCH_SIBLINGS: i32 = 2;
const PREFETCH_HYBRID: i32 = 4;
const PREFETCH_DEPTH_FIRST: i32 = 8;
const PREFETCH_BREADTH_FIRST: i32 = 16;
const MAX_NODES: usize = 50;

pub(super) unsafe fn collect(root: &ViewRootImpl, window: &ViewBinding, attach: &Arc<AttachInfo>,
    flags: i32, start: &AccessibilityNode, nodes: &mut Vec<AccessibilityNode>,
) -> Result<()> {
    let interruptible = flags & PREFETCH_UNINTERRUPTIBLE == 0;
    let mut visit = Prefetch { root, window, attach, flags, nodes,
        remaining: MAX_NODES - usize::from(!interruptible), interruptible };
    unsafe {
        if flags & (PREFETCH_ANCESTORS | PREFETCH_SIBLINGS) != 0 {
            visit.ancestors_and_siblings(start)?;
        }
        if flags & PREFETCH_HYBRID != 0 {
            visit.hybrid(&start.children)?;
        }
        if flags & (PREFETCH_DEPTH_FIRST | PREFETCH_BREADTH_FIRST) != 0 {
            visit.traverse(&start.children)?;
        }
    }
    Ok(())
}

struct Prefetch<'a> {
    root: &'a ViewRootImpl,
    window: &'a ViewBinding,
    attach: &'a Arc<AttachInfo>,
    flags: i32,
    nodes: &'a mut Vec<AccessibilityNode>,
    remaining: usize,
    interruptible: bool,
}

impl Prefetch<'_> {
    fn stopped(&self) -> bool {
        self.remaining == 0 || (self.interruptible
            && self.root.accessibility_interaction_handler().has_messages_or_callbacks())
    }

    unsafe fn load(&mut self, id: i64) -> Result<Option<AccessibilityNode>> {
        if self.stopped() || id as i32 == i32::MAX { return Ok(None); }
        let Some(view) = self.root.resolve_accessibility_view(id, self.flags, self.window, self.attach)?
            else { return Ok(None); };
        let node = unsafe { view.accessibility_node()? };
        self.remaining -= 1;
        Ok(Some(node))
    }

    unsafe fn ancestors_and_siblings(&mut self, start: &AccessibilityNode) -> Result<()> {
        let Some(parent) = (unsafe { self.load(start.parent)? }) else { return Ok(()); };
        let grandparents = parent.parent;
        let siblings = if self.flags & PREFETCH_SIBLINGS != 0 { parent.children.clone() } else { Vec::new() };
        self.nodes.push(parent);
        if self.flags & PREFETCH_ANCESTORS != 0 {
            let mut parent_id = grandparents;
            while let Some(parent) = unsafe { self.load(parent_id)? } {
                parent_id = parent.parent;
                self.nodes.push(parent);
            }
        }
        for sibling in siblings {
            if self.stopped() { break; }
            if sibling != start.source {
                if let Some(node) = unsafe { self.load(sibling)? } { self.nodes.push(node); }
            }
        }
        Ok(())
    }

    unsafe fn hybrid(&mut self, children: &[i64]) -> Result<()> {
        let start = self.nodes.len();
        for id in children {
            if self.stopped() { break; }
            if let Some(node) = unsafe { self.load(*id)? } { self.nodes.push(node); }
        }
        let end = self.nodes.len();
        for index in start..end {
            if self.stopped() { break; }
            let children = std::mem::take(&mut self.nodes[index].children);
            let result = unsafe { self.hybrid(&children) };
            self.nodes[index].children = children;
            result?;
        }
        Ok(())
    }

    unsafe fn traverse(&mut self, children: &[i64]) -> Result<()> {
        if self.stopped() { return Ok(()); }
        let depth_first = self.flags & PREFETCH_DEPTH_FIRST != 0;
        let mut pending = VecDeque::from_iter(children.iter().copied());
        while !self.stopped() {
            let Some(id) = pending.pop_front() else { break; };
            let Some(node) = (unsafe { self.load(id)? }) else { continue; };
            if depth_first {
                for child in node.children.iter().rev() { pending.push_front(*child); }
            } else {
                pending.extend(node.children.iter().copied());
            }
            self.nodes.push(node);
        }
        Ok(())
    }
}
