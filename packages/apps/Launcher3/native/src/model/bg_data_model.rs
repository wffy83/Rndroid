// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same BgDataModel callback and ItemInfo value contracts inside the Launcher APP.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{data::{item_info_ref::ItemInfoRef, app_info::AppInfo}, string_cache::StringCache};
use crate::util::{component_key::ComponentKey, int_set::IntSet, runnable_list::RunnableList};
use native_handler_runtime::CallbackFailure;
use std::{collections::{BTreeMap, HashMap, HashSet}, rc::Rc, sync::{Arc, Mutex, MutexGuard}};
use native_monitor_client::Monitor;

#[derive(Clone, Eq, PartialEq, Hash)]
pub struct PackageUserKey { pub package_name: Vec<u16>, pub user: i32 }
/// The SAME array allocated by copyData, passed to every callback and stored
/// directly in AllAppsStore. A receiver clone retains rather than copies it.
pub type AppInfoArray=Arc<[Arc<Mutex<AppInfo>>]>;
/// The MODEL collector publishes one immutable package/user-to-UID map to all callbacks.
pub type PackageUserToUidMap = Arc<HashMap<PackageUserKey, i32>>;

pub(super) fn collect_app_uids(apps: &AppInfoArray) -> Result<PackageUserToUidMap, CallbackFailure> {
    let mut packages = HashMap::new();
    for row in apps.iter() {
        let (component, user, uid) = {
            let row = row.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (row.component_name.clone(), row.icon_info.info.user, row.uid)
        };
        let component = component.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let key = PackageUserKey { package_name: component.package_name()?, user };
        // Collectors.toMap's merge function keeps the first UID for the same package/user.
        packages.entry(key).or_insert(uid);
    }
    Ok(Arc::new(packages))
}

pub type ItemInfoList=Arc<Vec<ItemInfoRef>>;
pub struct FixedContainerItemFields { pub container_id: i32, pub items: ItemInfoList }
/// Original FixedContainerItems object; clone is the SAME object and its same
/// unmodifiable backing list, not another wrapper/list assigned during bind.
pub type FixedContainerItems = Arc<FixedContainerItemFields>;
/// Deep-shortcut counts published as a single shallow model snapshot.
#[derive(Clone, Default)]
pub struct DeepShortcutMap(Arc<Mutex<HashMap<Arc<ComponentKey>, i32>>>);

impl DeepShortcutMap {
    fn entries(&self) -> MutexGuard<'_, HashMap<Arc<ComponentKey>, i32>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn snapshot(&self) -> Result<Self, CallbackFailure> {
        let entries = self.entries();
        let mut copy = HashMap::new();
        copy.try_reserve(entries.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        copy.extend(entries.iter().map(|(key, count)| (key.clone(), *count)));
        Ok(Self(Arc::new(Mutex::new(copy))))
    }

    pub(crate) fn clear(&self) { self.entries().clear(); }
}

pub fn deep_shortcut_count(map: &DeepShortcutMap,
    component: Option<native_component_name_sdk::ComponentName>, user: Option<i32>)
    -> Result<i32, CallbackFailure> {
    let key = ComponentKey::new(component, user)?;
    Ok(map.entries().get(&key).copied().unwrap_or(0))
}

