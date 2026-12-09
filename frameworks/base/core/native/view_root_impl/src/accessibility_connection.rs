// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The IAccessibilityInteractionConnection of this original ViewRoot.
use super::ViewRootImpl;
use binder::binder_impl::{Binder, BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY};
use binder::{declare_binder_interface, BinderFeatures, Interface, SpIBinder, Status, StatusCode};
use crate::{
    native_accessibility_node_info::{AccessibilityNode, HOST_VIEW_ID},
    native_bundle_object::BundleReference,
    native_graphics_matrix_client::{Matrix, RectF},
    native_graphics_region_client::Region,
    native_message::RustMessageCallback,
    native_view::{find_accessibility_view, AttachInfo, ViewBinding, ViewReference},
};
use native_binder_failure_sdk::{callback_failure_to_status, status_to_callback_failure, transact_with_descriptor};
use crate::native_binder_death::proxy;
use native_handler_runtime::{CallbackFailure, CallbackToken};
use std::sync::{Arc, Mutex, Weak};

#[path = "accessibility_prefetch.rs"]
mod prefetch;

const DESCRIPTOR: &str = "android.view.accessibility.IAccessibilityInteractionConnection";
const CALLBACK_DESCRIPTOR: &[u16] = crate::native_view::declaration_name!(
    "android.view.accessibility.IAccessibilityInteractionConnectionCallback");
const ROOT_ITEM_ID: i32 = i32::MAX - 1;
const PREFETCH_UNINTERRUPTIBLE: i32 = 0x20;
const SERVICE_IS_ACCESSIBILITY_TOOL: i32 = 0x200;
const FIND_NODE: u32 = FIRST_CALL_TRANSACTION;
const FIND_BY_VIEW_ID: u32 = FIRST_CALL_TRANSACTION + 1;
const FIND_BY_TEXT: u32 = FIRST_CALL_TRANSACTION + 2;
const FIND_FOCUS: u32 = FIRST_CALL_TRANSACTION + 3;
const FOCUS_SEARCH: u32 = FIRST_CALL_TRANSACTION + 4;
const PERFORM_ACTION: u32 = FIRST_CALL_TRANSACTION + 5;
const CLEAR_FOCUS: u32 = FIRST_CALL_TRANSACTION + 6;
const NOTIFY_OUTSIDE_TOUCH: u32 = FIRST_CALL_TRANSACTION + 7;

type Result<T> = std::result::Result<T, CallbackFailure>;

enum NodeOperation {
    ById,
    ByViewId(Option<Vec<u16>>),
    ByText(Option<Vec<u16>>),
    FindFocus(i32),
    FocusSearch(i32),
}

struct NodeRequest {
    operation: NodeOperation,
    node_id: i64,
    region: Option<Region>,
    interaction_id: i32,
    callback: Option<SpIBinder>,
    flags: i32,
    interrogating_pid: i32,
    interrogating_tid: i64,
    magnification: Option<[f32; 3]>,
    matrix: Option<Vec<f32>>,
    arguments: Option<BundleReference>,
}

impl NodeRequest {
    fn read(code: u32, data: &BorrowedParcel<'_>) -> Result<Self> {
        let node_id = read(data)?;
        let operation = match code {
            FIND_BY_VIEW_ID => NodeOperation::ByViewId(proxy::read_string16_original(data)?),
            FIND_BY_TEXT => NodeOperation::ByText(proxy::read_string16_original(data)?),
            FIND_FOCUS => NodeOperation::FindFocus(read(data)?),
            FOCUS_SEARCH => NodeOperation::FocusSearch(read(data)?),
            _ => NodeOperation::ById,
        };
        let region = if read::<i32>(data)? != 0 { Some(Region::read_from_parcel(data)?) } else { None };
        let interaction_id = read(data)?;
        let callback = read(data)?;
        let flags = read(data)?;
        let interrogating_pid = read(data)?;
        let interrogating_tid = read(data)?;
        let magnification = if read::<i32>(data)? != 0 {
            Some([read(data)?, read(data)?, read(data)?])
        } else { None };
        let matrix = read(data)?;
        let arguments = if matches!(operation, NodeOperation::ById) && read::<i32>(data)? != 0 {
            BundleReference::read_nullable(data)?
        } else { None };
        crate::native_parcel_owner::enforce_no_data_avail(data)?;
        Ok(Self { operation, node_id, region, interaction_id, callback, flags, interrogating_pid,
            interrogating_tid, magnification, matrix, arguments })
    }

