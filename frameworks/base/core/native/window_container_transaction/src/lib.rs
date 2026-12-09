// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/WindowContainerTransaction.java
// Copyright (C) 2020 The Android Open Source Project

//! Original mutable WindowContainerTransaction for Shell's task changes and hierarchy operations.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, Parcelable, binder_impl::BorrowedParcel};
use native_application_abi::Reference;
use crate::native_bundle::Bundle;
use crate::native_configuration::Configuration;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::ParcelledIntent;
use crate::native_pending_intent_client::NativePendingIntent;
use crate::native_rect::Rect;
use crate::native_window_container_token_client::WindowContainerToken;
use std::{ffi::c_void, sync::{Arc, Mutex}};
use native_binder_death::proxy;

/// Original Change's force-translucent bit.
pub const CHANGE_FORCE_TRANSLUCENT: i32 = 1 << 7;
/// Original ActivityInfo.CONFIG_WINDOW_CONFIGURATION.
pub const CONFIG_WINDOW_CONFIGURATION: i32 = 0x2000_0000;
/// Original WindowConfiguration.WINDOW_CONFIG_BOUNDS.
pub const WINDOW_CONFIG_BOUNDS: i32 = 1;
/// Original hierarchy reparent operation.
pub const HIERARCHY_OP_TYPE_REPARENT: i32 = 0;
/// Original hierarchy reorder within the current parent.
pub const HIERARCHY_OP_TYPE_REORDER: i32 = 1;
/// Original hierarchy adjacent-root operation.
pub const HIERARCHY_OP_TYPE_SET_ADJACENT_ROOTS: i32 = 4;
/// Original hierarchy launch-adjacent-root operation.
pub const HIERARCHY_OP_TYPE_SET_LAUNCH_ADJACENT_FLAG_ROOT: i32 = 6;
/// Original PendingIntent hierarchy operation.
pub const HIERARCHY_OP_TYPE_PENDING_INTENT: i32 = 7;
/// Original operation used when the Overview animation returns to the app.
pub const HIERARCHY_OP_TYPE_RESTORE_TRANSIENT_ORDER: i32 = 9;