/// The original BgDataModel monitor covers model transactions. The storage
/// Mutex is only a short native borrow and is never held through a callback.
pub struct BgDataModel {
    pub(crate) monitor: Monitor,
    pub(crate) deep_shortcut_map:DeepShortcutMap,
    widgets_model: super::widgets_model::WidgetsModel,
    state: Mutex<State>,
}
#[derive(Default)]
pub(crate) struct State {
    pub items_id_map: BTreeMap<i32, ItemInfoRef>,
    pub workspace_items: Vec<ItemInfoRef>,
    pub app_widgets: Vec<ItemInfoRef>,
    pub folders: BTreeMap<i32, Arc<Mutex<super::data::folder_info::FolderInfo>>>,
    pub extra_items: BTreeMap<i32, FixedContainerItems>,
    pub string_cache: StringCache,
    pub last_bind_id: i32,
}
pub struct WorkspaceSnapshot {
    pub workspace_items: Vec<ItemInfoRef>,
    pub app_widgets: Vec<ItemInfoRef>,
    pub ordered_screen_ids: Vec<i32>,
    pub extra_items: Vec<FixedContainerItems>,
    pub binding_id: i32,
    pub item_count: i32,
}
impl BgDataModel {
    pub fn new() -> Result<Self,CallbackFailure> {
        let deep_shortcut_map=DeepShortcutMap::default();
        Ok(Self { monitor: Monitor::new(),deep_shortcut_map, widgets_model: super::widgets_model::WidgetsModel::new()?,
            state: Mutex::new(State::default()) })
    }
    pub fn widgets_model(&self) -> &super::widgets_model::WidgetsModel { &self.widgets_model }
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub fn last_bind_id(&self) -> i32 {
        let _monitor = self.monitor.enter();
        self.state().last_bind_id
    }
    /// ModelVerifier's original plain field read, without taking the model monitor.
    pub(crate) fn last_bind_id_unmonitored(&self) -> i32 { self.state().last_bind_id }
    pub fn string_cache(&self) -> StringCache {
        let _monitor = self.monitor.enter();
        self.state().string_cache.clone()
    }
    /// Original getAllWorkspaceItems shallow-copies workspace items first,
    /// then widgets, under this same model monitor.
    pub fn all_workspace_items(&self) -> Vec<ItemInfoRef> {
        let _monitor = self.monitor.enter();
        let state = self.state();
        let mut items = Vec::with_capacity(state.workspace_items.len() + state.app_widgets.len());
        items.extend(state.workspace_items.iter().cloned());
        items.extend(state.app_widgets.iter().cloned());
        items
    }
    /// Original unsynchronized forAllWorkspaceItemInfos. The caller owns the
    /// model monitor. SparseArray's value iterator rechecks size at every step;
    /// no native storage loan spans the original Consumer call.
    pub(crate) fn for_all_workspace_item_infos(&self,user:i32,
        mut operation:impl FnMut(&Arc<Mutex<super::data::workspace_item_info::WorkspaceItemInfo>>)->Result<(),CallbackFailure>)
        ->Result<(),CallbackFailure>{
        let mut index=0;
        loop{
            let next={let state=self.state();
                if index>=state.items_id_map.len(){None}else{state.items_id_map.values().nth(index).cloned()}};
            let Some(next)=next else{break;};index+=1;
            if let ItemInfoRef::Workspace(item)=next{
                let same_user=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.user==user;
                if same_user{operation(&item)?;}
            }
        }
        let mut index=self.state().extra_items.len() as i32-1;
        while index>=0{
            let extra=self.state().extra_items.values().nth(index as usize).cloned()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for item in extra.items.iter().cloned(){
                if let ItemInfoRef::Workspace(item)=item{
                    let same_user=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.user==user;
                    if same_user{operation(&item)?;}
                }
            }
            index-=1;
        }
        Ok(())
    }
    /// Same synchronized clear order. All object retirement is outside the
    /// storage Mutex while remaining in the original logical model monitor.
    pub fn clear(&self)->Result<(),CallbackFailure> {
        let _monitor=self.monitor.enter();
        let retired={std::mem::take(&mut self.state().workspace_items)};drop(retired);
        let retired={std::mem::take(&mut self.state().app_widgets)};drop(retired);
        let retired={std::mem::take(&mut self.state().folders)};drop(retired);
        let retired={std::mem::take(&mut self.state().items_id_map)};drop(retired);
        self.deep_shortcut_map.clear();
        let retired={std::mem::take(&mut self.state().extra_items)};drop(retired);
        Ok(())
    }
    pub fn update_deep_shortcut_counts(&self,package:Option<&[u16]>,user:i32,
        shortcuts:&[native_context_sdk::ShortcutInfo])->Result<(),CallbackFailure>{
        let _monitor=self.monitor.enter();
        if let Some(package) = package {
            self.deep_shortcut_map.entries()
                .retain(|key, _| key.user != user || key.package_name() != package);
        }
        for shortcut in shortcuts {
            let show = shortcut.is_enabled() &&
                (shortcut.is_declared_in_manifest() || shortcut.is_dynamic()) &&
                shortcut.activity().is_some();
            if show {
                let key = ComponentKey::new(shortcut.activity(), Some(shortcut.user()))?;
                let mut entries = self.deep_shortcut_map.entries();
                if let Some(count) = entries.get_mut(&key) {
                    *count = count.wrapping_add(1);
                } else {
                    entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    entries.insert(Arc::new(key), 1);
                }
            }
        }
        Ok(())
    }
    /// Original all-profile overload: acquire UserCache/profiles before each
    /// user's synchronized reconciliation, never infer pins from workspace rows.
    pub fn update_shortcut_pinned_state(&self,context:&native_application_client::InwardApplicationContext)
        ->Result<(),CallbackFailure>{
        let cache=crate::image::class_fields()?.user_cache(context)?;
        for user in cache.user_profiles()?{self.update_shortcut_pinned_state_for_user(context,user)?;}
        Ok(())
    }
    fn update_shortcut_pinned_state_for_user(&self,context:&native_application_client::InwardApplicationContext,user:i32)
        ->Result<(),CallbackFailure>{
        let _monitor=self.monitor.enter();
        // GO_DISABLE_WIDGETS is the actual selected false. This query is
        // unconditional even with no deep-shortcut rows in the workspace.
        let result=crate::shortcuts::shortcut_request::ShortcutRequest::new(context,user).query(2|4)?;
        if !result.was_success{return Ok(());}
        let mut system = ShortcutGroups::new();
        for shortcut in result.shortcuts {
            let ids = grouped_shortcuts(&mut system, shortcut.package()?)?;
            add_shortcut_id(ids, shortcut.id()?)?;
        }
        // Stream.Builder captures the SAME WorkspaceItemInfo objects first.
        // getPendingShortcuts/ensureQueueLoaded precedes the terminal collector
        // (and thus all model ShortcutKey getters and the modelMap constructor).
        let mut model_items=Vec::new();
        self.for_all_workspace_item_infos(user,|item|{model_items.push(item.clone());Ok(())})?;
        let mut pending=super::item_install_queue::ItemInstallQueue::get(context)?.get_pending_shortcuts(user)?;
        let mut model = ShortcutGroups::new();
        for item in model_items{
            let kind=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.item_type;
            if kind==crate::launcher_settings::ITEM_TYPE_DEEP_SHORTCUT{
                // Original fromItemInfo evaluates getIntent then the same row's
                // current user; neither short native loan spans its API calls.
                let intent=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).intent.clone();
                let row_user=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.user;
                let key=crate::shortcuts::shortcut_key::ShortcutKey::from_intent(intent.as_ref(),row_user)?;
                collect_shortcut_key(&mut model,&key)?;
            }
        }
        while let Some(key)=pending.next()?{collect_shortcut_key(&mut model,&key)?;}
        // The selected mismatch branch uses the same context for every package.
        // No package-specific service call occurs before that branch returns.
        for (package, model_ids) in model {
            let system_ids = system.remove(&package);
            let same = system_ids.as_ref().map_or(model_ids.is_empty(), |ids| ids == &model_ids);
            if !same {
                let application = context.rooted()?;
                let _apps = native_context_sdk::Context::from(&application).launcher_apps()?;
                let mut ids = Vec::new();
                ids.try_reserve_exact(model_ids.len())
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                ids.extend(model_ids);
                return Err(unpaired_pin("Unpaired: selected nonempty model/system pin diff LauncherApps.pinShortcuts"));
            }
        }
        if !system.is_empty() {
            let application = context.rooted()?;
            let _apps = native_context_sdk::Context::from(&application).launcher_apps()?;
            return Err(unpaired_pin("Unpaired: selected extra system pins LauncherApps.pinShortcuts(emptyList)"));
        }
        Ok(())
    }
    pub fn collect_workspace_screens(&self, qsb_on_first_screen: bool) -> Vec<i32> {
        let _monitor = self.monitor.enter();
        collect_workspace_screens(&self.state(), qsb_on_first_screen)
    }
    /// Original synchronized removeItem for the writer's same ItemInfo allocation.
    /// Retire removed objects outside the native storage borrow, inside mBgDataModel.
    pub(crate) fn remove_item(&self, item: &ItemInfoRef) -> Result<(), CallbackFailure> {
        use crate::launcher_settings::*;
        let _monitor = self.monitor.enter();
        match item.read(|item| item.item_type) {
            ITEM_TYPE_FOLDER | ITEM_TYPE_APP_PAIR => {
                let id=item.id();
                let retired = self.state().folders.remove(&id);
                drop(retired);
                let retired = {
                    let mut state = self.state();
                    state.workspace_items.iter().position(|value| value.same_object(item))
                        .map(|index| state.workspace_items.remove(index))
                };
                drop(retired);
            },
            ITEM_TYPE_DEEP_SHORTCUT | ITEM_TYPE_APPLICATION | ITEM_TYPE_SHORTCUT => {
                let retired = {
                    let mut state = self.state();
                    state.workspace_items.iter().position(|value| value.same_object(item))
                        .map(|index| state.workspace_items.remove(index))
                };
                drop(retired);
            },
            ITEM_TYPE_APPWIDGET | ITEM_TYPE_CUSTOM_APPWIDGET => {
                let retired = {
                    let mut state = self.state();
                    state.app_widgets.iter().position(|value| value.same_object(item))
                        .map(|index| state.app_widgets.remove(index))
                };
                drop(retired);
            },
            _ => {},
        }
        let id=item.id();
        let retired = self.state().items_id_map.remove(&id);
        drop(retired);
        if item.read(|item| item.item_type) == ITEM_TYPE_DEEP_SHORTCUT {
            // The original pin reconciliation follows these actual removals.
            // Its positive write supply is not fabricated by the row deletion.
            return Err(CallbackFailure::new(UnpairedRemovedShortcutPin));
        }
        Ok(())
    }
    pub fn workspace_snapshot(&self, increment_bind_id: bool, qsb_on_first_screen: bool)
        -> WorkspaceSnapshot {
        let _monitor = self.monitor.enter();
        let mut state = self.state();
        // Match BaseLauncherBinder's copy/collect/extraItems/increment order.
        let workspace_items = state.workspace_items.clone();
        let app_widgets = state.app_widgets.clone();
        let ordered_screen_ids = collect_workspace_screens(&state, qsb_on_first_screen);
        let extra_items = state.extra_items.values().cloned().collect();
        if increment_bind_id { state.last_bind_id = state.last_bind_id.wrapping_add(1); }
        WorkspaceSnapshot { workspace_items, app_widgets, ordered_screen_ids,
            extra_items, binding_id: state.last_bind_id, item_count: state.items_id_map.len() as i32 }
    }

    /// Same original placeholder, retained by both the model and the later
    /// folder row. A child encountered first does not create a separate folder.
    pub fn find_or_make_folder(&self, id: i32, process_user: i32)
        -> Result<Arc<Mutex<super::data::folder_info::FolderInfo>>, CallbackFailure> {
        let _monitor = self.monitor.enter();
        if let Some(folder) = self.state().folders.get(&id).cloned() { return Ok(folder); }
        let folder = Arc::new(Mutex::new(super::data::folder_info::FolderInfo::new(process_user)?));
        let retired = self.state().folders.insert(id, folder.clone());
        drop(retired);
        Ok(folder)
    }

    /// LoaderCursor uses addItem(newItem=false). New-install shortcut pinning
    /// is deliberately not folded into this actual restore/load caller.
    pub fn add_loaded_item(&self, item: ItemInfoRef, process_user: i32,
        logger:Option<&super::loader_memory_logger::LoaderMemoryLogger>)
        -> Result<(), CallbackFailure> {
        use crate::launcher_settings::*;
        let _monitor = self.monitor.enter();
        if let Some(logger)=logger{
            let mut text="Adding item to ID map: ".to_utf16_vec();
            text.extend(item.diagnostic_text()?);
            logger.add_log(3,&"BgDataModel".to_utf16_vec(),&text)?;
        }
        let (id, kind, container) = item.read(|item| (item.id, item.item_type, item.container));
        let retired = self.state().items_id_map.insert(id, item.clone());
        drop(retired);
        match kind {
            ITEM_TYPE_FOLDER | ITEM_TYPE_APP_PAIR => {
                let ItemInfoRef::Folder(folder) = &item else {
                    return Err(invalid_item_subtype("FolderInfo"));
                };
                let retired = self.state().folders.insert(id, folder.clone());
                drop(retired);
                self.state().workspace_items.push(item);
            }
            ITEM_TYPE_DEEP_SHORTCUT | ITEM_TYPE_APPLICATION | ITEM_TYPE_SHORTCUT => {
                if container == CONTAINER_DESKTOP || container == CONTAINER_HOTSEAT {
                    self.state().workspace_items.push(item);
                } else {
                    // Original evaluation finds/makes the folder BEFORE the
                    // WorkspaceItemInfo cast. A cast failure keeps both prior puts.
                    let folder = self.find_or_make_folder(container, process_user)?;
                    let ItemInfoRef::Workspace(workspace) = item else {
                        return Err(invalid_item_subtype("WorkspaceItemInfo"));
                    };
                    super::data::folder_info::FolderInfo::add(&folder, workspace, false)?;
                }
            }
            ITEM_TYPE_APPWIDGET | ITEM_TYPE_CUSTOM_APPWIDGET => {
                if !matches!(&item, ItemInfoRef::Widget(_)) {
                    return Err(invalid_item_subtype("LauncherAppWidgetInfo"));
                }
                self.state().app_widgets.push(item);
            }
            _ => {}
        }
        Ok(())
    }
}
type ShortcutIds = HashSet<Vec<u16>>;
type ShortcutGroups = HashMap<Vec<u16>, ShortcutIds>;