    fn write(&self, data: &mut BorrowedParcel<'_>) -> Result<()> {
        write(data, &self.node_id)?;
        match &self.operation {
            NodeOperation::ById => {},
            NodeOperation::ByViewId(value) | NodeOperation::ByText(value) =>
                proxy::write_string16(data, value.as_deref()).map_err(status_to_callback_failure)?,
            NodeOperation::FindFocus(kind) | NodeOperation::FocusSearch(kind) => write(data, kind)?,
        }
        write(data, &i32::from(self.region.is_some()))?;
        if let Some(region) = &self.region { region.write_to_parcel(data)?; }
        write(data, &self.interaction_id)?;
        write(data, &self.callback)?;
        write(data, &self.flags)?;
        write(data, &self.interrogating_pid)?;
        write(data, &self.interrogating_tid)?;
        write(data, &i32::from(self.magnification.is_some()))?;
        if let Some(spec) = self.magnification {
            for value in spec { write(data, &value)?; }
        }
        write(data, &self.matrix)?;
        if matches!(self.operation, NodeOperation::ById) {
            write(data, &i32::from(self.arguments.is_some()))?;
            if let Some(arguments) = &self.arguments { arguments.write_to_parcel(data, 0)?; }
        }
        Ok(())
    }

    fn complete_retired(&self) -> Result<()> {
        match self.operation {
            NodeOperation::ById if self.flags & PREFETCH_UNINTERRUPTIBLE != 0 => self.complete_list(Some(&[]), 1),
            NodeOperation::ByViewId(_) => self.complete_list(Some(&[]), 1),
            NodeOperation::ByText(_) => self.complete_list(None, 1),
            _ => self.complete_node(None),
        }
    }

    fn complete_node(&self, node: Option<&AccessibilityNode>) -> Result<()> {
        reply_to_client(self.callback.as_ref(), self.interaction_id, 0, |data| write_node(data, node))
    }

    fn complete_list(&self, nodes: Option<&[AccessibilityNode]>, offset: u32) -> Result<()> {
        reply_to_client(self.callback.as_ref(), self.interaction_id, offset, |data| {
            let Some(nodes) = nodes else { return write(data, &(-1_i32)); };
            write(data, &(nodes.len() as i32))?;
            for node in nodes { write_node(data, Some(node))?; }
            Ok(())
        })
    }
}

fn write_node(data: &mut BorrowedParcel<'_>, node: Option<&AccessibilityNode>) -> Result<()> {
    write(data, &i32::from(node.is_some()))?;
    if let Some(node) = node { node.write_to_parcel(data)?; }
    Ok(())
}

struct ActionRequest {
    node_id: i64,
    action: i32,
    arguments: Option<BundleReference>,
    interaction_id: i32,
    callback: Option<SpIBinder>,
    flags: i32,
    interrogating_pid: i32,
    interrogating_tid: i64,
}

impl ActionRequest {
    fn read(data: &BorrowedParcel<'_>) -> Result<Self> {
        let node_id = read(data)?;
        let action = read(data)?;
        let arguments = if read::<i32>(data)? != 0 { BundleReference::read_nullable(data)? } else { None };
        let interaction_id = read(data)?;
        let callback = read(data)?;
        let flags = read(data)?;
        let interrogating_pid = read(data)?;
        let interrogating_tid = read(data)?;
        crate::native_parcel_owner::enforce_no_data_avail(data)?;
        Ok(Self { node_id, action, arguments, interaction_id, callback, flags,
            interrogating_pid, interrogating_tid })
    }