/// Same Change object retained in the original ArrayMap; WMS reads these masks
/// and fields from that object, not a DTO standing in for a transaction.
pub struct Change {
    /// Original final Configuration value.
    pub configuration: Configuration,
    /// Original focusable initial true; only meaningful under CHANGE_FOCUSABLE.
    pub focusable: bool,
    /// Original hidden field.
    pub hidden: bool,
    /// Original ignore-orientation field.
    pub ignore_orientation_request: bool,
    /// Original force-translucent field.
    pub force_translucent: bool,
    /// Original drag-resizing field.
    pub drag_resizing: bool,
    /// Original change presence mask.
    pub change_mask: i32,
    /// Original Configuration presence mask.
    pub config_set_mask: i32,
    /// Original WindowConfiguration presence mask.
    pub window_set_mask: i32,
    /// Original requested windowing mode, -1 when not set.
    pub windowing_mode: i32,
    /// Original requested activity windowing mode.
    pub activity_windowing_mode: i32,
}
impl Default for Change {
    fn default() -> Self { Self { configuration: Configuration::default(), focusable: true,
        hidden: false, ignore_orientation_request: false, force_translucent: false,
        drag_resizing: false, change_mask: 0, config_set_mask: 0, window_set_mask: 0,
        windowing_mode: -1, activity_windowing_mode: -1 } }
}
impl Change {
    fn object_to_string(&self) -> String {
        let mut text = "{".to_owned();
        if self.config_set_mask & CONFIG_WINDOW_CONFIGURATION != 0 {
            if self.window_set_mask & WINDOW_CONFIG_BOUNDS != 0 {
                text.push_str(&format!("bounds:{},", self.configuration.window.bounds.to_string_native()));
            }
            if self.window_set_mask & 2 != 0 {
                text.push_str(&format!("appbounds:{},", self.configuration.window.app_bounds
                    .map_or("null".into(), |bounds| bounds.to_string_native())));
            }
        }
        if self.config_set_mask & 0x800 != 0 {
            text.push_str(&format!("ssw:{},", self.configuration.smallest_screen_width_dp));
        }
        if self.config_set_mask & 0x400 != 0 {
            text.push_str(&format!("sw/h:{}x{},", self.configuration.screen_width_dp,
                self.configuration.screen_height_dp));
        }
        if self.change_mask & 1 != 0 { text.push_str(&format!("focusable:{},", self.focusable)); }
        if self.change_mask & (1 << 8) != 0 { text.push_str(&format!("dragResizing:{},", self.drag_resizing)); }
        if self.change_mask & (1 << 5) != 0 {
            text.push_str(&format!("ignoreOrientationRequest:{},", self.ignore_orientation_request));
        }
        text.push('}');
        text
    }
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let mut value = Self::default();
        value.configuration.read_from_parcel_original(parcel)?;
        value.focusable = proxy::read_int(parcel) != 0;
        value.hidden = proxy::read_int(parcel) != 0;
        value.ignore_orientation_request = proxy::read_int(parcel) != 0;
        value.force_translucent = proxy::read_int(parcel) != 0;
        value.drag_resizing = proxy::read_int(parcel) != 0;
        value.change_mask = proxy::read_int(parcel);
        value.config_set_mask = proxy::read_int(parcel);
        value.window_set_mask = proxy::read_int(parcel);
        // These four optional fields precede the two modes. They have no producer
        // in initial root attachment and must not be skipped or acknowledged.
        if value.change_mask & ((1 << 2) | (1 << 1) | (1 << 4) | (1 << 9)) != 0 {
            return Err(unpaired("WindowContainerTransaction optional Change payload has no paired producer"));
        }
        value.windowing_mode = proxy::read_int(parcel);
        value.activity_windowing_mode = proxy::read_int(parcel);
        Ok(value)
    }
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        self.configuration.write_to_parcel_original(parcel, 0)?;
        for field in [self.focusable, self.hidden, self.ignore_orientation_request,
            self.force_translucent, self.drag_resizing] { write_int(parcel, i32::from(field))?; }
        for mask in [self.change_mask, self.config_set_mask, self.window_set_mask] { write_int(parcel, mask)?; }
        if self.change_mask & ((1 << 2) | (1 << 1) | (1 << 4) | (1 << 9)) != 0 {
            return Err(unpaired("WindowContainerTransaction optional Change writer has no paired producer"));
        }
        write_int(parcel, self.windowing_mode)?;
        write_int(parcel, self.activity_windowing_mode)
    }
}