fn grouped_shortcuts(map: &mut ShortcutGroups, package: Vec<u16>)
    -> Result<&mut ShortcutIds, CallbackFailure> {
    if !map.contains_key(&package) {
        map.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    }
    Ok(map.entry(package).or_default())
}

fn add_shortcut_id(ids: &mut ShortcutIds, id: Vec<u16>) -> Result<(), CallbackFailure> {
    if !ids.contains(&id) {
        ids.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        ids.insert(id);
    }
    Ok(())
}

fn collect_shortcut_key(map: &mut ShortcutGroups, key: &crate::shortcuts::shortcut_key::ShortcutKey)
    -> Result<(), CallbackFailure> {
    let ids = grouped_shortcuts(map, key.0.component_name.package_name()?)?;
    add_shortcut_id(ids, key.0.component_name.class_name()?)
}
fn unpaired_pin(text:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,text))}
fn invalid_item_subtype(expected: &str) -> CallbackFailure {
    // The real Loader constructs matching subtypes. A corrupt internal enum /
    // mutable itemType combination is not turned into a fabricated ART message.
    CallbackFailure::new(UnpairedItemSubtype(expected.to_owned()))
}
#[derive(Debug)]
struct UnpairedItemSubtype(String);
impl std::fmt::Display for UnpairedItemSubtype {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Unpaired: original ItemInfo cast to {}", self.0)
    }
}
impl std::error::Error for UnpairedItemSubtype {}
#[derive(Debug)]
struct UnpairedRemovedShortcutPin;
impl std::fmt::Display for UnpairedRemovedShortcutPin {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Unpaired: BgDataModel.removeItem deep shortcut pin reconciliation")
    }
}
impl std::error::Error for UnpairedRemovedShortcutPin {}
fn collect_workspace_screens(state: &State, qsb_on_first_screen: bool) -> Vec<i32> {
    let mut screens = IntSet::new();
    for item in state.items_id_map.values() {
        item.read(|item| {
            if item.container == crate::launcher_settings::CONTAINER_DESKTOP {
                screens.add(item.screen_id);
            }
        });
    }
    if qsb_on_first_screen || screens.is_empty() { screens.add(0); }
    screens.values().to_vec()
}

