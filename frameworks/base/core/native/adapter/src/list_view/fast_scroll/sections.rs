// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/FastScroller.java
//   Copyright (C) 2008 The Android Open Source Project

//! FastScroller's SectionIndexer view of the original adapter and its fixed header rows.
use super::{FastScroller, ListView, Result};
use crate::{
    native_adapter::{
        filter::object_string,
        header_view::WrapperListAdapter,
        section_indexer::Sections,
        AdapterItem, ListAdapter,
    },
    native_spannable::{PlainText, TextRef},
};
use std::sync::{Arc, PoisonError};

#[derive(Default)]
pub(super) struct SectionData {
    /// Same wrapped adapter / retained / section functions / adapter replacement or scroller retirement.
    pub(super) adapter: Option<Arc<dyn ListAdapter>>,
    /// The indexer's once-returned array / retained / preview text / replacement or scroller retirement.
    labels: Option<Sections>,
    headers: i32,
}

impl SectionData {
    fn section_count(&self) -> Option<i32> {
        self.labels.as_ref().map(|labels| {
            labels.lock().unwrap_or_else(PoisonError::into_inner).len() as i32
        })
    }
}

impl FastScroller {
    pub(super) fn reload_sections(&self, list: &ListView) -> Result<bool> {
        let mut adapter = list.binding.adapter();
        let headers = if let Some(wrapper) = adapter
            .as_ref()
            .and_then(|adapter| adapter.header_view_adapter())
        {
            let headers = wrapper.headers_count();
            adapter = wrapper.wrapped_adapter();
            headers
        } else {
            0
        };
        // Publish the actual adapter before getSections(). A notification from
        // that callback invalidates the source for the next lookup.
        let (revision, previous) = {
            let mut state = self.state();
            state.sections_dirty = false;
            state.sections_revision = state.sections_revision.wrapping_add(1);
            let source = SectionData { adapter: adapter.clone(), labels: None, headers };
            (state.sections_revision, std::mem::replace(&mut state.sections, source))
        };
        let labels = adapter
            .as_ref()
            .and_then(|adapter| adapter.section_indexer())
            .map_or(Ok(None), |indexer| indexer.sections())
            .inspect_err(|_| {
                let mut state = self.state();
                if state.sections_revision == revision {
                    state.sections_dirty = true;
                }
            })?;
        let current = {
            let mut state = self.state();
            if state.sections_revision == revision {
                state.sections.labels = labels;
                true
            } else {
                false
            }
        };
        drop(previous);
        Ok(current)
    }

    pub(super) fn drag_target(&self, fraction: f32, total: i32) -> Result<(i32, i32)> {
        let (adapter, count, headers) = {
            let state = self.state();
            let sections = &state.sections;
            (sections.adapter.clone(), sections.section_count().unwrap_or(0), sections.headers)
        };
        if count <= 1 {
            return Ok((
                ((fraction * total as f32) as i32)
                    .max(0)
                    .min(total.wrapping_sub(1))
                    .wrapping_add(headers),
                -1,
            ));
        }
        let indexer = adapter.as_ref().and_then(|adapter| adapter.section_indexer())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let exact = ((fraction * count as f32) as i32).clamp(0, count - 1);
        let start = indexer.position_for_section(exact)?;
        let end = if exact < count - 1 {
            indexer.position_for_section(exact + 1)?
        } else {
            total
        };
        let (mut previous, mut previous_row, mut current) = (exact, start, exact);
        if start == end {
            let mut section = exact;
            while section > 0 {
                section -= 1;
                previous_row = indexer.position_for_section(section)?;
                if previous_row != start {
                    previous = section;
                    current = section;
                    break;
                }
                if section == 0 {
                    current = 0;
                }
            }
        }
        let mut next = exact + 1;
        while next + 1 < count && indexer.position_for_section(next + 1)? == end {
            next += 1;
        }
        let low = previous as f32 / count as f32;
        let high = next as f32 / count as f32;
        let snap = if total == 0 {
            f32::MAX
        } else {
            0.125 / total as f32
        };
        let row = if previous == exact && fraction - low < snap {
            previous_row
        } else {
            previous_row.wrapping_add(
                (end.wrapping_sub(previous_row) as f32 * (fraction - low) / (high - low)) as i32,
            )
        };
        Ok((
            row.max(0)
                .min(total.wrapping_sub(1))
                .wrapping_add(headers),
            current,
        ))
    }

