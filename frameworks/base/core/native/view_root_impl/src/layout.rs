// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original layout-in-layout requests, same-frame second pass and RunQueue tail.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

impl ViewRootImpl {
    pub(super) unsafe fn record_layout_request(&self, reference: &Reference)
        -> Result<bool, CallbackFailure> {
        let view = ViewReference::from_borrowed_reference(reference)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if view.view().parent()?.is_none() || view.view().attach_info().is_none() { return Ok(true); }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !fields.layout_requesters.iter().any(|entry| entry.same_instance(&view)) {
            fields.layout_requesters.try_reserve(1)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            // Own the admitted physical lease, rather than a second set of
            // declarations/subscriptions for the same original ArrayList.
            fields.layout_requesters.push(view.clone());
        }
        Ok(!fields.handling_layout_in_layout_request)
    }

    fn layout_requester_at(&self, index: usize) -> Result<ViewReference, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .layout_requesters.get(index).cloned()
            .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))
    }

    fn clear_layout_requesters(&self) {
        let old = std::mem::take(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).layout_requesters);
        // The selected/returned list has its own leases. Retire other targets
        // and their original owner/code only after leaving the storage lock.
        drop(old);
    }

    unsafe fn valid_layout_requesters(&self, second: bool)
        -> Result<Option<Arc<Vec<ViewReference>>>, CallbackFailure> {
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .layout_requesters.len();
        let mut valid = Vec::new();
        let result = (|| {
            for index in 0..count {
                let entry = self.layout_requester_at(index)?;
                let view = entry.view();
                let accepted = (|| {
                    if view.attach_info().is_none() || view.parent()?.is_none()
                        || (!second && !view.is_layout_requested()) { return Ok(false); }
                    let mut ancestor = Some(view.clone());
                    while let Some(view) = ancestor {
                        if view.visibility() == 8 { return Ok(false); }
                        ancestor = view.parent()?.and_then(|parent| parent.field_view());
                    }
                    Ok(true)
                })()?;
                if accepted {
                    valid.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    // Original valid.add(view) keeps the same independently
                    // admitted receiver before the resident list is cleared.
                    valid.push(entry);
                }
            }
            if !second {
                for index in 0..count {
                    let entry = self.layout_requester_at(index)?;
                    let mut ancestor = Some(entry.view().clone());
                    while let Some(view) = ancestor {
                        if !view.is_layout_requested() { break; }
                        view.clear_force_layout_flag();
                        ancestor = view.parent()?
                            .and_then(|parent| parent.field_view());
                    }
                }
            }
            self.clear_layout_requesters();
            Ok::<_, CallbackFailure>(())
        })();
        let valid = Arc::new(valid);
        result?;
        Ok(if valid.is_empty() { None } else { Some(valid) })
    }

    pub(super) unsafe fn perform_layout(&self, params: &WindowAttributes,
        desired_width: i32, desired_height: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.scroll_may_change = true;
            fields.in_layout = true;
        }
        let host = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.clone();
        let Some(host) = host else { return Ok(()); };
        let host = host.rooted()?;
        native_trace_client::trace_begin(1 << 3, Some("layout"));
        let laid_out = (|| {
            host.layout(0, 0, host.view().measured_width(), host.view().measured_height())?;
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).in_layout = false;
            if !self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_requesters.is_empty() {
                if let Some(valid) = self.valid_layout_requesters(false)? {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .handling_layout_in_layout_request = true;
                    let second_pass = (|| {
                        for view in valid.iter() { request_again(view, false)?; }
                        // Original host is captured, but Resources come from
                        // the current mView after those reentrant requests.
                        let resources = {
                            let current = self.live_view()?;
                            let result = (|| {
                                let context = current.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                                context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
                            })();
                            result?
                        };
                        self.measure_hierarchy(&host, params, &resources, desired_width, desired_height, false)?;
                        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_layout = true;
                        host.layout(0, 0, host.view().measured_width(), host.view().measured_height())?;
                        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                            .handling_layout_in_layout_request = false;
                        self.valid_layout_requesters(true)
                    })()?;
                    // The first accepted list spans the second getValid RHS,
                    // including its clear/failure. Its replacement may escape.
                    drop(valid);
                    if let Some(requesters) = second_pass {
                        // Original target evaluation precedes construction of
                        // the anonymous Runnable capturing finalRequesters.
                        let queue = traversal::get_run_queue()?;
                        let body = Arc::new(DeferredRequests {
                            views: requesters, _root: self.rooted() });
                        let action = Arc::new(LayoutRequestAction {
                            body: body.clone(), token: native_handler_runtime::CallbackToken::new() });
                        queue.read().post(Some(action))?;
                    }
                }
            }
            Ok::<_, CallbackFailure>(())
        })();
        native_trace_client::trace_end(1 << 3);
        laid_out?;
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).in_layout = false;
        Ok(())
    }
}

unsafe fn request_again(view: &ViewReference, next_frame: bool) -> Result<(), CallbackFailure> {
    let mut message = "requestLayout() improperly called by ".to_utf16_vec();
    message.extend(view.allocation()?.to_string_utf16()?);
    message.extend(if next_frame {
        " during second layout pass: posting in next frame"
    } else { " during layout: running second layout pass" }.encode_utf16());
    let _written = native_log_println::println(5, &"View".to_utf16_vec(), &message);
    view.view().request_layout()
}

// Keep the original enclosing Root and captured Views, without issuing another
// Root field graph. Each actual View lease carries its own component/code.
struct DeferredRequests { views: Arc<Vec<ViewReference>>, _root: Arc<ViewRootImpl> }
struct LayoutRequestAction { body: Arc<DeferredRequests>, token: native_handler_runtime::CallbackToken }
impl crate::native_view::QueuedViewAction for LayoutRequestAction {
    fn callback_token(&self) -> native_handler_runtime::CallbackToken { self.token }

    fn snapshot_root(&self) -> Result<Option<crate::native_view::QueuedActionRoot>, CallbackFailure> {
        Ok(Some(crate::native_view::QueuedActionRoot::new(self.body.clone(), None)))
    }

    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        for view in self.body.views.iter() { request_again(view, true)?; } Ok(())
    }
}
