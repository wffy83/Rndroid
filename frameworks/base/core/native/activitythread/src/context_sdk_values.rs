// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Immutable Intent/IntentFilter value projections for the selected SDK Binder callbacks.
//! These values carry no dispatcher, matcher, Context cache or permission authority.
use binder::binder_impl::BorrowedParcel;
use std::sync::Arc;
/// Selected immutable URI facts delivered with the original Intent.
#[derive(Clone, Debug, Default)]
pub struct IntentData {
    /// Original nullable scheme-specific part.
    pub scheme_specific_part: Option<String>,
}
/// Selected real Intent/Bundle payload, preserving each reached null/presence distinction.
#[derive(Clone, Debug, Default)]
pub struct Intent {
    /// Same received owner and process-local policy after the original prepare.
    /// Absent for newly built/sticky value projections, not evidence of no extras.
    pub received_state: Option<super::ReceivedIntentState>,
    /// Original nullable action.
    pub action: Option<String>,
    /// Original flags.
    pub flags: u32,
    /// Original URI projection.
    pub data: IntentData,
    /// UID extra, absent distinct from -1.
    pub extra_uid: Option<i32>,
    /// User handle integer extra.
    pub extra_user_handle: Option<i32>,
    /// UserHandle Parcelable extra: absent / explicit null / identifier.
    pub extra_user: Option<Option<i32>>,
    /// Subscription integer extra.
    pub extra_subscription_index: Option<i32>,
    /// Slot integer extra.
    pub extra_slot_index: Option<i32>,
    /// Original external package array, retaining absent/null and null array elements.
    pub extra_changed_package_list: Option<Option<Arc<Vec<Option<String>>>>>,
    /// Data activity device type.
    pub extra_device_type: Option<i32>,
    /// Data activity flag.
    pub extra_is_active: Option<bool>,
    /// Data activity timestamp.
    pub extra_realtime_ns: Option<i64>,
    /// INPUT_METHOD_CHANGED's original selected ID String extra.
    pub extra_input_method_id: Option<String>,
    /// PACKAGE_CHANGED component string: absent and explicit null remain distinct.
    pub extra_changed_component_name: Option<Option<String>>,
    /// Original component array including its presence, null array and null entries.
    pub extra_changed_component_name_list: Option<Option<Arc<Vec<Option<String>>>>>,
    /// DONT_KILL_APP extra, including explicit false.
    pub extra_dont_kill_app: Option<bool>,
    /// Original nullable reason string, not a generated diagnostic.
    pub extra_reason: Option<Option<String>>,
    /// PACKAGE_REMOVED's original Boolean extra, including explicit false.
    pub extra_replacing: Option<bool>,
    /// WallpaperManager.EXTRA_FROM_FOREGROUND_APP, absent distinct from explicit false.
    pub extra_from_foreground_app: Option<bool>,
    /// Actual appWidgetIds Bundle value, including absent/null/empty distinctions.
    pub extra_app_widget_ids: Option<Option<Arc<Vec<i32>>>>,
    /// Original single appWidgetId, absent independently of its signed value.
    pub extra_app_widget_id: Option<i32>,
    /// DevicePolicyManager.EXTRA_RESOURCE_TYPE, absent distinct from any integer.
    pub extra_resource_type: Option<i32>,
    /// AccountManager.KEY_ACCOUNT_NAME; absent and explicit null remain distinct.
    pub extra_account_name: Option<Option<String>>,
    /// AccountManager.KEY_ACCOUNT_TYPE on the same original received Bundle.
    pub extra_account_type: Option<Option<String>>,
    /// Original nullable Intent.EXTRA_DOCK_STATE, without applying receiver defaults.
    pub extra_dock_state: Option<i32>,
}
impl Intent {
    /// Writes only this selected immutable value payload, not an arbitrary Bundle or owner state.
    pub fn write_to(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), binder::StatusCode> {
        macro_rules! optional { ($value:expr) => {{
            parcel.write(&$value.is_some())?;
            if let Some(value) = &$value { parcel.write(value)?; }
        }}; }
        parcel.write(&self.action)?;
        parcel.write(&(self.flags as i32))?;
        parcel.write(&self.data.scheme_specific_part)?;
        optional!(self.extra_uid); optional!(self.extra_user_handle);
        parcel.write(&self.extra_user.is_some())?;
        if let Some(user) = self.extra_user { optional!(user); }
        optional!(self.extra_subscription_index); optional!(self.extra_slot_index);
        parcel.write(&self.extra_changed_package_list.is_some())?;
        if let Some(values) = &self.extra_changed_package_list {
            parcel.write(&values.as_ref().map(|value| value.as_ref()))?;
        }
        optional!(self.extra_device_type); optional!(self.extra_is_active);
        optional!(self.extra_realtime_ns);
        optional!(self.extra_input_method_id);
        optional!(self.extra_changed_component_name);
        parcel.write(&self.extra_changed_component_name_list.is_some())?;
        if let Some(values) = &self.extra_changed_component_name_list {
            parcel.write(&values.as_ref().map(|value| value.as_ref()))?;
        }
        optional!(self.extra_dont_kill_app);
        optional!(self.extra_reason);
        optional!(self.extra_replacing);
        optional!(self.extra_from_foreground_app);
        parcel.write(&self.extra_app_widget_ids.is_some())?;
        if let Some(values) = &self.extra_app_widget_ids {
            parcel.write(&values.as_ref().map(|value| value.as_ref()))?;
        }
        optional!(self.extra_app_widget_id);
        optional!(self.extra_resource_type);
        optional!(self.extra_account_name);
        optional!(self.extra_account_type);
        optional!(self.extra_dock_state);
        Ok(())
    }
    /// Reads the same typed selected payload, without interpreting its UID as trusted identity.
    pub fn read_from(parcel: &BorrowedParcel<'_>) -> Result<Self, binder::StatusCode> {
        fn optional<T: binder::binder_impl::Deserialize>(parcel: &BorrowedParcel<'_>)
            -> Result<Option<T>, binder::StatusCode> {
            if parcel.read::<bool>()? { parcel.read().map(Some) } else { Ok(None) }
        }
        let action = parcel.read()?;
        let flags: i32 = parcel.read()?;
        let data = IntentData { scheme_specific_part: parcel.read()? };
        let extra_uid = optional(parcel)?;
        let extra_user_handle = optional(parcel)?;
        let extra_user = if parcel.read::<bool>()? { Some(optional(parcel)?) } else { None };
        let extra_subscription_index = optional(parcel)?;
        let extra_slot_index = optional(parcel)?;
        let extra_changed_package_list = if parcel.read::<bool>()? {
            let values: Option<Vec<Option<String>>> = parcel.read()?;
            Some(values.map(Arc::new))
        } else { None };
        let extra_device_type = optional(parcel)?;
        let extra_is_active = optional(parcel)?;
        let extra_realtime_ns = optional(parcel)?;
        let extra_input_method_id = optional(parcel)?;
        let extra_changed_component_name = optional(parcel)?;
        let extra_changed_component_name_list = if parcel.read::<bool>()? {
            let values: Option<Vec<Option<String>>> = parcel.read()?;
            Some(values.map(Arc::new))
        } else { None };
        let extra_dont_kill_app = optional(parcel)?;
        let extra_reason = optional(parcel)?;
        let extra_replacing = optional(parcel)?;
        let extra_from_foreground_app = optional(parcel)?;
        let extra_app_widget_ids = if parcel.read::<bool>()? {
            let values: Option<Vec<i32>> = parcel.read()?;
            Some(values.map(Arc::new))
        } else { None };
        let extra_app_widget_id = optional(parcel)?;
        let extra_resource_type = optional(parcel)?;
        let extra_account_name = optional(parcel)?;
        let extra_account_type = optional(parcel)?;
        let extra_dock_state = optional(parcel)?;
        Ok(Self { received_state: None, action, flags: flags as u32, data, extra_uid, extra_user_handle, extra_user,
            extra_subscription_index, extra_slot_index,
            extra_changed_package_list, extra_device_type, extra_is_active, extra_realtime_ns,
            extra_input_method_id, extra_changed_component_name,
            extra_changed_component_name_list, extra_dont_kill_app, extra_reason, extra_replacing,
            extra_from_foreground_app, extra_app_widget_ids, extra_app_widget_id, extra_resource_type,
            extra_account_name, extra_account_type, extra_dock_state })
    }
}
/// Selected registration's immutable filter input, not a Framework matcher implementation.
#[derive(Clone, Debug, Default)]
pub struct IntentFilter {
    /// Original action insertion order.
    pub actions: Vec<String>,
    /// Original scheme insertion order.
    pub schemes: Vec<String>,
    /// Literal PatternMatcher inputs; matching stays in the original IntentFilter owner.
    pub literal_scheme_specific_parts:Vec<String>,
    /// Original resolve/broadcast priority, initially zero.
    pub priority: i32,
}
impl IntentFilter {
    /// Adds one input action; the original Framework filter performs its own insertion semantics.
    pub fn add_action(&mut self, value: impl Into<String>) { self.actions.push(value.into()); }
    /// Adds one input scheme; no match algorithm is present in the SDK client.
    pub fn add_data_scheme(&mut self, value: impl Into<String>) { self.schemes.push(value.into()); }
    /// Original addDataSchemeSpecificPart(value,PATTERN_LITERAL).
    pub fn add_literal_scheme_specific_part(&mut self,value:impl Into<String>){self.literal_scheme_specific_parts.push(value.into());}
    /// Original IntentFilter.setPriority stores the supplied integer without clamping.
    pub fn set_priority(&mut self, value: i32) { self.priority = value; }
}
/// Original receiver registration inputs; Context/Handler identity is passed separately.
#[derive(Clone, Debug)]
pub struct ReceiverRegistrationSpec {
    /// Selected filter value.
    pub filter: IntentFilter,
    /// Original nullable required permission.
    pub required_permission: Option<String>,
    /// Original registration flags.
    pub flags: u32,
}
impl ReceiverRegistrationSpec {
    /// Writes the real registerReceiver input value in its original evaluation order.
    pub fn write_to(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), binder::StatusCode> {
        parcel.write(&self.filter.actions)?;
        parcel.write(&self.filter.schemes)?;
        parcel.write(&self.filter.literal_scheme_specific_parts)?;
        parcel.write(&self.filter.priority)?;
        parcel.write(&self.required_permission)?;
        parcel.write(&(self.flags as i32))
    }
    /// Decodes only the selected registerReceiver input fields.
    pub fn read_from(parcel: &BorrowedParcel<'_>) -> Result<Self, binder::StatusCode> {
        let actions = parcel.read()?;
        let schemes = parcel.read()?;
        let literal_scheme_specific_parts=parcel.read()?;
        let priority = parcel.read()?;
        let required_permission = parcel.read()?;
        let flags: i32 = parcel.read()?;
        Ok(Self { filter: IntentFilter { actions, schemes,literal_scheme_specific_parts, priority },
            required_permission, flags: flags as u32 })
    }
}
