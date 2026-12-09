// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original per-window listener, its anonymous attach callback, and MAIN tree
//! walk. Property extraction remains on the original background executor.
use super::{lock, missing, ViewCapture};
use super::view_properties::Ring;
use super::view_ref::{CaptureCallback, ViewRef};
use native_handler_runtime::CallbackFailure;
use native_view_client::{AttachAction, AttachListener, DrawAction, OwnerBackedge, View, ViewResult, ViewWeak};
use std::{rc::{Rc, Weak as LocalWeak}, sync::{Arc, Mutex, Weak, atomic::AtomicUsize}};

pub(crate) struct WindowListener {
    owner: Weak<ViewCapture>, root: ViewWeak, same: Weak<WindowListener>,
    // This is the original window title, not a copied View/class identity.
    _name: Vec<u16>, dummy: Arc<ViewRef>, first: Mutex<bool>, active: Mutex<bool>,
    pub(crate) ring: Ring, callback: Mutex<Option<Arc<CaptureCallback>>>,
    captures: AtomicUsize,
    source: OwnerBackedge,
}
impl WindowListener {
    pub(crate) unsafe fn new(owner: &Arc<ViewCapture>, view: &ViewResult, name: Vec<u16>)
        -> Result<Arc<Self>, CallbackFailure> {
        let dummy = ViewRef::new();
        let ring = Ring::new(owner.memory_size)?;
        let root = view.weak_binding()?;
        let same = Arc::new_cyclic(|same| Self { owner: Arc::downgrade(owner), root, same: same.clone(),
            _name: name, dummy, first: Mutex::new(true), active: Mutex::new(true), ring,
            callback: Mutex::new(None), captures: AtomicUsize::new(0), source: OwnerBackedge::new(same) });
        let callback = CaptureCallback::new(&same);
        let old = lock(&same.callback).replace(callback);
        drop(old);
        Ok(same)
    }
    pub(crate) fn source(&self) -> OwnerBackedge { self.source.clone() }
    pub(crate) fn owner(&self) -> Result<Arc<ViewCapture>, CallbackFailure> { self.owner.upgrade().ok_or_else(missing) }
    unsafe fn root(&self) -> Result<ViewResult, CallbackFailure> { self.root.rooted() }
    unsafe fn safely_enable(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let root = self.root()?;
        // Reevaluate getViewTreeObserver for the second original expression.
        root.view().view_tree_observer()?.remove_shared_draw_action(self.clone())?;
        root.view().view_tree_observer()?.add_shared_draw_action(self.clone())
    }
    pub(crate) unsafe fn attach(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        *lock(&self.active) = true;
        let root = self.root()?;
        if root.view().is_attached_to_window()? { self.safely_enable() }
        else {
            let callback = Rc::new_cyclic(|same| AttachCallback { window: self.clone(), same: same.clone() });
            root.view().add_attach_listener(Some(&AttachListener::new(callback, None)))
        }
    }
    pub(crate) unsafe fn detach(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        *lock(&self.active) = false;
        self.root()?.view().view_tree_observer()?.remove_shared_draw_action(self.clone())
        // Original pending attach callback is NOT removed here.
    }
    unsafe fn capture_tree(self: &Arc<Self>, view: Option<ViewResult>, start: &Arc<ViewRef>)
        -> Result<Arc<ViewRef>, CallbackFailure> {
        let owner = self.owner()?;
        let node = owner.take_pool_node();
        node.set_view(view.as_ref().map(|view| view.view().capture_read()));
        start.set_next(Some(&node));
        // `null instanceof ViewGroup` is false; a null View remains in the
        // chain and fails only when transferTo later invokes its first getter.
        if view.as_ref().map_or(false, ViewResult::is_view_group) {
            let view = view.as_ref().expect("nonnull instanceof ViewGroup");
            if (view.view().private_flags()? as u32) & (0x8000_0000u32 | 0x0020_0000) == 0 && !*lock(&self.first) {
                node.set_child_count(view.view().child_count()?.wrapping_neg());
                return Ok(node);
            }
            let count = view.view().child_count()?;
            node.set_child_count(count);
            let mut end = node;
            for index in 0..count { end = self.capture_tree(view.view().child_at(index)?, &end)?; }
            Ok(end)
        } else { node.set_child_count(0); Ok(node) }
    }
    unsafe fn on_draw(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        // The private dummy is only construction scratch. At the last nested
        // traversal exit it must no longer retain active Views through an
        // owner -> dummy -> View -> observer -> owner cycle. Accepted tasks
        // and actual selected values independently own their same nodes.
        let _capture = super::capture_scope::Scope::enter(&self.captures,
            || self.dummy.set_next(None));
        native_trace_client::trace_begin(1 << 12, Some("view_capture"));
        self.capture_tree(Some(self.root()?), &self.dummy)?;
        if let Some(captured) = self.dummy.next() {
            let callback = lock(&self.callback).as_ref().expect("original cached callback").clone();
            captured.set_callback(&callback);
            captured.set_choreographer_time_nanos(self.owner()?.choreographer.get_frame_time_nanos()?);
            // MAIN accepts the actual WindowListener before the original
            // executor handoff. Each node already owns its actual View; no
            // recursive chain snapshot or worker-side MAIN root is needed.
            let owner_root = self.source().rooted_shared()?;
            let task = captured.runnable(owner_root.clone());
            self.owner()?.background.execute_shared(&task, &owner_root)?;
        }
        *lock(&self.first) = false;
        native_trace_client::trace_end(1 << 12);
        Ok(())
    }
}
impl DrawAction for WindowListener {
    fn draw(&self) -> Result<(), CallbackFailure> {
        let same = self.same.upgrade().ok_or_else(missing)?;
        unsafe { same.on_draw() }
    }
}

/// The original anonymous attach callback owns the WindowListener. Its
/// backedge to the root is weak, so the listener list closes no cycle.
struct AttachCallback {
    window: Arc<WindowListener>,
    same: LocalWeak<AttachCallback>,
}

impl AttachAction for AttachCallback {
    fn attached(&self, _view: &View<'_>) -> Result<(), CallbackFailure> {
        if *lock(&self.window.active) {
            unsafe { self.window.safely_enable() }?;
        }
        let same = self.same.upgrade().ok_or_else(missing)?;
        let listener = AttachListener::new(same, None);
        unsafe { self.window.root() }?.view().remove_attach_listener(Some(&listener))
    }

    fn detached(&self, _view: &View<'_>) -> Result<(), CallbackFailure> {
        Ok(())
    }
}