    fn write(&self, data: &mut BorrowedParcel<'_>) -> Result<()> {
        write(data, &self.node_id)?;
        write(data, &self.action)?;
        write(data, &i32::from(self.arguments.is_some()))?;
        if let Some(arguments) = &self.arguments { arguments.write_to_parcel(data, 0)?; }
        write(data, &self.interaction_id)?;
        write(data, &self.callback)?;
        write(data, &self.flags)?;
        write(data, &self.interrogating_pid)?;
        write(data, &self.interrogating_tid)
    }

    fn complete(&self, succeeded: bool) -> Result<()> {
        reply_to_client(self.callback.as_ref(), self.interaction_id, 3,
            |data| write(data, &i32::from(succeeded)))
    }
}

fn reply_to_client(callback: Option<&SpIBinder>, interaction_id: i32, offset: u32,
    payload: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<()>,
) -> Result<()> {
    let callback = callback.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    match transact_with_descriptor(callback, CALLBACK_DESCRIPTOR,
        FIRST_CALL_TRANSACTION + offset, FLAG_ONEWAY, false, |mut data| {
            payload(&mut data)?;
            write(&mut data, &interaction_id)
        }) {
        Ok(_) => Ok(()),
        Err(error) if error.remote_exception => Ok(()),
        Err(error) => Err(error.failure),
    }
}

enum Request {
    Node(NodeRequest),
    Action(ActionRequest),
    ClearFocus,
    OutsideTouch,
}

impl Request {
    fn complete_retired(&self) -> Result<()> {
        match self {
            Self::Node(query) => query.complete_retired(),
            Self::Action(action) => action.complete(false),
            Self::ClearFocus | Self::OutsideTouch => Ok(()),
        }
    }
}

trait Connection: Interface {
    fn interact(&self, request: Request) -> Result<()>;
}

declare_binder_interface! {
    Connection[DESCRIPTOR] {
        native: BnConnection(on_transact), proxy: BpConnection,
    }
}

impl Connection for Binder<BnConnection> {
    fn interact(&self, request: Request) -> Result<()> { self.0.interact(request) }
}

impl Connection for BpConnection {
    fn interact(&self, request: Request) -> Result<()> {
        let code = match &request {
            Request::Node(request) => match request.operation {
                NodeOperation::ById => FIND_NODE,
                NodeOperation::ByViewId(_) => FIND_BY_VIEW_ID,
                NodeOperation::ByText(_) => FIND_BY_TEXT,
                NodeOperation::FindFocus(_) => FIND_FOCUS,
                NodeOperation::FocusSearch(_) => FOCUS_SEARCH,
            },
            Request::Action(_) => PERFORM_ACTION,
            Request::ClearFocus => CLEAR_FOCUS,
            Request::OutsideTouch => NOTIFY_OUTSIDE_TOUCH,
        };
        transact_with_descriptor(&self.binder, crate::native_view::declaration_name!(
            "android.view.accessibility.IAccessibilityInteractionConnection"),
            code, FLAG_ONEWAY, false, |mut data| match request {
                Request::Node(request) => request.write(&mut data),
                Request::Action(request) => request.write(&mut data),
                Request::ClearFocus | Request::OutsideTouch => Ok(()),
            })
            .map(|_| ()).map_err(|error| error.failure)
    }
}

fn on_transact(service: &dyn Connection, code: u32, data: &BorrowedParcel<'_>,
    _reply: &mut BorrowedParcel<'_>,
) -> std::result::Result<(), StatusCode> {
    let request = match code {
        FIND_NODE | FIND_BY_VIEW_ID | FIND_BY_TEXT | FIND_FOCUS | FOCUS_SEARCH => NodeRequest::read(code, data).map(Request::Node),
        PERFORM_ACTION => ActionRequest::read(data).map(Request::Action),
        CLEAR_FOCUS | NOTIFY_OUTSIDE_TOUCH => crate::native_parcel_owner::enforce_no_data_avail(data)
            .map(|_| if code == CLEAR_FOCUS { Request::ClearFocus } else { Request::OutsideTouch }),
        _ => return Err(StatusCode::UNKNOWN_TRANSACTION),
    };
    request.and_then(|request| service.interact(request)).map_err(|failure| {
        let status = callback_failure_to_status(failure).transaction_error();
        if status == StatusCode::OK { StatusCode::FAILED_TRANSACTION } else { status }
    })
}

