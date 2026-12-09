// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original switching-list reset and retained label/subtype objects, guarded by ImfLock.
use crate::input_method::{locale_matching, resource_failure, settings::InputMethodSettings};
#[cfg(target_os = "android")]
use native_framework::{native_context_impl, native_handler_runtime, native_input_method_info,
    native_input_method_subtype, native_input_method_subtype_handle};
use native_context_impl::{NativeApplicationContext, NativeContextPackageManager};
use native_handler_runtime::CallbackFailure;
use native_input_method_info::InputMethodInfo;
use native_framework::native_input_method_info_context::InputMethodInfoContextMethods;
use native_input_method_subtype::InputMethodSubtype;
use native_framework::native_input_method_subtype_context::InputMethodSubtypeDisplayName;
use native_input_method_subtype_handle::InputMethodSubtypeHandle;
use std::{cmp::Ordering, sync::{Arc, Mutex}};

/// Original list item retains the actual Info and CharSequence objects. Its equality for
/// rotation reuse is Info.getId/subtype index, not current labels or pointer identity.
pub struct ImeSubtypeListItem {
    /// Original nullable label of the retained IME.
    pub ime_name: Option<Arc<Vec<u16>>>,
    /// Original nullable display name of the retained subtype.
    pub subtype_name: Option<Arc<Vec<u16>>>,
    /// Same Info instance used to build the switching list.
    pub info: Arc<InputMethodInfo>,
    /// Original subtype index, including the no-subtype sentinel.
    pub subtype_id: i32,
    /// Whether the subtype's legacy locale equals the captured system locale.
    pub is_system_locale: bool,
    /// Whether its legacy language matches the captured system language.
    pub is_system_language: bool,
}
impl PartialEq for ImeSubtypeListItem {
    fn eq(&self, other: &Self) -> bool { self.info == other.info && self.subtype_id == other.subtype_id }
}
impl Eq for ImeSubtypeListItem {}
fn language(value: &[u16]) -> &[u16] {
    &value[..value.iter().position(|unit| *unit == 95).unwrap_or(value.len())]
}
fn nullable_text(left: Option<&Arc<Vec<u16>>>, right: Option<&Arc<Vec<u16>>>) -> Ordering {
    let left = left.filter(|text| !text.is_empty());
    let right = right.filter(|text| !text.is_empty());
    match (left, right) {
        (None, None) => Ordering::Equal, (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less, (Some(left), Some(right)) => left.cmp(right),
    }
}
impl ImeSubtypeListItem {
    fn new(ime_name: Option<Arc<Vec<u16>>>, subtype_name: Option<Arc<Vec<u16>>>,
        info: Arc<InputMethodInfo>, subtype_id: i32, subtype_locale: Option<&[u16]>, system_locale: &[u16]) -> Arc<Self> {
        let (is_system_locale, is_system_language) = match subtype_locale.filter(|locale| !locale.is_empty()) {
            None => (false, false), Some(locale) if locale == system_locale => (true, true),
            Some(locale) => (false, language(system_locale).len() >= 2
                && language(locale) == language(system_locale)),
        };
        Arc::new(Self { ime_name, subtype_name, info, subtype_id, is_system_locale, is_system_language })
    }
    fn compare(&self, other: &Self) -> Ordering {
        nullable_text(self.ime_name.as_ref(), other.ime_name.as_ref())
            .then_with(|| other.is_system_locale.cmp(&self.is_system_locale))
            .then_with(|| other.is_system_language.cmp(&self.is_system_language))
            .then_with(|| nullable_text(self.subtype_name.as_ref(), other.subtype_name.as_ref()))
            .then_with(|| self.info.id().encode_utf16().cmp(other.info.id().encode_utf16()))
    }
}

struct InputMethodAndSubtypeList {
    context: NativeApplicationContext, pm: Option<NativeContextPackageManager>,
    system_locale: Vec<u16>, settings: Arc<InputMethodSettings>,
}
impl InputMethodAndSubtypeList {
    fn new(context: &NativeApplicationContext, settings: Arc<InputMethodSettings>) -> Result<Self, CallbackFailure> {
        let pm = context.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let resources = context.context_resources().map_err(resource_failure)?;
        let resources = resources.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        let configuration = locale_matching::configuration(resources)?;
        let system_locale = match configuration.locales.first_locale() {
            None => Vec::new(), Some(locale) => locale.locale_string()
                .map_err(crate::input_method::boundary_string)?,
        };
        Ok(Self { context: context.clone(), pm, system_locale, settings })
    }
    fn sorted(&self, mut include_auxiliary: bool, screen_locked: bool, for_menu: bool)
        -> Result<Vec<Arc<ImeSubtypeListItem>>, CallbackFailure> {
        let imes = self.settings.enabled_input_method_list()?;
        if imes.is_empty() { return Ok(Vec::new()); }
        if screen_locked && include_auxiliary { include_auxiliary = false; }
        let mut result = Vec::new();
        for info in imes {
            if for_menu && !info.values().show_in_picker { continue; }
            let enabled = self.settings.enabled_subtypes(&info, true)?;
            let mut hashes = Vec::new();
            for subtype in enabled {
                if !hashes.contains(&subtype.hash_code()) { hashes.push(subtype.hash_code()); }
            }
            let pm = self.pm.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
            let label = info.load_label(pm)?;
            if hashes.is_empty() {
                result.push(ImeSubtypeListItem::new(label, None, info, -1, None, &self.system_locale));
            } else {
                for (index, subtype) in info.subtypes().enumerate() {
                    let subtype = subtype?;
                    if hashes.contains(&subtype.hash_code()) && (include_auxiliary || !subtype.is_auxiliary()) {
                        let subtype_label = if subtype.values().overrides_implicitly_enabled { None }
                            else { Some(subtype.display_name(&self.context, info.package_name(),
                                &info.service().applicationResources)?) };
                        result.push(ImeSubtypeListItem::new(label.clone(), subtype_label,
                            info.clone(), index as i32, Some(subtype.locale()), &self.system_locale));
                        if let Some(index) = hashes.iter().position(|hash| *hash == subtype.hash_code()) { hashes.remove(index); }
                    }
                }
            }
        }
        // Collections.sort is stable, including equal names/flags and duplicate hash values.
        result.sort_by(|left, right| left.compare(right));
        Ok(result)
    }
}

struct DynamicRotation { items: Vec<Arc<ImeSubtypeListItem>>, usage: Vec<usize> }
struct Controller { aware: Arc<Mutex<DynamicRotation>>, unaware: Arc<Vec<Arc<ImeSubtypeListItem>>> }
impl Controller {
    fn create(previous: Option<&Self>, sorted: Vec<Arc<ImeSubtypeListItem>>) -> Self {
        let aware: Vec<_> = sorted.iter().filter(|item| item.info.values().supports_switching).cloned().collect();
        let unaware: Vec<_> = sorted.iter().filter(|item| !item.info.values().supports_switching).cloned().collect();
        let aware = previous.and_then(|previous| {
            let old = previous.aware.lock().unwrap_or_else(|error| error.into_inner());
            (old.items == aware).then(|| previous.aware.clone())
        }).unwrap_or_else(|| Arc::new(Mutex::new(DynamicRotation {
            usage: (0..aware.len()).collect(), items: aware,
        })));
        let unaware = previous.filter(|previous| previous.unaware.as_ref() == &unaware)
            .map(|previous| previous.unaware.clone()).unwrap_or_else(|| Arc::new(unaware));
        Self { aware, unaware }
    }
}

/// One original switching controller. All mutation/use stays under its IMMS ImfLock.
pub struct SwitchingController {
    settings: Arc<InputMethodSettings>, list: Mutex<Arc<InputMethodAndSubtypeList>>,
    controller: Mutex<Option<Arc<Controller>>>,
}
impl SwitchingController {
    /// Original list construction followed by the first rotation-controller initialization.
    pub fn new(settings: Arc<InputMethodSettings>, context: &NativeApplicationContext) -> Result<Self, CallbackFailure> {
        let list = Arc::new(InputMethodAndSubtypeList::new(context, settings.clone())?);
        let value = Self { settings, list: Mutex::new(list.clone()), controller: Mutex::new(None) };
        let sorted = list.sorted(false, false, false)?;
        *value.controller.lock().unwrap_or_else(|error| error.into_inner()) =
            Some(Arc::new(Controller::create(None, sorted)));
        Ok(value)
    }
    /// Original mSubtypeList commits first; a failed label/sort does not overwrite mController.
    /// No Native field guard spans the original provider/Resources/label calls.
    pub fn reset(&self, context: &NativeApplicationContext) -> Result<(), CallbackFailure> {
        let list = Arc::new(InputMethodAndSubtypeList::new(context, self.settings.clone())?);
        let old = std::mem::replace(&mut *self.list.lock().unwrap_or_else(|error| error.into_inner()),
            list.clone());
        drop(old);
        let sorted = list.sorted(false, false, false)?;
        let previous = self.controller.lock().unwrap_or_else(|error| error.into_inner()).clone();
        let next = Arc::new(Controller::create(previous.as_deref(), sorted));
        let old = self.controller.lock().unwrap_or_else(|error| error.into_inner()).replace(next);
        drop(old);
        Ok(())
    }
    /// Original dynamic rotation's usage history is retained by reset when items are equal.
    pub fn on_user_action(&self, info: Option<&InputMethodInfo>, subtype: Option<&InputMethodSubtype>)
        -> Result<(), CallbackFailure> {
        let Some(info) = info.filter(|info| info.values().supports_switching) else { return Ok(()); };
        let controller = self.controller.lock().unwrap_or_else(|error| error.into_inner()).clone();
        let Some(controller) = controller else { return Ok(()); };
        let id = match subtype { None => -1, Some(subtype) => info.subtype_index_for_hash(subtype.hash_code())? };
        let mut rotation = controller.aware.lock().unwrap_or_else(|error| error.into_inner());
        let rank = rotation.usage.iter().position(|index| rotation.items[*index].info.as_ref() == info
            && rotation.items[*index].subtype_id == id);
        if let Some(rank) = rank.filter(|rank| *rank > 0) {
            let index = rotation.usage.remove(rank); rotation.usage.insert(0, index);
        }
        Ok(())
    }
}

/// Original hardware-shortcut state; clear precedes every provider/list getter during reset.
#[derive(Default)]
pub struct HardwareKeyboardShortcutController { handles: Mutex<Vec<Arc<InputMethodSubtypeHandle>>> }
impl HardwareKeyboardShortcutController {
    /// Original reset: clear old handles before reading enabled IMEs and their same subtypes.
    pub fn reset(&self, settings: &InputMethodSettings) -> Result<(), CallbackFailure> {
        let old = std::mem::take(&mut *self.handles.lock().unwrap_or_else(|error| error.into_inner()));
        drop(old);
        for info in settings.enabled_input_method_list()? {
            if !info.values().show_in_picker { continue; }
            let subtypes = settings.enabled_subtypes(&info, true)?;
            if subtypes.is_empty() {
                self.handles.lock().unwrap_or_else(|error| error.into_inner())
                    .push(InputMethodSubtypeHandle::of(info.id(), None));
            }
            else {
                for subtype in subtypes {
                    if subtype.is_suitable_for_physical_keyboard_layout_mapping() {
                        self.handles.lock().unwrap_or_else(|error| error.into_inner())
                            .push(InputMethodSubtypeHandle::of(info.id(), Some(subtype.hash_code())));
                    }
                }
            }
        }
        Ok(())
    }
}
