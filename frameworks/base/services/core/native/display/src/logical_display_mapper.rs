// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Mapper device lifecycle, boot-deferred layouts and ordered transition messages.
//! All mapping and transition callbacks use the one DMS SyncRoot.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::display_service::{display_device::DisplayDevice, display_device_info::DIFF_HDR_SDR_RATIO,
    display_device_repository::{DisplayDeviceRepository, Listener as RepositoryListener},
    display_device_config::{Result, resource}, device_state_to_layout_map::DeviceStateToLayoutMap,
    logical_display::LogicalDisplay, display_group::DisplayGroup, layout::Layout, SyncRoot};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPowerManager};
use native_framework::native_handler_runtime::{Handler, CallbackFailure, HandlerError,
    TypedEventDispatcher, MessageOptions, uptime_millis};
use std::{collections::{BTreeMap, BTreeSet}, sync::{Arc, Mutex, MutexGuard, Weak,
    atomic::{AtomicI32, Ordering}}};
use crate::display_service::config_resources as r;
pub const ADDED: i32 = 1;
pub const CHANGED: i32 = 2;
pub const REMOVED: i32 = 3;
pub const SWAPPED: i32 = 4;
pub const FRAME_RATE_OVERRIDES_CHANGED: i32 = 5;
pub const DEVICE_STATE_TRANSITION: i32 = 6;
pub const HDR_SDR_RATIO_CHANGED: i32 = 7;
const TAG: &str = "LogicalDisplayMapper";
static NEXT_NON_DEFAULT_DISPLAY_ID: AtomicI32 = AtomicI32::new(1);
fn next_id(default: bool) -> i32 { if default { 0 } else { NEXT_NON_DEFAULT_DISPLAY_ID.fetch_add(1, Ordering::SeqCst) } }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
fn log(message: &str) { native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG, message); }
fn warn(message: &str) { native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, TAG, message); }
fn null(message: &str) -> binder::Status { binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, Some(message)) }
fn same_device(a: &Arc<dyn DisplayDevice>, b: &Arc<dyn DisplayDevice>) -> bool {
    std::ptr::eq(Arc::as_ptr(a).cast::<()>(), Arc::as_ptr(b).cast::<()>())
}
pub trait Listener: Send + Sync + 'static {
    fn source_root(&self) -> Result<Arc<crate::display_service::service::DisplayManagerService>>;
    fn on_logical_display_event_locked(&self, display: Arc<LogicalDisplay>, event: i32) -> Result<()>;
    fn on_display_group_event_locked(&self, id: i32, event: i32) -> Result<()>;
    fn on_traversal_requested(&self) -> Result<()>;
}
struct State {
    displays: BTreeMap<i32, Arc<LogicalDisplay>>,
    groups: BTreeMap<i32, Arc<DisplayGroup>>,
    device_groups: BTreeMap<i32, i32>,
    named_groups: BTreeMap<Option<Vec<u16>>, i32>,
    virtual_devices: BTreeMap<String, i32>,
    updated_displays: BTreeMap<i32, i32>,
    updated_groups: BTreeMap<i32, i32>,
    display_events: BTreeMap<i32, i32>,
    group_events: BTreeMap<i32, i32>,
    next_group: i32,
    current_layout: Option<Arc<Mutex<Layout>>>,
    device_state: i32,
    device_state_after_boot: i32,
    interactive: bool,
    boot_completed: bool,
    pending_device_state: i32,
}
pub struct LogicalDisplayMapper {
    sync_root: Arc<SyncRoot>,
    // DMS retains the repository for the Mapper's entire callable lifetime. The repository
    // retains this Listener; the backreference must not form an uncollectable Arc cycle.
    repo: Weak<DisplayDeviceRepository>,
    layouts: DeviceStateToLayoutMap,
    listener: Arc<dyn Listener>,
    power: NativeContextPowerManager,
    handler: Handler,
    single_display_demo: bool,
    _concurrent_internal_displays: bool,
    wake_states: BTreeSet<i32>,
    sleep_states: BTreeSet<i32>,
    state: Mutex<State>,
}
impl LogicalDisplayMapper {
    /// DMS must retain repo while this Mapper is reachable. Its listener owns Mapper until
    /// DMS releases the repository, then both can be freed without a permanent reference cycle.
    pub fn new(context: &NativeApplicationContext, repo: &Arc<DisplayDeviceRepository>,
        listener: Arc<dyn Listener>, sync_root: Arc<SyncRoot>, handler: &Handler) -> Result<Arc<Self>> {
        // Original delegating constructor evaluates the layout map before the primary body.
        let layouts = DeviceStateToLayoutMap::new()?;
        let power = context.power_manager()?.ok_or_else(|| null("PowerManager.isInteractive"))?;
        let interactive = power.is_interactive()?;
        let handler = handler.create_handler(true, false);
        let single_display_demo = native_framework::native_system_properties::get_boolean("persist.demo.singledisplay", false)?;
        let concurrent = context.context_boolean_classified(r::CONFIG_SUPPORTSCONCURRENTINTERNALDISPLAYS).map_err(resource)?;
        let wake = context.context_int_array(r::CONFIG_DEVICESTATESONWHICHTOWAKEUP).map_err(resource)?;
        let sleep = context.context_int_array(r::CONFIG_DEVICESTATESONWHICHTOSLEEP).map_err(resource)?;
        let value = Arc::new(Self { sync_root, repo: Arc::downgrade(repo), layouts, listener,
            power, handler, single_display_demo, _concurrent_internal_displays: concurrent,
            wake_states: wake.into_iter().collect(), sleep_states: sleep.into_iter().collect(),
            state: Mutex::new(State { displays: BTreeMap::new(), groups: BTreeMap::new(),
                device_groups: BTreeMap::new(), named_groups: BTreeMap::new(), virtual_devices: BTreeMap::new(),
                updated_displays: BTreeMap::new(), updated_groups: BTreeMap::new(),
                display_events: BTreeMap::new(), group_events: BTreeMap::new(), next_group: 1,
                current_layout: None, device_state: -1, device_state_after_boot: -1, interactive,
                boot_completed: false, pending_device_state: -1 }) });
        repo.add_listener(value.clone());
        Ok(value)
    }
    fn repo(&self) -> Arc<DisplayDeviceRepository> { self.repo.upgrade().expect("DMS repository lifetime contract") }
    pub fn display(&self, id: i32, include_disabled: bool) -> Option<Arc<LogicalDisplay>> {
        let _root = self.sync_root.enter();
        let display = lock(&self.state).displays.get(&id).cloned()?;
        if include_disabled || display.is_enabled() { Some(display) } else { None }
    }
    /// Original getDisplayIdsLocked: SparseArray ID order, enabled filter, then DisplayInfo
    /// access for the Binder caller. The caller already holds the shared SyncRoot.
    pub fn display_ids_for_uid(&self, uid: i32, include_disabled: bool)
        -> crate::display_service::service::DisplayQueryResult<Vec<i32>> {
        let _root = self.sync_root.enter();
        let displays = lock(&self.state).displays.iter()
            .map(|(&id, display)| (id, display.clone())).collect::<Vec<_>>();
        let mut ids = Vec::with_capacity(displays.len());
        for (id, display) in displays {
            if !include_disabled && !display.is_enabled() { continue; }
            if display.display_info()?.has_access(uid)? { ids.push(id); }
        }
        Ok(ids)
    }
    pub fn display_for_device(&self, device: &Arc<dyn DisplayDevice>, include_disabled: bool) -> Option<Arc<LogicalDisplay>> {
        let _root = self.sync_root.enter();
        let count = lock(&self.state).displays.len();
        for index in 0..count {
            let display = lock(&self.state).displays.values().nth(index).expect("Mapper display index").clone();
            if display.primary_device().as_ref().map_or(false, |primary| same_device(primary, device)) {
                return if include_disabled || display.is_enabled() { Some(display) } else { None };
            }
        }
        None
    }
    /// Original getDisplayInfoForStateLocked: layout-state fallback, physical-device lookup,
    /// then a fresh DisplayInfo copy whose logical ID is the requested layout entry's ID.
    pub fn display_info_for_state(&self, device_state: i32, display_id: i32)
        -> Result<Option<native_framework::native_display_info::DisplayInfo>> {
        let _root = self.sync_root.enter();
        let layout = self.layouts.get(device_state);
        let Some(entry) = lock(&layout).by_id(display_id) else { return Ok(None); };
        let Some(device) = self.repo().by_physical_address_locked(entry.address)? else {
            let current_state = lock(&self.state).device_state;
            warn(&format!("The display device ({}), is not available for the display state {current_state}",
                native_framework::native_display_client::physical_address_to_string(entry.address)));
            return Ok(None);
        };
        let Some(display) = self.display_for_device(&device, true) else {
            let current_state = lock(&self.state).device_state;
            warn(&format!("The logical display associated with address ({}), is not available for the display state {current_state}",
                native_framework::native_display_client::physical_address_to_string(entry.address)));
            return Ok(None);
        };
        let mut info = (*display.display_info()?).clone();
        info.display_id = display_id;
        Ok(Some(info))
    }
    pub fn for_each(&self, include_disabled: bool, mut consumer: impl FnMut(Arc<LogicalDisplay>) -> Result<()>) -> Result<()> {
        let _root = self.sync_root.enter();
        let count = lock(&self.state).displays.len();
        for index in 0..count {
            let display = lock(&self.state).displays.values().nth(index).expect("Mapper display index").clone();
            if include_disabled || display.is_enabled() { consumer(display)?; }
        }
        Ok(())
    }
    pub fn group(&self, id: i32) -> Option<Arc<DisplayGroup>> {
        let _root = self.sync_root.enter(); lock(&self.state).groups.get(&id).cloned()
    }
    pub fn group_id(&self, display_id: i32) -> i32 {
        let _root = self.sync_root.enter();
        let Some(display) = self.display(display_id, true) else { return -1; };
        let count = lock(&self.state).groups.len();
        for index in 0..count {
            let group = lock(&self.state).groups.values().nth(index).expect("Mapper group index").clone();
            if group.contains(&display) { return group.id(); }
        }
        -1
    }
    pub fn associate_virtual_device(&self, device: &dyn DisplayDevice, virtual_id: i32) {
        let _root = self.sync_root.enter(); lock(&self.state).virtual_devices.insert(device.unique_id().to_owned(), virtual_id);
    }
    pub fn on_boot_completed(self: &Arc<Self>) -> Result<()> {
        let _root = self.sync_root.enter();
        lock(&self.state).boot_completed = true;
        let pending = lock(&self.state).device_state_after_boot;
        if pending != -1 { self.set_device_state(pending, false)?; }
        Ok(())
    }
    pub fn set_device_state(self: &Arc<Self>, state: i32, override_active: bool) -> Result<()> {
        let _root = self.sync_root.enter();
        if !lock(&self.state).boot_completed {
            lock(&self.state).device_state_after_boot = state;
            return Ok(());
        }
        let (old, interactive, boot_completed) = {
            let fields = lock(&self.state);
            (fields.device_state, fields.interactive, fields.boot_completed)
        };
        log(&format!("Requesting Transition to state: {state}, from state={old}, interactive={interactive}, mBootCompleted={boot_completed}"));
        self.reset_layout(old, state, true)?;
        lock(&self.state).pending_device_state = state;
        lock(&self.state).device_state_after_boot = -1;
        let wake = self.wake_states.contains(&state) && !self.wake_states.contains(&old)
            && !interactive && boot_completed;
        let sleep = old != -1 && self.sleep_states.contains(&state) && !self.sleep_states.contains(&old)
            && !override_active && interactive && boot_completed;
        if self.all_transitioning_displays_off()? && !wake && !sleep {
            return self.transition_to_pending_state();
        }
        self.update(-1)?;
        if wake || sleep { self.post_transition_message(Some(wake), 0)?; }
        self.post_transition_message(None, 500)
    }
    pub fn on_early_interactivity_change(&self, interactive: bool) -> Result<()> {
        let _root = self.sync_root.enter();
        if lock(&self.state).interactive != interactive {
            lock(&self.state).interactive = interactive;
            self.finish_state_transition(false)?;
        }
        Ok(())
    }
    fn post_transition_message(self: &Arc<Self>, power: Option<bool>, delay: u64) -> Result<()> {
        let event = TransitionMessage { owner: self.clone(), power,
            _service: self.listener.source_root()? };
        match self.handler.typed(Arc::new(TransitionDispatch)).send_at_time(
            event, uptime_millis().saturating_add(delay),
            MessageOptions { what: if power.is_some() { 0 } else { 1 }, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(original)) => Err(Box::new(original)),
            Err(error) => Err(error.into()),
        }
    }
    fn reset_layout(&self, from: i32, to: i32, transition: bool) -> Result<()> {
        let from = self.layouts.get(from);
        let to = self.layouts.get(to);
        let count = lock(&self.state).displays.len();
        for index in 0..count {
            let display = lock(&self.state).displays.values().nth(index).expect("Mapper display index").clone();
            let Some(device) = display.primary_device() else { continue; };
            let info = device.display_device_info()?;
            let address = lock(&info).physical_address;
            let before = address.and_then(|address| lock(&from).by_address(address));
            let after = address.and_then(|address| lock(&to).by_address(address));
            let missing = before.is_none() != after.is_none();
            let enabled_before = before.as_ref().map_or(true, |entry| entry.enabled);
            let enabled_after = after.as_ref().map_or(true, |entry| entry.enabled);
            let new_id = before.as_ref().zip(after.as_ref()).map_or(false, |(a, b)| a.id != b.id);
            if display.in_transition() || enabled_before != enabled_after || new_id || missing {
                if transition != display.in_transition() {
                    log(&format!("Set isInTransition on display {}: {transition}", display.id()));
                }
                display.set_in_transition(transition);
                lock(&self.state).updated_displays.insert(display.id(), 1);
            }
        }
        Ok(())
    }
    fn all_transitioning_displays_off(&self) -> Result<bool> {
        let count = lock(&self.state).displays.len();
        for index in 0..count {
            let display = lock(&self.state).displays.values().nth(index).expect("Mapper display index").clone();
            if !display.in_transition() { continue; }
            if let Some(device) = display.primary_device() {
                let info = device.display_device_info()?;
                if lock(&info).state != 1 { return Ok(false); }
            }
        }
        Ok(true)
    }
    fn transition_to_pending_state(&self) -> Result<()> {
        let (old, pending) = { let fields = lock(&self.state); (fields.device_state, fields.pending_device_state) };
        self.reset_layout(old, pending, false)?;
        {
            let mut fields = lock(&self.state);
            fields.device_state = fields.pending_device_state;
            fields.pending_device_state = -1;
        }
        self.apply_layout()?;
        self.update(-1)
    }
    fn finish_state_transition(&self, force: bool) -> Result<()> {
        let (pending, current, interactive, boot) = {
            let fields = lock(&self.state);
            (fields.pending_device_state, fields.device_state, fields.interactive, fields.boot_completed)
        };
        if pending == -1 { return Ok(()); }
        let waking = self.wake_states.contains(&pending) && !self.wake_states.contains(&current)
            && !interactive && boot;
        let sleeping = self.sleep_states.contains(&pending) && !self.sleep_states.contains(&current)
            && interactive && boot;
        let off = self.all_transitioning_displays_off()?;
        if (off && !waking && !sleeping) || force {
            self.transition_to_pending_state()?;
            self.handler.remove_messages(1);
        }
        Ok(())
    }
    fn create_display(&self, device: Option<Arc<dyn DisplayDevice>>, id: i32) -> Result<Arc<LogicalDisplay>> {
        let display = Arc::new(LogicalDisplay::new(self.sync_root.clone(), id, id, device));
        display.update(&self.repo())?;
        if display.display_info()?.kind == 1 && self.layouts.size() > 1 { display.set_enabled(false); }
        let old = lock(&self.state).displays.insert(id, display.clone());
        drop(old);
        Ok(display)
    }
    fn initialize_default(&self, device: &dyn DisplayDevice) -> Result<()> {
        let layout = self.layouts.get(-1);
        if lock(&layout).by_id(0).is_some() { return Ok(()); }
        let reference = device.display_device_info()?;
        let address = lock(&reference).physical_address.ok_or_else(|| null("default display address"))?;
        lock(&layout).create_default(address, next_id)?;
        Ok(())
    }
    fn set_enabled(&self, display: &LogicalDisplay, mut enabled: bool) -> Result<()> {
        let info = display.display_info()?;
        if enabled && self.single_display_demo && info.kind != 1 {
            log(&format!("Not creating a logical display for a secondary display because single display demo mode is enabled: {info}"));
            enabled = false;
        }
        if display.is_enabled() != enabled {
            log(&format!("SetEnabled on display {}: {enabled}", display.id()));
            display.set_enabled(enabled);
        }
        Ok(())
    }
    fn apply_layout(&self) -> Result<()> {
        let (layout, old, device_state) = {
            let mut state = lock(&self.state);
            let layout = self.layouts.get(state.device_state);
            let old = state.current_layout.replace(layout.clone());
            (layout, old, state.device_state)
        };
        let current_text = lock(&layout).to_string();
        let old_text = old.as_ref().map_or_else(|| "null".to_owned(), |v| lock(v).to_string());
        log(&format!("Applying layout: {current_text}, Previous layout: {old_text}"));
        let count = lock(&layout).size();
        for index in 0..count {
            let entry = lock(&layout).at(index);
            let Some(device) = self.repo().by_physical_address_locked(entry.address)? else {
                warn(&format!("The display device ({}), is not available for the display state {device_state}",
                    native_framework::native_display_client::physical_address_to_string(entry.address)));
                continue;
            };
            let display = match self.display(entry.id, true) {
                Some(display) => display, None => self.create_display(None, entry.id)?,
            };
            let old = self.display_for_device(&device, true).ok_or_else(|| null("LogicalDisplay.swapDisplaysLocked target"))?;
            if !Arc::ptr_eq(&display, &old) { display.swap_displays(&old)?; }
            let config = device.display_device_config()?;
            display.set_position(entry.position);
            display.set_lead(entry.lead);
            display.set_layout_limited_refresh_rate(config.refresh_range(entry.refresh_rate_zone_id.as_deref()));
            display.set_thermal_refresh_rates(config.thermal_refresh_rates(entry.thermal_refresh_rate_id.as_deref()));
            self.set_enabled(&display, entry.enabled)?;
            display.set_thermal_brightness_id(entry.thermal_brightness_id.clone().unwrap_or_else(|| "default".to_utf16_vec()));
            display.set_group_name(Some(entry.group_name.clone()));
        }
        Ok(())
    }
    fn device_added(&self, device: Arc<dyn DisplayDevice>) -> Result<()> {
        let reference = device.display_device_info()?;
        if lock(&reference).flags & 1 != 0 { self.initialize_default(device.as_ref())?; }
        self.create_display(Some(device), next_id(false))?;
        self.apply_layout()?;
        self.update(-1)
    }
    fn device_removed(&self, device: &Arc<dyn DisplayDevice>) -> Result<()> {
        let layout = self.layouts.get(-1);
        let Some(entry) = lock(&layout).by_id(0) else { return Ok(()); };
        let reference = device.display_device_info()?;
        let address = lock(&reference).physical_address;
        lock(&self.state).virtual_devices.remove(device.unique_id());
        if Some(entry.address) == address {
            lock(&layout).remove(0);
            let count = lock(&self.state).displays.len();
            for index in 0..count {
                let display = lock(&self.state).displays.values().nth(index).expect("Mapper display index").clone();
                let Some(next) = display.primary_device() else { continue; };
                let info = next.display_device_info()?;
                let value = lock(&info).clone();
                if value.flags & 1 != 0 && value.physical_address != address {
                    lock(&layout).create_default(value.physical_address.ok_or_else(|| null("default display address"))?, next_id)?;
                    self.apply_layout()?;
                    return Ok(());
                }
            }
        }
        Ok(())
    }
    fn assign_group(&self, display: &Arc<LogicalDisplay>) -> Result<()> {
        let Some(device) = display.primary_device() else { return Ok(()); };
        let linked = lock(&self.state).virtual_devices.get(device.unique_id()).copied();
        let mut id = self.group_id(display.id());
        let old = self.group(id);
        let linked_group = linked.and_then(|linked| {
            let state = lock(&self.state);
            // Preserve AOSP's strictly > 0 index check, including the first-key behavior.
            state.device_groups.keys().position(|key| *key == linked).filter(|index| *index > 0)
                .and_then(|_| state.device_groups.get(&linked).copied())
        });
        let name = display.group_name();
        let info = device.display_device_info()?;
        let needs_own = lock(&info).flags & (1 << 14) != 0 || name.as_ref().map_or(false, |v| !v.is_empty());
        let needs_device = !needs_own && linked.is_some();
        if id == -1 || (id != 0) != needs_own || (linked_group == Some(id)) != needs_device {
            let mut state = lock(&self.state);
            id = if needs_device {
                let linked = linked.expect("linked device group");
                let mut value = state.device_groups.get(&linked).copied().unwrap_or(0);
                if value == 0 {
                    value = state.next_group; state.next_group = state.next_group.wrapping_add(1);
                    state.device_groups.insert(linked, value);
                }
                value
            } else if !needs_own { 0 }
            else if let Some(id) = state.named_groups.get(&name) { *id }
            else {
                let id = state.next_group; state.next_group = state.next_group.wrapping_add(1);
                state.named_groups.insert(name, id); id
            };
        }
        let group = match self.group(id) {
            Some(group) => group,
            None => {
                let group = Arc::new(DisplayGroup::new(self.sync_root.clone(), id));
                lock(&self.state).groups.insert(id, group.clone()); group
            },
        };
        if old.as_ref().map_or(true, |old| !Arc::ptr_eq(old, &group)) {
            if let Some(old) = &old { old.remove(display); }
            group.add(display.clone());
            display.set_group_id(id);
            log(&format!("Setting new display group {id} for display {}, from previous group: {}",
                display.id(), old.as_ref().map_or_else(|| "null".to_owned(), |old| old.id().to_string())));
        }
        Ok(())
    }
    pub fn update(&self, diff: i32) -> Result<()> {
        let _root = self.sync_root.enter();
        let repo = self.repo();
        let count = lock(&self.state).displays.len();
        for index in (0..count).rev() {
            let (id, display) = { let state = lock(&self.state); let (id, display) = state.displays.iter().nth(index).expect("Mapper display index"); (*id, display.clone()) };
            self.assign_group(&display)?;
            let dirty = display.is_dirty();
            let old = display.display_info()?.as_ref().clone();
            let old_non_override = display.non_override_display_info();
            display.update(&repo)?;
            let info = display.display_info()?;
            let updated = lock(&self.state).updated_displays.get(&id).copied().unwrap_or(0);
            if !display.is_valid() {
                lock(&self.state).updated_displays.remove(&id);
                if let Some(group) = self.group(self.group_id(id)) { group.remove(&display); }
                if updated != 0 {
                    log(&format!("Removing display: {id}"));
                    lock(&self.state).display_events.insert(id, REMOVED);
                } else {
                    let removed = lock(&self.state).displays.remove(&id);
                    drop(removed);
                }
                continue;
            }
            let event = if updated == 0 {
                log(&format!("Adding new display: {id}: {info}")); Some(ADDED)
            } else if old.unique_id != info.unique_id { Some(SWAPPED) }
            else if dirty || !old.equals(&info)? {
                Some(if diff == DIFF_HDR_SDR_RATIO { HDR_SDR_RATIO_CHANGED } else { CHANGED })
            } else if updated == 1 { Some(DEVICE_STATE_TRANSITION) }
            else if !lock(&display.pending_frame_rate_uids()).is_empty() { Some(FRAME_RATE_OVERRIDES_CHANGED) }
            else if !old_non_override.equals(&display.non_override_display_info())? { Some(CHANGED) }
            else { None };
            let mut state = lock(&self.state);
            if let Some(event) = event { state.display_events.insert(id, event); }
            state.updated_displays.insert(id, 2);
        }
        let count = lock(&self.state).groups.len();
        for index in (0..count).rev() {
            let group = lock(&self.state).groups.values().nth(index).expect("Mapper group index").clone();
            let id = group.id();
            let previous = lock(&self.state).updated_groups.get(&id).copied();
            let count = group.change_count();
            if group.is_empty() {
                let mut state = lock(&self.state); state.updated_groups.remove(&id);
                if previous.is_some() { state.group_events.insert(id, REMOVED); }
                continue;
            }
            let mut state = lock(&self.state);
            if previous.is_none() { state.group_events.insert(id, ADDED); }
            else if previous != Some(count) { state.group_events.insert(id, CHANGED); }
            state.updated_groups.insert(id, count);
        }
        // Same message-type order and descending IDs; storage borrows never span a callback.
        self.send_display_events(DEVICE_STATE_TRANSITION)?;
        self.send_group_events(ADDED)?;
        for event in [REMOVED, CHANGED, FRAME_RATE_OVERRIDES_CHANGED, SWAPPED, ADDED, HDR_SDR_RATIO_CHANGED] { self.send_display_events(event)?; }
        self.send_group_events(CHANGED)?;
        self.send_group_events(REMOVED)?;
        let mut state = lock(&self.state);
        state.display_events.clear(); state.group_events.clear();
        Ok(())
    }
    fn send_display_events(&self, event: i32) -> Result<()> {
        let count = lock(&self.state).display_events.len();
        for index in (0..count).rev() {
            let (id, value) = { let state = lock(&self.state); let (id, value) = state.display_events.iter().nth(index).expect("Mapper event index"); (*id, *value) };
            if value != event { continue; }
            let display = self.display(id, true).ok_or_else(|| null("Mapper event display"))?;
            self.listener.on_logical_display_event_locked(display, event)?;
            if event == REMOVED { let removed = lock(&self.state).displays.remove(&id); drop(removed); }
        }
        Ok(())
    }
    fn send_group_events(&self, event: i32) -> Result<()> {
        let count = lock(&self.state).group_events.len();
        for index in (0..count).rev() {
            let (id, value) = { let state = lock(&self.state); let (id, value) = state.group_events.iter().nth(index).expect("Mapper group event index"); (*id, *value) };
            if value != event { continue; }
            self.listener.on_display_group_event_locked(id, event)?;
            if event == REMOVED {
                let removed = lock(&self.state).groups.remove(&id); drop(removed);
                let mut state = lock(&self.state);
                let linked = state.device_groups.iter().find(|(_, value)| **value == id).map(|(key, _)| *key);
                if let Some(linked) = linked { state.device_groups.remove(&linked); }
            }
        }
        Ok(())
    }
}
impl RepositoryListener for LogicalDisplayMapper {
    fn on_display_device_event_locked(&self, device: Arc<dyn DisplayDevice>, event: i32) -> Result<()> {
        let _root = self.sync_root.enter();
        match event {
            crate::display_service::display_adapter::ADDED => self.device_added(device),
            crate::display_service::display_adapter::REMOVED => { self.device_removed(&device)?; self.update(-1) },
            _ => Ok(()),
        }
    }
    fn on_display_device_changed_locked(&self, _device: Arc<dyn DisplayDevice>, diff: i32) -> Result<()> {
        let _root = self.sync_root.enter();
        self.finish_state_transition(false)?;
        self.update(diff)
    }
    fn on_traversal_requested(&self) -> Result<()> { self.listener.on_traversal_requested() }
}