struct InteractionConnection(Weak<ViewRootImpl>);

pub(super) fn connection(root: Weak<ViewRootImpl>) -> SpIBinder {
    BnConnection::new_binder(InteractionConnection(root), BinderFeatures::default()).as_binder()
}

impl Interface for InteractionConnection {}

impl Connection for InteractionConnection {
    fn interact(&self, request: Request) -> Result<()> {
        let Some(root) = self.0.upgrade().filter(|root| {
            root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_some()
        }) else {
            return request.complete_retired();
        };
        let query = Arc::new(PendingInteraction { root: root.clone(), token: CallbackToken::new(),
            request: Mutex::new(Some(request)) });
        let handler = root.accessibility_interaction_handler().clone();
        if !unsafe { crate::native_handler_post_sdk_owner::post_message_delayed(
            handler.into_owned_native_handle(), Some(query.clone()), 0)? }
        {
            if let Some(request) = query.take_request() { return request.complete_retired(); }
        }
        Ok(())
    }
}

struct PendingInteraction {
    root: Arc<ViewRootImpl>,
    token: CallbackToken,
    // Message callbacks may be held by Binder and the queue. The owning Region
    // leaves the mutex before any query, View callback or Binder reply.
    request: Mutex<Option<Request>>,
}

impl PendingInteraction {
    fn take_request(&self) -> Option<Request> {
        self.request.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }
}

impl RustMessageCallback for PendingInteraction {
    fn identity(&self) -> CallbackToken { self.token }

    fn class_name_utf16(&self) -> Option<Vec<u16>> {
        Some(crate::native_view::declaration_name!("android.view.AccessibilityInteractionController$PrivateHandler").to_vec())
    }

    unsafe fn run(&self) -> Result<()> {
        let Some(request) = self.take_request() else { return Ok(()); };
        match request {
            Request::Node(request) => {
                unsafe { self.root.dispatch_node_request(&request) }
            }
            Request::Action(request) => {
                let result = unsafe { self.root.perform_accessibility_action(&request) };
                let reply = request.complete(result.as_ref().is_ok_and(|did| *did));
                result?;
                reply
            }
            Request::ClearFocus => unsafe { self.root.clear_interaction_focus() },
            Request::OutsideTouch => unsafe { self.root.notify_interaction_outside_touch() },
        }
    }
}

struct FetchFlags<'a> { attach: &'a AttachInfo, previous: i32 }

impl<'a> FetchFlags<'a> {
    fn enter(attach: &'a AttachInfo, flags: i32) -> Self {
        let mut fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = std::mem::replace(&mut fields.accessibility_fetch_flags, flags);
        Self { attach, previous }
    }
}

impl Drop for FetchFlags<'_> {
    fn drop(&mut self) {
        self.attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .accessibility_fetch_flags = self.previous;
    }
}

impl ViewRootImpl {
    fn accessibility_interaction_handler(&self) -> &super::Handler {
        self.accessibility_interaction_handler.get_or_init(|| self.handler.create_handler(false, false))
    }

