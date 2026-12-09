// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/ActivityServiceConnectionsHolder.java
// Copyright (C) 2018 The Android Open Source Project

//! Original ActivityServiceConnectionsHolder, using the owning Record's one monitor.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::activity_record::ActivityRecord;
use crate::window_manager::wms_instance::WindowManagerService;
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use crate::native_activity_manager_runtime::services::append_activity_connection_name;
use native_framework::native_activity_manager_internal_client::{
    ActivityServiceConnectionsHolder as HolderView,
    ActivityServiceConnectionsHolderBinding as HolderBindingView,
    ActivityServiceConnection,
};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, HandlerExecutor};
use native_monitor_client::Monitor;
use std::any::Any;
use std::ffi::c_void;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, Weak};

type Connection = dyn ActivityServiceConnection;
type MemberRoot = dyn Any + Send + Sync;

pub(in crate::window_manager) struct ActivityServiceConnectionsHolder {
    monitor: Arc<Monitor>,
    // Inward membership only: AMS's service/global/process connection maps retain each
    // active ConnectionRecord. Its outward activity lease roots this holder/Record/WMS.
    // The executing forEach copy below becomes the original strong snapshot. Removing
    // an AMS connection also removes this booking unless the same retiring holder is skipAct.
    connections: Mutex<Option<Vec<Weak<Connection>>>>,
    // Only the escaping lease is cached weakly. Original booking membership
    // remains above; there is no second authority or strong holder/member ring.
    source: Mutex<Weak<HolderReference>>,
    disconnecting: AtomicBool,
}

struct HolderReference {
    holder: Arc<ActivityServiceConnectionsHolder>,
    activity: Arc<ActivityRecord>,
    _window_manager: Arc<WindowManagerService>,
    _activity_task_manager: Arc<ActivityTaskManagerAuthority>,
    // Private roots for the same live booking members. Their allocating AMS
    // excludes this holder's own lease, so queued/copied holder use cannot form
    // holder -> connection source -> holder. The canonical identities stay above.
    member_roots: Mutex<Vec<(usize, Arc<MemberRoot>)>>,
}

struct HolderBinding {
    holder: Arc<ActivityServiceConnectionsHolder>,
    activity: Arc<ActivityRecord>,
    window_manager: Weak<WindowManagerService>,
    activity_task_manager: Weak<ActivityTaskManagerAuthority>,
}

impl HolderBindingView for HolderBinding {
    fn retain(&self) -> Result<Arc<dyn HolderView>, CallbackFailure> {
        let missing = || CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "Activity service holder lost its original escaping owner root"));
        Ok(self.holder.reference(self.activity.clone(),
            self.window_manager.upgrade().ok_or_else(missing)?,
            self.activity_task_manager.upgrade().ok_or_else(missing)?))
    }
}

impl ActivityServiceConnectionsHolder {
    pub(in crate::window_manager) fn new(monitor: Arc<Monitor>) -> Arc<Self> {
        Arc::new(Self { monitor, connections: Mutex::new(None), source: Mutex::new(Weak::new()),
            disconnecting: AtomicBool::new(false) })
    }