struct TransitionMessage {
    owner: Arc<LogicalDisplayMapper>,
    power: Option<bool>,
    // The original inner Handler/Runnable retains the enclosing DMS, including repository.
    // Queued/cancelled/refused messages must not outlive a weak-only owner backreference.
    _service: Arc<crate::display_service::service::DisplayManagerService>,
}
struct TransitionDispatch;
impl TypedEventDispatcher<TransitionMessage> for TransitionDispatch {
    fn dispatch(&self, event: TransitionMessage) {
        self.try_dispatch(event).expect("Mapper transition callback failed");
    }
    fn try_dispatch(&self, event: TransitionMessage) -> std::result::Result<(), CallbackFailure> {
        let result: Result<()> = match event.power {
                Some(wake) => {
                    let result = if wake { event.owner.power.wake_up(uptime_millis() as i64, 12, "server.display:unfold") }
                        else { event.owner.power.go_to_sleep(uptime_millis() as i64, 13, 2) };
                    result.map_err(|error| Box::new(native_framework::native_binder_death::failure::status_to_callback_failure(error))
                        as Box<dyn std::error::Error + Send + Sync>)
                }
                None => {
                    let _root = event.owner.sync_root.enter();
                    event.owner.finish_state_transition(true)
                }
            };
        result.map_err(|error| {
            let failure = match error.downcast::<CallbackFailure>() { Ok(original) => *original,
                Err(error) => CallbackFailure::from_boxed(error) };
            failure
        })
    }
}