/// Same immutable HierarchyOp. All other fields
/// remain their original constructor null/false defaults.
pub struct HierarchyOp {
    /// Original mType.
    pub operation_type: i32,
    /// Same nullable Binder container.
    pub container: Option<SpIBinder>,
    /// Same nullable new-parent/adjacent Binder.
    pub reparent: Option<SpIBinder>,
    /// Original onTop; launch-adjacent reuses this field for clearRoot.
    pub to_top: bool,
    /// Same nullable ActivityOptions bundle.
    pub launch_options: Option<Bundle>,
    /// Original Intent reference retained by the immutable hierarchy operation.
    pub activity_intent: Option<Arc<Mutex<ParcelledIntent>>>,
    /// Same original sender wrapped at this PendingIntent receiver.
    pub pending_intent: Option<NativePendingIntent>,
}
impl HierarchyOp {
    fn new(operation_type: i32, container: Option<SpIBinder>, reparent: Option<SpIBinder>,
        to_top: bool) -> Self {
        Self { operation_type, container, reparent, to_top,
            launch_options: None, activity_intent: None, pending_intent: None }
    }
    /// Original hierarchy diagnostic reached by WOC's lock-task warning.
    pub fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let first = crate::native_window_container_token_client::binder_object_to_string(self.container.as_ref())?;
        let mut text: Vec<u16> = match self.operation_type {
            HIERARCHY_OP_TYPE_REPARENT => "{reparent: ".to_utf16_vec(),
            HIERARCHY_OP_TYPE_REORDER => "{reorder: ".to_utf16_vec(),
            HIERARCHY_OP_TYPE_SET_ADJACENT_ROOTS => "{SetAdjacentRoot: container=".to_utf16_vec(),
            HIERARCHY_OP_TYPE_SET_LAUNCH_ADJACENT_FLAG_ROOT =>
                "{SetAdjacentFlagRoot: container=".to_utf16_vec(),
            HIERARCHY_OP_TYPE_PENDING_INTENT =>
                return Ok(format!("{{PendingIntent: options={:?}}}", self.launch_options).to_utf16_vec()),
            HIERARCHY_OP_TYPE_RESTORE_TRANSIENT_ORDER =>
                "{RestoreTransientOrder: container=".to_utf16_vec(),
            _ => return Err(unpaired("HierarchyOp virtual string has no paired producer")),
        };
        text.extend(first);
        match self.operation_type {
            HIERARCHY_OP_TYPE_REPARENT => {
                text.extend(if self.to_top { " to top of " } else { " to bottom of " }.encode_utf16());
                text.extend(crate::native_window_container_token_client::binder_object_to_string(self.reparent.as_ref())?);
            }
            HIERARCHY_OP_TYPE_REORDER => {
                text.extend(if self.to_top { " to top" } else { " to bottom" }.encode_utf16());
            }
            HIERARCHY_OP_TYPE_SET_ADJACENT_ROOTS => {
                text.extend(" adjacentRoot=".encode_utf16());
                text.extend(crate::native_window_container_token_client::binder_object_to_string(self.reparent.as_ref())?);
            }
            HIERARCHY_OP_TYPE_SET_LAUNCH_ADJACENT_FLAG_ROOT =>
                text.extend(format!(" clearRoot={}", self.to_top).encode_utf16()),
            HIERARCHY_OP_TYPE_RESTORE_TRANSIENT_ORDER => {}
            _ => unreachable!("selected original hierarchy type"),
        }
        text.push('}' as u16);
        Ok(text)
    }
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let operation_type = proxy::read_int(parcel);
        let container = proxy::read_strong_binder(parcel);
        let reparent = proxy::read_strong_binder(parcel);
        if proxy::read_int(parcel) != 0 {
            return Err(unpaired("HierarchyOp InsetsFrameProvider creator has no actual initial producer"));
        }
        let to_top = proxy::read_int(parcel) != 0;
        if proxy::read_int(parcel) != 0 {
            return Err(unpaired("HierarchyOp reparentTopOnly has no actual initial producer"));
        }
        for message in ["HierarchyOp windowingModes", "HierarchyOp activityTypes"] {
            if proxy::read_int(parcel) >= 0 { return Err(unpaired(message)); }
        }
        let launch_options = Bundle::read_nullable_original(parcel)?;
        let activity_intent = read_intent(parcel)?;
        if proxy::read_int(parcel) != 0 { return Err(unpaired("HierarchyOp TaskFragmentOperation")); }
        let pending_intent = read_pending_intent(parcel)?;
        if proxy::read_int(parcel) != 0 { return Err(unpaired("HierarchyOp ShortcutInfo")); }
        if operation_type != HIERARCHY_OP_TYPE_PENDING_INTENT
            && (launch_options.is_some() || activity_intent.is_some() || pending_intent.is_some()) {
            return Err(unpaired("HierarchyOp launch payload on an unpaired operation"));
        }
        if proxy::read_int(parcel) != 0 || proxy::read_int(parcel) != 0 {
            return Err(unpaired("HierarchyOp top/relaunch flags have no actual initial producer"));
        }
        if !matches!(operation_type, HIERARCHY_OP_TYPE_REPARENT | HIERARCHY_OP_TYPE_REORDER
            | HIERARCHY_OP_TYPE_SET_ADJACENT_ROOTS | HIERARCHY_OP_TYPE_SET_LAUNCH_ADJACENT_FLAG_ROOT
            | HIERARCHY_OP_TYPE_PENDING_INTENT | HIERARCHY_OP_TYPE_RESTORE_TRANSIENT_ORDER) {
            return Err(unpaired("HierarchyOp type has no paired Shell producer"));
        }
        Ok(Self { operation_type, container, reparent, to_top, launch_options, activity_intent, pending_intent })
    }
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        write_int(parcel, self.operation_type)?;
        native_binder_failure_sdk::write_strong_binder(parcel, self.container.as_ref())?;
        native_binder_failure_sdk::write_strong_binder(parcel, self.reparent.as_ref())?;
        write_int(parcel, 0)?; // null InsetsFrameProvider typed object
        write_int(parcel, i32::from(self.to_top))?;
        write_int(parcel, 0)?; // reparentTopOnly
        for _ in 0..2 { write_int(parcel, -1)?; } // null windowing-mode and activity-type arrays
        parcel_result(Bundle::write_nullable(parcel, self.launch_options.as_ref()))?;
        write_int(parcel, i32::from(self.activity_intent.is_some()))?;
        if let Some(intent) = &self.activity_intent {
            parcel_result(intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .write_to_parcel(parcel))?;
        }
        write_int(parcel, 0)?; // null TaskFragmentOperation
        write_int(parcel, i32::from(self.pending_intent.is_some()))?;
        if let Some(sender) = &self.pending_intent {
            native_binder_failure_sdk::write_strong_binder(parcel, Some(&sender.as_binder()))?;
        }
        write_int(parcel, 0)?; // null ShortcutInfo
        write_int(parcel, 0)?; // alwaysOnTop
        write_int(parcel, 0) // reparentLeafTaskIfRelaunch
    }
}