    pub(in crate::window_manager) fn reference(self: &Arc<Self>, activity: Arc<ActivityRecord>,
        window_manager: Arc<WindowManagerService>, activity_task_manager: Arc<ActivityTaskManagerAuthority>)
        -> Arc<dyn HolderView> {
        let _monitor = self.monitor.enter();
        if let Some(source) = self.source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade() {
            return source;
        }
        let members = self.connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|members| members.iter().map(|member| member.upgrade()
                .expect("live Activity booking lost its original connection member"))
                .collect::<Vec<_>>()).unwrap_or_default();
        let member_roots = members.into_iter().map(|member| {
            let identity = Arc::as_ptr(&member) as *const () as usize;
            (identity, member.retain_for_holder())
        }).collect();
        let source = Arc::new(HolderReference { holder: self.clone(), activity,
            _window_manager: window_manager, _activity_task_manager: activity_task_manager,
            member_roots: Mutex::new(member_roots) });
        *self.source.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::downgrade(&source);
        source
    }

    pub(in crate::window_manager) fn disconnect(self: &Arc<Self>, activity: Arc<ActivityRecord>,
        window_manager: Arc<WindowManagerService>, atms: Arc<ActivityTaskManagerAuthority>)
        -> Result<(), CallbackFailure> {
        // Caller already holds this same Record monitor. No Rust storage guard crosses
        // post or the later AMS call. The runnable reads the live set at execution time.
        let empty = self.connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(true, Vec::is_empty);
        if empty || self.disconnecting.load(Ordering::Acquire) { return Ok(()); }
        self.disconnecting.store(true, Ordering::Release);
        let holder = self.clone();
        let reference = self.reference(activity, window_manager, atms.clone());
        match HandlerExecutor::new(&atms.activity_idle_launch_handler()).execute_fallible(move || {
            atms.disconnect_activity_services(&*reference)?;
            // This is not a finally: a thrown removal keeps the original volatile flag true.
            holder.disconnecting.store(false, Ordering::Release);
            Ok(())
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}

impl HolderView for HolderReference {
    fn resident_binding(&self) -> Arc<dyn HolderBindingView> {
        Arc::new(HolderBinding { holder: self.holder.clone(), activity: self.activity.clone(),
            window_manager: Arc::downgrade(&self._window_manager),
            activity_task_manager: Arc::downgrade(&self._activity_task_manager) })
    }
    fn holder_identity(&self) -> *const c_void { Arc::as_ptr(&self.holder).cast() }
    fn add_connection(&self, connection: &Arc<Connection>) {
        let _monitor = self.holder.monitor.enter();
        if self.holder.disconnecting.load(Ordering::Acquire) { return; }
        let mut state = self.holder.connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let connections = state.get_or_insert_with(Vec::new);
        let identity = Arc::as_ptr(connection) as *const () as usize;
        if connections.iter().any(|old| old.as_ptr() as *const () as usize == identity) { return; }
        // ArraySet's internal object hash is replaced by native allocation identity;
        // retain its sorted identity group and reverse valueAt iteration, not insertion order.
        let index = connections.partition_point(|old| (old.as_ptr() as *const () as usize) < identity);
        connections.insert(index, Arc::downgrade(connection));
        drop(state);
        // This is the same outward holder used by the producer. Keep each
        // original member's roots for the complete queued/copied holder lifetime.
        let root = connection.clone().retain_for_holder();
        self.member_roots.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(index, (identity, root));
    }
    fn remove_connection(&self, connection: &Arc<Connection>) {
        let _monitor = self.holder.monitor.enter();
        let mut state = self.holder.connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(connections) = state.as_mut() else { return; };
        let identity = Arc::as_ptr(connection) as *const ();
        if let Some(index) = connections.iter().position(|old| std::ptr::eq(old.as_ptr() as *const (), identity)) {
            connections.remove(index);
            drop(state);
            let root = self.member_roots.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(index);
            drop(root);
        }
    }
    fn is_activity_visible(&self) -> bool { self.activity.visible_for_service_connection() }
    fn activity_pid(&self) -> i32 { self.activity.pid_for_service_connection() }
    fn for_each_connection(&self, visitor: &mut dyn FnMut(&Arc<MemberRoot>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let connections = {
            let _monitor = self.holder.monitor.enter();
            let state = self.holder.connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(connections) = state.as_ref() else { return Ok(()); };
            if connections.is_empty() { return Ok(()); }
            connections.iter().map(|connection| connection.upgrade().ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                    "Activity service connection lost its original AMS publication root"))))
                .collect::<Result<Vec<_>, _>>()?
        };
        for connection in connections.into_iter().rev() { visitor(&connection.into_any())?; }
        Ok(())
    }
}

impl ActivityServiceConnectionsHolder {
    /// Original String.valueOf(mConnections), retaining actual null versus allocated-empty.
    pub(in crate::window_manager) fn anr_object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let connections = {
            let _monitor = self.monitor.enter();
            let state = self.connections.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(members) = state.as_ref() else { return Ok("null".to_utf16_vec()); };
            members.iter().filter_map(Weak::upgrade).collect::<Vec<_>>()
        };
        let mut text = String::from("[");
        for (index, connection) in connections.into_iter().enumerate() {
            if index != 0 {
                text.push_str(", ");
            }
            append_activity_connection_name(connection, &mut text)?;
        }
        text.push(']');
        Ok(text.to_utf16_vec())
    }
}