    fn accessibility_query_view(&self) -> Option<ViewBinding> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone()
    }

    unsafe fn dispatch_node_request(&self, request: &NodeRequest) -> Result<()> {
        unsafe { self.check_thread()?; }
        let by_id = matches!(request.operation, NodeOperation::ById);
        let combined = by_id && request.flags & PREFETCH_UNINTERRUPTIBLE != 0;
        let (Some(root), Some(attach)) = (self.accessibility_query_view(), self.attach_info.get()) else {
            return request.complete_retired();
        };
        let _flags = FetchFlags::enter(attach, request.flags);
        let kind = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).original_window_type;
        if matches!(request.operation, NodeOperation::ByViewId(_) | NodeOperation::ByText(_)) {
            let mut nodes = if matches!(request.operation, NodeOperation::ByViewId(_)) { Some(Vec::new()) } else { None };
            let searched = (|| {
                let Some(start) = self.view_for_accessibility_id(request.node_id, &root, attach)? else { return Ok(()); };
                match &request.operation {
                    NodeOperation::ByViewId(name) => {
                        if let Some(name) = name { unsafe {
                            start.append_accessibility_nodes_by_id(name, request.flags, nodes.as_mut().unwrap())?;
                        } }
                    }
                    NodeOperation::ByText(text) if (request.node_id >> 32) as i32 == HOST_VIEW_ID => {
                        if let Some(text) = text { nodes = unsafe { start.accessibility_nodes_by_text(text, request.flags)? }; }
                    }
                    _ => {}
                }
                let viewport = Viewport::new(request, attach, kind)?;
                if let Some(nodes) = &mut nodes {
                    for node in nodes { viewport.apply(node); }
                }
                Ok(())
            })();
            drop(_flags);
            request.complete_list(nodes.as_deref(), 1)?;
            return searched;
        }
        let result = (|| {
            let selected = unsafe { self.select_node_view(request, &root, attach)? };
            let node = selected.map(|view| unsafe { view.accessibility_node() }).transpose()?;
            let viewport = Viewport::new(request, attach, kind)?;
            Ok((viewport, node))
        })();
        let (viewport, original) = match result {
            Ok(result) => result,
            Err(failure) => {
                if combined { request.complete_list(Some(&[]), 1)?; } else { request.complete_node(None)?; }
                return Err(failure);
            }
        };
        let node = original.map(|mut node| { viewport.apply(&mut node); node });
        if !combined { request.complete_node(node.as_ref())?; }
        if !by_id { return Ok(()); }

        let mut batch = Vec::new();
        let result = if let Some(node) = node {
            let result = unsafe { prefetch::collect(self, &root, attach, request.flags, &node, &mut batch) };
            for child in &mut batch { viewport.apply(child); }
            if combined { batch.insert(0, node); }
            result
        } else { Ok(()) };
        if combined {
            request.complete_list(Some(&batch), 1)?;
        } else if !batch.is_empty() {
            request.complete_list(Some(&batch), 2)?;
        }
        result
    }

    unsafe fn select_node_view(&self, request: &NodeRequest, root: &ViewBinding, attach: &Arc<AttachInfo>)
        -> Result<Option<ViewReference>> {
        let Some(start) = self.resolve_accessibility_view(request.node_id, request.flags, root, attach)?
            else { return Ok(None); };
        let selected = match request.operation {
            NodeOperation::ById => return Ok(Some(start)),
            NodeOperation::FindFocus(1) => start.find_focus()?,
            NodeOperation::FindFocus(2) => {
                let Some(host) = self.accessibility_focused_host() else { return Ok(None); };
                if !Self::is_view_descendant_of(host.inherited_view(), Arc::as_ptr(start.view()) as usize)?
                    || (request.node_id >> 32) as i32 != HOST_VIEW_ID
                {
                    return Ok(None);
                }
                let virtual_focus = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .accessibility_focused_virtual_view.is_some();
                if virtual_focus { return Ok(None); }
                Some(host.rooted()?)
            }
            NodeOperation::FindFocus(kind) => {
                let message: Vec<_> = format!("Unknown focus type: {kind}").encode_utf16().collect();
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
            NodeOperation::FocusSearch(direction) => unsafe { start.view().focus_search(direction)? },
            NodeOperation::ByText(_) | NodeOperation::ByViewId(_) => unreachable!("list query uses real node collection"),
        };
        match selected {
            Some(view) if visible_to_accessibility(&view, request.flags)? => Ok(Some(view)),
            _ => Ok(None),
        }
    }

    fn resolve_accessibility_view(&self, node_id: i64, flags: i32, root: &ViewBinding,
        attach: &Arc<AttachInfo>,
    ) -> Result<Option<ViewReference>> {
        let Some(view) = self.view_for_accessibility_id(node_id, root, attach)? else { return Ok(None); };
        Ok(visible_to_accessibility(&view, flags)?.then_some(view))
    }

    fn view_for_accessibility_id(&self, node_id: i64, root: &ViewBinding,
        attach: &Arc<AttachInfo>) -> Result<Option<ViewReference>> {
        let view_id = node_id as i32;
        let view = if view_id == ROOT_ITEM_ID { root.rooted()? } else {
            let Some(view) = find_accessibility_view(view_id, attach)? else { return Ok(None); };
            if !Self::is_view_descendant_of(view.view(), Arc::as_ptr(root.inherited_view()) as usize)? {
                return Ok(None);
            }
            view
        };
        Ok(Some(view))
    }

    unsafe fn perform_accessibility_action(&self, request: &ActionRequest) -> Result<bool> {
        unsafe { self.check_thread()?; }
        let root = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.stopped || fields.paused_for_transition { return Ok(false); }
            fields.view.clone()
        };
        let Some(root) = root else { return Ok(false); };
        let Some(attach) = self.attach_info.get() else { return Ok(false); };
        let _flags = FetchFlags::enter(attach, request.flags);
        let Some(view) = self.resolve_accessibility_view(request.node_id, request.flags, &root, attach)?
            else { return Ok(false); };
        if (request.node_id >> 32) as i32 != HOST_VIEW_ID { return Ok(false); }
        let manager = self.accessibility.get().expect("original AccessibilityManager assigned");
        unsafe { crate::native_accessibility_manager::with_performing_action(
            manager.borrowed_instance_handle(), request.action,
            || view.perform_accessibility_action(request.action, request.arguments.as_ref()),
        ) }
    }

    unsafe fn clear_interaction_focus(&self) -> Result<()> {
        unsafe { self.check_thread()?; }
        let Some(attach) = self.attach_info.get() else { return Ok(()); };
        let root = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        let Some(root) = root else { return Ok(()); };
        const INCLUDE_NOT_IMPORTANT: i32 = 0x80;
        let _flags = FetchFlags::enter(attach, INCLUDE_NOT_IMPORTANT | SERVICE_IS_ACCESSIBILITY_TOOL);
        if !visible_to_accessibility(&root.rooted()?, SERVICE_IS_ACCESSIBILITY_TOOL)? { return Ok(()); }
        let Some(host) = self.accessibility_focused_host() else { return Ok(()); };
        let root_id = Arc::as_ptr(root.inherited_view()) as usize;
        if !Self::is_view_descendant_of(host.inherited_view(), root_id)? { return Ok(()); }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .accessibility_focused_virtual_view.is_some() {
            return Err(CallbackFailure::new(std::io::Error::other(
                "AccessibilityNodeProvider clear accessibility focus is not paired")));
        }
        let _handled = host.rooted()?.perform_accessibility_action(0x80, None)?;
        Ok(())
    }

    unsafe fn notify_interaction_outside_touch(&self) -> Result<()> {
        unsafe { self.check_thread()?; }
        let root = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.stopped || fields.paused_for_transition { return Ok(()); }
            fields.view.clone()
        };
        let Some(root) = root else { return Ok(()); };
        if self.attach_info.get().is_none() || !visible_to_accessibility(&root.rooted()?, SERVICE_IS_ACCESSIBILITY_TOOL)? {
            return Ok(());
        }
        const ACTION_OUTSIDE: i32 = 4;
        const SOURCE_TOUCHSCREEN: i32 = 0x1002;
        let now = crate::native_system_clock_client::uptime_millis() as i64;
        let event = crate::native_motion_event::MotionEvent::obtain_single_full(now, now, ACTION_OUTSIDE,
            0.0, 0.0, 1.0, 1.0, 0, 1.0, 1.0, 0, 0, SOURCE_TOUCHSCREEN, 0);
        self.post_dispatched_input_event(crate::native_input_event::InputEventReference::new(event))
    }
}