fn read_intent(parcel: &BorrowedParcel<'_>) -> Result<Option<Arc<Mutex<ParcelledIntent>>>, CallbackFailure> {
    if proxy::read_int(parcel) == 0 {
        return Ok(None);
    }
    let mut intent = ParcelledIntent::default();
    parcel_result(intent.read_from_parcel(parcel))?;
    Ok(Some(Arc::new(Mutex::new(intent))))
}

fn read_pending_intent(parcel: &BorrowedParcel<'_>) -> Result<Option<NativePendingIntent>, CallbackFailure> {
    if proxy::read_int(parcel) == 0 {
        return Ok(None);
    }
    proxy::read_strong_binder(parcel).map(NativePendingIntent::from_parcel_binder)
        .transpose().map_err(CallbackFailure::new)
}

struct Fields {
    changes: Vec<(SpIBinder, Arc<Mutex<Change>>)>,
    hierarchy_ops: Vec<Arc<HierarchyOp>>,
    error_callback_token: Option<SpIBinder>,
    task_fragment_organizer: Option<SpIBinder>,
}
/// Same mutable Framework transaction object on local calls; remote CREATOR
/// allocates a distinct object at the original readTypedObject boundary.
pub struct WindowContainerTransaction { fields: Mutex<Fields> }
impl WindowContainerTransaction {
    /// Original virtual toString reads the current map/list values and Binder identities.
    pub fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut text: Vec<u16> = "WindowContainerTransaction { changes = {".to_utf16_vec();
        for (index, (token, change)) in self.changes().into_iter().enumerate() {
            if index != 0 { text.extend(", ".encode_utf16()); }
            text.extend(crate::native_window_container_token_client::binder_object_to_string(Some(&token))?);
            text.push('=' as u16);
            text.extend(change.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .object_to_string().encode_utf16());
        }
        text.extend("} hops = [".encode_utf16());
        for (index, operation) in self.hierarchy_operations().into_iter().enumerate() {
            if index != 0 { text.extend(", ".encode_utf16()); }
            text.extend(operation.object_to_string()?);
        }
        text.extend("] errorCallbackToken=".encode_utf16());
        let error = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .error_callback_token.clone();
        text.extend(crate::native_window_container_token_client::binder_object_to_string(error.as_ref())?);
        text.extend(" taskFragmentOrganizer=".encode_utf16());
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .task_fragment_organizer.is_some() {
            return Err(unpaired("WCT TaskFragmentOrganizer virtual string has no paired producer"));
        }
        text.extend("null }".encode_utf16());
        Ok(text)
    }
    /// Original no-argument constructor and two field-initializer collections.
    pub fn new() -> Arc<Self> {
        Arc::new(Self { fields: Mutex::new(Fields { changes: Vec::new(),
            hierarchy_ops: Vec::new(), error_callback_token: None,
            task_fragment_organizer: None }) })
    }
    fn get_or_create_change(&self, token: SpIBinder) -> Arc<Mutex<Change>> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, change)) = fields.changes.iter().find(|(binder, _)| *binder == token) {
            return change.clone();
        }
        let hash = native_binder_death::object_identity_hash_code(&token);
        // ArrayMap's signed hash ordering; new equal-hash entries follow existing ones.
        let position = fields.changes.iter().position(|(binder, _)|
            native_binder_death::object_identity_hash_code(binder) > hash).unwrap_or(fields.changes.len());
        let change = Arc::new(Mutex::new(Change::default()));
        fields.changes.insert(position, (token, change.clone()));
        change
    }
    /// Original setBounds first obtains the Change, then copies the Rect fields.
    pub fn set_bounds(&self, token: &WindowContainerToken, bounds: &Rect) -> Result<&Self, CallbackFailure> {
        let change = self.get_or_create_change(token.as_binder_original()?);
        let mut change = change.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        change.configuration.window.bounds = *bounds;
        change.config_set_mask |= CONFIG_WINDOW_CONFIGURATION;
        change.window_set_mask |= WINDOW_CONFIG_BOUNDS;
        Ok(self)
    }
    /// Records the original Change.mWindowingMode independently of configuration masks.
    pub fn set_windowing_mode(&self, token: &WindowContainerToken, mode: i32) -> Result<&Self, CallbackFailure> {
        let change = self.get_or_create_change(token.as_binder_original()?);
        change.lock().unwrap_or_else(std::sync::PoisonError::into_inner).windowing_mode = mode;
        Ok(self)
    }
    /// Original setForceTranslucent changes the field and sets its presence bit.
    pub fn set_force_translucent(&self, token: &WindowContainerToken, value: bool) -> Result<&Self, CallbackFailure> {
        let change = self.get_or_create_change(token.as_binder_original()?);
        let mut change = change.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        change.force_translucent = value;
        change.change_mask |= CHANGE_FORCE_TRANSLUCENT;
        Ok(self)
    }
    /// Original ordered reparent append. Null parent is retained until WMS resolves the default TDA.
    pub fn reparent(&self, token: &WindowContainerToken, parent: Option<&WindowContainerToken>, on_top: bool)
        -> Result<&Self, CallbackFailure> {
        let container = token.as_binder_original()?;
        let reparent = parent.map(WindowContainerToken::as_binder_original).transpose()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hierarchy_ops.push(
            Arc::new(HierarchyOp::new(HIERARCHY_OP_TYPE_REPARENT, Some(container), reparent, on_top)));
        Ok(self)
    }
    /// Original createForReorder writes the same Binder in both token slots.
    pub fn reorder(&self, token: &WindowContainerToken, on_top: bool)
        -> Result<&Self, CallbackFailure> {
        let token = token.as_binder_original()?;
        let operation = HierarchyOp::new(HIERARCHY_OP_TYPE_REORDER, Some(token.clone()), Some(token), on_top);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hierarchy_ops.push(Arc::new(operation));
        Ok(self)
    }
    /// Original ordered adjacent-root append.
    pub fn set_adjacent_roots(&self, first: &WindowContainerToken, second: &WindowContainerToken)
        -> Result<&Self, CallbackFailure> {
        let container = first.as_binder_original()?;
        let reparent = second.as_binder_original()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hierarchy_ops.push(
            Arc::new(HierarchyOp::new(HIERARCHY_OP_TYPE_SET_ADJACENT_ROOTS, Some(container), Some(reparent), false)));
        Ok(self)
    }
    /// Original launch-adjacent flag root append with clearRoot=false.
    pub fn set_launch_adjacent_flag_root(&self, token: &WindowContainerToken) -> Result<&Self, CallbackFailure> {
        let container = token.as_binder_original()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hierarchy_ops.push(
            Arc::new(HierarchyOp::new(HIERARCHY_OP_TYPE_SET_LAUNCH_ADJACENT_FLAG_ROOT, Some(container), None, false)));
        Ok(self)
    }
    /// Original identical hierarchy type, clearRoot=true at root disappearance.
    pub fn clear_launch_adjacent_flag_root(&self, token: &WindowContainerToken) -> Result<&Self, CallbackFailure> {
        let container = token.as_binder_original()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hierarchy_ops.push(
            Arc::new(HierarchyOp::new(HIERARCHY_OP_TYPE_SET_LAUNCH_ADJACENT_FLAG_ROOT, Some(container), None, true)));
        Ok(self)
    }
    /// Original ordered sendPendingIntent append, retaining all three operands.
    pub fn send_pending_intent(&self, sender: NativePendingIntent,
        intent: Option<Arc<Mutex<ParcelledIntent>>>, options: Option<Bundle>) -> &Self {
        let mut operation = HierarchyOp::new(HIERARCHY_OP_TYPE_PENDING_INTENT, None, None, false);
        operation.pending_intent = Some(sender);
        operation.activity_intent = intent;
        operation.launch_options = options;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hierarchy_ops.push(Arc::new(operation));
        self
    }
    /// Original ordered restoreTransientOrder append.
    pub fn restore_transient_order(&self, token: &WindowContainerToken) -> Result<&Self, CallbackFailure> {
        let operation = HierarchyOp::new(HIERARCHY_OP_TYPE_RESTORE_TRANSIENT_ORDER,
            Some(token.as_binder_original()?), None, false);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hierarchy_ops.push(Arc::new(operation));
        Ok(self)
    }
    /// Current map entries retaining the same Change objects, in original ArrayMap order.
    pub fn changes(&self) -> Vec<(SpIBinder, Arc<Mutex<Change>>)> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).changes.clone()
    }
    /// Ordered same HierarchyOp objects, never grouped/reordered with Changes.
    pub fn hierarchy_operations(&self) -> Vec<Arc<HierarchyOp>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hierarchy_ops.clone()
    }
    /// Original isEmpty tests both collections, not the callback/organizer tokens.
    pub fn is_empty(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.changes.is_empty() && fields.hierarchy_ops.is_empty()
    }
    /// Original readMap / readTypedList body for the actual supported producer objects.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let object = Self::new();
        let count = proxy::read_int(parcel);
        for _ in 0..count {
            if proxy::read_int(parcel) != 15 {
                return Err(unpaired("WCT ArrayMap key is not the paired Binder value"));
            }
            let token = proxy::read_strong_binder(parcel)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if proxy::read_int(parcel) != 4 {
                return Err(unpaired("WCT ArrayMap value is not the paired Change Parcelable"));
            }
            let expected = proxy::read_int(parcel);
            let start = parcel.get_data_position();
            let name = proxy::read_string16(parcel);
            if name.as_deref() != Some("android.window.WindowContainerTransaction$Change".to_utf16_vec().as_slice()) {
                return Err(unpaired("WCT ArrayMap Parcelable has another actual creator"));
            }
            let change = Change::read_from_parcel(parcel)?;
            if parcel.get_data_position() - start != expected {
                return Err(unpaired("Parcel Slog.wtfStack length-mismatch path is not paired"));
            }
            let target = object.get_or_create_change(token);
            *target.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = change;
        }
        let count = proxy::read_int(parcel);
        for _ in 0..count {
            if proxy::read_int(parcel) == 0 {
                return Err(unpaired("WCT null HierarchyOp is not produced by initial split attachment"));
            }
            let operation = Arc::new(HierarchyOp::read_from_parcel(parcel)?);
            object.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hierarchy_ops.push(operation);
        }
        let error_callback_token = proxy::read_strong_binder(parcel);
        let task_fragment_organizer = proxy::read_strong_binder(parcel);
        {
            let mut fields = object.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.error_callback_token = error_callback_token;
            fields.task_fragment_organizer = task_fragment_organizer;
        }
        Ok(object)
    }
    /// Original map value tags/length prefix and typed-list presence in field order.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        let changes = self.changes();
        write_int(parcel, changes.len() as i32)?;
        for (token, change) in changes {
            write_int(parcel, 15)?;
            native_binder_failure_sdk::write_strong_binder(parcel, Some(&token))?;
            write_int(parcel, 4)?;
            let length = parcel.get_data_position();
            write_int(parcel, -1)?;
            let start = parcel.get_data_position();
            original(proxy::write_string16(parcel, Some(&"android.window.WindowContainerTransaction$Change".to_utf16_vec())))?;
            change.lock().unwrap_or_else(std::sync::PoisonError::into_inner).write_to_parcel(parcel)?;
            let end = parcel.get_data_position();
            original(unsafe { parcel.set_data_position(length) }.map_err(binder::Status::from))?;
            write_int(parcel, end - start)?;
            original(unsafe { parcel.set_data_position(end) }.map_err(binder::Status::from))?;
        }
        let operations = self.hierarchy_operations();
        write_int(parcel, operations.len() as i32)?;
        for operation in operations { write_int(parcel, 1)?; operation.write_to_parcel(parcel)?; }
        let token = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).error_callback_token.clone();
        native_binder_failure_sdk::write_strong_binder(parcel, token.as_ref())?;
        let organizer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).task_fragment_organizer.clone();
        native_binder_failure_sdk::write_strong_binder(parcel, organizer.as_ref())
    }
    /// Same object lease used by actual SDK methods and local callback arguments.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
    }
    /// Adopts only the allocating constructor's same object.
    /// # Safety
    /// reference remains live until this synchronous allocating-owner retain.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !reference.has_class(REFERENCE_CLASS.identity()) {
            return Err(unpaired("WindowContainerTransaction reference has another issuer"));
        }
        retain(reference.as_ptr());
        Ok(Arc::from_raw(reference.as_ptr().cast()))
    }
}
fn original<T>(value: binder::Result<T>) -> Result<T, CallbackFailure> {
    value.map_err(native_binder_failure_sdk::status_to_callback_failure)
}
fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<(), CallbackFailure> {
    original(proxy::write_int(parcel, value))
}
fn parcel_result<T>(value: std::result::Result<T, binder::StatusCode>) -> Result<T, CallbackFailure> {
    value.map_err(|status| native_binder_failure_sdk::status_to_callback_failure(status.into()))
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
// API: C:android.window.WindowContainerTransaction#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<WindowContainerTransaction>()); }
// API: C:android.window.WindowContainerTransaction#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<WindowContainerTransaction>())); }

/// Reads only the same native transaction receiver. No APP/private layout crosses this boundary.
unsafe fn transaction(value: *const Reference) -> Result<Arc<WindowContainerTransaction>, CallbackFailure> {
    WindowContainerTransaction::from_borrowed_reference(
        value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
unsafe fn token(value: *const Reference) -> Result<Arc<WindowContainerToken>, CallbackFailure> {
    WindowContainerToken::from_borrowed_reference(
        value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
fn completion(result: Result<(), CallbackFailure>) -> *mut c_void {
    match result { Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle() }
}

/// # Safety
/// The raw Parcel remains valid through the creator and the output is writable.
// API: F:android.window.WindowContainerTransaction#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_read(parcel: *const c_void,
    output: *mut Reference) -> *mut c_void {
    completion((|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(WindowContainerTransaction::read_from_parcel(&parcel)?.as_reference());
        Ok(())
    })())
}

/// # Safety
/// The original WCT and the writable Parcel remain borrowed throughout serialization.
// API: M:android.window.WindowContainerTransaction#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_write(value: *const Reference,
    parcel: *mut c_void) -> *mut c_void {
    completion((|| {
        let mut parcel = BorrowedParcel::from_raw(parcel.cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        transaction(value)?.write_to_parcel(&mut parcel)
    })())
}

/// Original sendPendingIntent applied to the Android Parcelable arguments.
/// # Safety
/// The receiver and current input Parcel stay live through synchronous decoding.
// API: M:android.window.WindowContainerTransaction#sendPendingIntent(android.app.PendingIntent,android.content.Intent,android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_send_pending_intent(
    object: *const Reference, input: *const c_void,
) -> *mut c_void {
    completion((|| {
        let parcel = BorrowedParcel::from_raw(input.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let sender = read_pending_intent(&parcel)?;
        let intent = read_intent(&parcel)?;
        let options = if proxy::read_int(&parcel) != 0 {
            Some(Bundle::read_original_body(&parcel)?)
        } else { None };
        let sender = sender.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        transaction(object)?.send_pending_intent(sender, intent, options);
        Ok(())
    })())
}

/// Original finish operation using the recents Task's existing container token.
/// # Safety
/// Both loans were issued by their original allocating owners.
// API: M:android.window.WindowContainerTransaction#restoreTransientOrder(android.window.WindowContainerToken)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_restore_transient_order(
    object: *const Reference, input: *const Reference,
) -> *mut c_void {
    completion((|| {
        let token = token(input)?;
        transaction(object)?.restore_transient_order(&token)?;
        Ok(())
    })())
}
/// Original isEmpty on the actual mutable object.
/// # Safety
/// object is a live allocating-owner reference; output is one writable bool.
// API: M:android.window.WindowContainerTransaction#isEmpty()
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_is_empty(object: *const Reference,
    output: *mut bool) -> *mut c_void {
    completion((|| { let object = transaction(object)?;
        output.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone_from(&object.is_empty());
        Ok(()) })())
}
/// Original setBounds with the caller's current Rect value copied at this call.
/// # Safety
/// object/token are live same-issuer API references.
// API: M:android.window.WindowContainerTransaction#setBounds(android.window.WindowContainerToken,android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_set_bounds(object: *const Reference,
    input: *const Reference, left: i32, top: i32, right: i32, bottom: i32) -> *mut c_void {
    completion((|| { let object = transaction(object)?; let input = token(input)?;
        object.set_bounds(&input, &Rect { left, top, right, bottom })?; Ok(()) })())
}
/// Sets the pending windowing mode on the actual WCT allocation.
/// # Safety
/// object and input are live API references from their original issuers.
// API: M:android.window.WindowContainerTransaction#setWindowingMode(android.window.WindowContainerToken,int)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_set_windowing_mode(
    object: *const Reference, input: *const Reference, mode: i32,
) -> *mut c_void {
    completion((|| {
        let input = token(input)?;
        transaction(object)?.set_windowing_mode(&input, mode)?;
        Ok(())
    })())
}
/// Original setForceTranslucent flag and presence-mask mutation.
/// # Safety
/// object/token are live same-issuer API references.
// API: M:android.window.WindowContainerTransaction#setForceTranslucent(android.window.WindowContainerToken,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_set_force_translucent(object: *const Reference,
    input: *const Reference, force: bool) -> *mut c_void {
    completion((|| { let object = transaction(object)?; let input = token(input)?;
        object.set_force_translucent(&input, force)?; Ok(()) })())
}
/// Original ordered reparent append, retaining a genuinely nullable parent.
/// # Safety
/// object/token/optional parent are live same-issuer API references.
// API: M:android.window.WindowContainerTransaction#reparent(android.window.WindowContainerToken,android.window.WindowContainerToken,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_reparent(object: *const Reference,
    input: *const Reference, parent: *const Reference, on_top: bool) -> *mut c_void {
    completion((|| { let object = transaction(object)?; let input = token(input)?;
        let parent = parent.as_ref().map(|value| WindowContainerToken::from_borrowed_reference(value)).transpose()?;
        object.reparent(&input, parent.as_deref(), on_top)?; Ok(()) })())
}
/// Original ordered append for moving the task within its current parent.
/// # Safety
/// The transaction and token are live references from their Framework owners.
// API: M:android.window.WindowContainerTransaction#reorder(android.window.WindowContainerToken,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_reorder(
    object: *const Reference, input: *const Reference, on_top: bool,
) -> *mut c_void {
    completion((|| {
        let object = transaction(object)?;
        let input = token(input)?;
        object.reorder(&input, on_top)?;
        Ok(())
    })())
}
/// Original ordered adjacent-root operation over the same Binder identities.
/// # Safety
/// object/two tokens are live same-issuer API references.
// API: M:android.window.WindowContainerTransaction#setAdjacentRoots(android.window.WindowContainerToken,android.window.WindowContainerToken)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_set_adjacent_roots(object: *const Reference,
    first: *const Reference, second: *const Reference) -> *mut c_void {
    completion((|| { let object = transaction(object)?; let first = token(first)?; let second = token(second)?;
        object.set_adjacent_roots(&first, &second)?; Ok(()) })())
}
/// Original launch-adjacent root append with clearRoot=false.
/// # Safety
/// object/token are live same-issuer API references.
// API: M:android.window.WindowContainerTransaction#setLaunchAdjacentFlagRoot(android.window.WindowContainerToken)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_set_launch_adjacent_flag_root(object: *const Reference,
    input: *const Reference) -> *mut c_void {
    completion((|| { let object = transaction(object)?; let input = token(input)?;
        object.set_launch_adjacent_flag_root(&input)?; Ok(()) })())
}

/// Original same hierarchy append with clearRoot=true, before inactive exit's early return.
/// # Safety
/// Both issuing references remain live through the synchronous field mutation.
// API: M:android.window.WindowContainerTransaction#clearLaunchAdjacentFlagRoot(android.window.WindowContainerToken)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_clear_launch_adjacent_flag_root(object: *const Reference,
    input: *const Reference) -> *mut c_void {
    completion((|| { let object = transaction(object)?; let input = token(input)?;
        object.clear_launch_adjacent_flag_root(&input)?; Ok(()) })())
}

/// Original same object's virtual toString at the SyncQueue log/error evaluation.
/// # Safety
/// object is live; receive/output are a synchronous writable UTF-16 receiver.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_window_container_transaction_sdk_to_string(object: *const Reference,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), output: *mut c_void) -> *mut c_void {
    completion((|| { let object = transaction(object)?; let text = object.object_to_string()?;
        receive(output, text.as_ptr(), text.len()); Ok(()) })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