/// Original BgDataModel.Callbacks. MODEL may call only the synchronous page
/// projection/StringCache method at their original sites. UI operations execute
/// on the original MAIN executor with this actual Activity source retained.
/// Implementations use resident Activity data, never Rc transported onto MODEL.
pub trait Callbacks: Send + Sync {
    /// Strong root of the callback's Activity for an independent task.
    fn activity_source(&self) -> Result<native_application_abi::SharedReference, CallbackFailure>;
    fn get_pages_to_bind_synchronously(&self, _ordered_screen_ids: &[i32])
        -> Result<Option<IntSet>, CallbackFailure> { Ok(Some(IntSet::new())) }
    fn clear_pending_binds(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn start_binding(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn bind_screens(&self, _ordered_screen_ids: &[i32]) -> Result<(), CallbackFailure> { Ok(()) }
    fn bind_items(&self, _items: &[ItemInfoRef], _force_animate_icons: bool)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn finish_binding_items(&self, _pages_bound_first: &IntSet) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_initial_bind_complete(&self, _bound_pages: IntSet, pending_tasks: Rc<RunnableList>,
        _workspace_item_count: i32, _is_bind_sync: bool) -> Result<(), CallbackFailure> {
        pending_tasks.execute_all_and_destroy()
    }
    fn bind_extra_container_items(&self, _item: &FixedContainerItems) -> Result<(), CallbackFailure> { Ok(()) }
    fn bind_all_applications(&self, _apps: &AppInfoArray, _flags: i32,
        _package_user_key_to_uid: &PackageUserToUidMap) -> Result<(), CallbackFailure> { Ok(()) }
    fn bind_string_cache(&self, _cache: StringCache) -> Result<(), CallbackFailure> { Ok(()) }
    fn bind_workspace_components_removed(&self, _matcher: &crate::util::item_info_matcher::ItemInfoMatcher)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn bind_workspace_items_changed(&self, _items:&[ItemInfoRef])->Result<(),CallbackFailure>{Ok(())}
    fn bind_all_widgets(&self, _widgets:&super::widgets_model::WidgetsList)
        ->Result<(),CallbackFailure>{Ok(())}
    fn bind_deep_shortcut_map(&self, _shortcuts:&DeepShortcutMap)
        ->Result<(),CallbackFailure>{Ok(())}
}