fn visible_to_accessibility(view: &ViewReference, flags: i32) -> Result<bool> {
    Ok(view.view().window_visibility()? == 0 && view.allocation()?.is_shown()?
        && (flags & SERVICE_IS_ACCESSIBILITY_TOOL != 0 || !view.view().is_accessibility_data_sensitive()))
}

struct Viewport {
    screen: Option<Matrix>,
    parent: Option<Matrix>,
    interactive_bounds: Option<[i32; 4]>,
    magnification: Option<[f32; 3]>,
}

impl Viewport {
    fn new(request: &NodeRequest, attach: &AttachInfo, original_window_type: i32) -> Result<Self> {
        let mut viewport = Self { screen: None, parent: None,
            interactive_bounds: request.region.as_ref().filter(|_| original_window_type != 2011)
                .map(|region| if region.is_empty() { [0; 4] } else { region.bounds() }),
            magnification: request.magnification.filter(|spec| *spec != [1.0, 0.0, 0.0]),
        };
        if let Some(values) = &request.matrix {
            let values: &[f32; 9] = values.get(..9).and_then(|values| values.try_into().ok())
                .ok_or_else(|| native_throwable_sdk::illegal_argument_message(None))?;
            let (application_scale, left, top) = {
                let fields = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.application_scale, fields.window_left, fields.window_top)
            };
            let mut screen = Matrix::new();
            screen.set_values(values);
            if application_scale != 1.0 || left != 0 || top != 0 {
                let mut local = Matrix::new();
                local.set_values(&[application_scale, 0.0, -(left as f32) * application_scale,
                    0.0, application_scale, -(top as f32) * application_scale, 0.0, 0.0, 1.0]);
                screen.pre_concat(&local);
            }
            if !screen.is_identity() {
                viewport.screen = Some(screen);
                let scale = values[0] * application_scale;
                if scale != 1.0 {
                    let mut parent = Matrix::new();
                    parent.set_scale(scale, scale);
                    viewport.parent = Some(parent);
                }
            }
        }
        Ok(viewport)
    }

    fn apply(&self, node: &mut AccessibilityNode) {
        if let Some(screen) = &self.screen { map_bounds(screen, &mut node.bounds_in_screen); }
        if let Some(parent) = &self.parent { map_bounds(parent, &mut node.bounds_in_parent); }
        // SkRegion.quickReject uses the outer bounds. The original IME window
        // bypass is selected before capturing those bounds.
        let Some([left, top, right, bottom]) = self.interactive_bounds else { return; };
        let mut rect = node.bounds_in_screen;
        if let Some([scale, dx, dy]) = self.magnification {
            for (value, offset) in rect.iter_mut().zip([dx, dy, dx, dy]) {
                *value = (value.wrapping_add(-offset as i32) as f32 * scale.recip() + 0.5) as i32;
            }
        }
        if left >= right || top >= bottom || rect[0] >= rect[2] || rect[1] >= rect[3]
            || rect[0] >= right || rect[2] <= left || rect[1] >= bottom || rect[3] <= top
        {
            node.set_property(AccessibilityNode::VISIBLE_TO_USER, false);
        }
    }
}

fn map_bounds(matrix: &Matrix, bounds: &mut [i32; 4]) {
    let [left, top, right, bottom] = bounds.map(|value| value as f32);
    let mut rect = RectF { left, top, right, bottom };
    matrix.map_rect(&mut rect);
    *bounds = [rect.left, rect.top, rect.right, rect.bottom].map(|value| (f64::from(value) + 0.5) as i32);
}

fn read<T: binder::binder_impl::Deserialize>(parcel: &BorrowedParcel<'_>) -> Result<T> {
    parcel.read().map_err(|status| status_to_callback_failure(Status::from(status)))
}

fn write<T: binder::binder_impl::Serialize + ?Sized>(parcel: &mut BorrowedParcel<'_>, value: &T) -> Result<()> {
    parcel.write(value).map_err(|status| status_to_callback_failure(Status::from(status)))
}