    pub(super) fn progress_from_items(
        &self,
        list: &ListView,
        first: i32,
        visible: i32,
        total: i32,
    ) -> Result<Option<f32>> {
        let (adapter, dirty) = {
            let state = self.state();
            (state.sections.adapter.clone(), state.sections_dirty)
        };
        // AOSP retains the old indexer for this calculation, including the
        // proportional fallback the first time an indexer becomes available.
        let indexer = adapter.as_ref().and_then(|adapter| adapter.section_indexer());
        if (dirty || indexer.is_none()) && !self.reload_sections(list)? {
            return Ok(None);
        }
        if visible == 0 || total == 0 {
            return Ok(Some(0.0));
        }
        let (headers, section_count, revision) = {
            let state = self.state();
            (state.sections.headers, state.sections.section_count().unwrap_or(0), state.sections_revision)
        };
        let Some(indexer) = indexer.filter(|_| section_count > 0 && self.match_drag) else {
            return Ok(Some(if visible == total {
                0.0
            } else {
                first as f32 / total.wrapping_sub(visible) as f32
            }));
        };
        let first = first.wrapping_sub(headers);
        let total = total.wrapping_sub(headers);
        if first < 0 {
            return Ok(Some(0.0));
        }
        let view = list.base.view();
        let partial = list.child(0)?.map_or(0.0, |child| {
            let [_, top, _, bottom] = child.view().bounds();
            let height = bottom.wrapping_sub(top);
            if height == 0 { 0.0 } else { view.padding()[1].wrapping_sub(top) as f32 / height as f32 }
        });
        let section = indexer.section_for_position(first)?;
        let start = indexer.position_for_section(section)?;
        let end = if section < section_count - 1 {
            indexer.position_for_section(section + 1)?
        } else {
            total
        };
        if self.state().sections_revision != revision {
            return Ok(None);
        }
        let within = if end == start {
            0.0
        } else {
            (first.wrapping_sub(start) as f32 + partial) / end.wrapping_sub(start) as f32
        };
        let mut result = (section as f32 + within) / section_count as f32;
        if first > 0 && first.wrapping_add(visible) == total {
            let last = list.required_child(visible - 1)?;
            let [_, top, _, bottom] = last.view().bounds();
            let height = bottom.wrapping_sub(top);
            let visible = view.height().wrapping_sub(top);
            let padding_bottom = view.padding()[3];
            let (size, visible) = if list.base.group().clip_to_padding() {
                (height, visible.wrapping_sub(padding_bottom))
            } else {
                (height.wrapping_add(padding_bottom), visible)
            };
            if size > 0 && visible > 0 {
                result += (1.0 - result) * (visible as f32 / size as f32);
            }
        }
        Ok(Some(result))
    }

    pub(super) fn section_label(&self, section: i32) -> Result<Option<TextRef>> {
        let item = self.state().sections.labels.as_ref().and_then(|labels| {
            let labels = labels.lock().unwrap_or_else(PoisonError::into_inner);
            labels.get(section as usize).cloned().flatten()
        });
        match item {
            Some(AdapterItem::Text(text)) => Ok(Some(PlainText::from_value(
                text.rooted().text().string_value()?,
            ))),
            Some(AdapterItem::Object(object)) => Ok(object_string(&object)?.map(PlainText::from_value)),
            None => Ok(None),
        }
    }
}
