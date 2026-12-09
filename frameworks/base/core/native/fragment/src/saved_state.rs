// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original FragmentManagerState and nested FragmentState parcel bodies.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::{loader_boundary, object::Fragment, FragmentManager, FragmentNonConfiguration};
use binder::{binder_impl::BorrowedParcel, Status, StatusCode};
use native_binder_death::{failure::status_to_callback_failure, proxy};
use crate::native_bundle_object::{BundleReference, Parcelable};
use native_bundle_object_abi::{ParcelResult, ParcelableOps, ParcelableReference, Text};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, PoisonError}};

const CLASS: &str = "android.app.FragmentManagerState";
pub(super) const STATE_KEY: &str = "android:fragments";
pub(super) const VIEW_STATE_KEY: &str = "android:view_state";
type Result<T> = std::result::Result<T, CallbackFailure>;

struct FragmentState {
    class: Vec<u16>,
    index: i32,
    from_layout: bool,
    fragment_id: i32,
    container_id: i32,
    tag: Option<Arc<Vec<u16>>>,
    retained: bool,
    detached: bool,
    arguments: Option<BundleReference>,
    hidden: bool,
    saved: Option<BundleReference>,
}

struct FragmentManagerState {
    active: Option<Vec<Option<FragmentState>>>,
    added: Option<Vec<i32>>,
    primary_nav: i32,
    next_index: i32,
}

fn parcel_failure(status: StatusCode) -> CallbackFailure {
    status_to_callback_failure(Status::from(status))
}

fn read_i32(source: &BorrowedParcel<'_>) -> Result<i32> {
    source.read().map_err(parcel_failure)
}

fn write_i32(target: &mut BorrowedParcel<'_>, value: i32) -> Result<()> {
    target.write(&value).map_err(parcel_failure)
}

fn read_count(source: &BorrowedParcel<'_>) -> Result<Option<usize>> {
    let count = read_i32(source)?;
    if count < 0 { return Ok(None); }
    if count > source.get_data_size().saturating_sub(source.get_data_position()) / 4 {
        return Err(parcel_failure(StatusCode::NOT_ENOUGH_DATA));
    }
    Ok(Some(count as usize))
}

fn read_bundle(source: &BorrowedParcel<'_>) -> Result<Option<BundleReference>> {
    Ok(crate::native_bundle::Bundle::read_nullable(source).map_err(parcel_failure)?
        .map(BundleReference::from_parcelled))
}

fn write_bundle(target: &mut BorrowedParcel<'_>, value: Option<&BundleReference>) -> Result<()> {
    if let Some(value) = value { value.write_to_parcel(target, 0) }
    else { write_i32(target, -1) }
}

impl FragmentState {
    fn read(source: &BorrowedParcel<'_>) -> Result<Self> {
        Ok(Self {
            class: proxy::read_string16_original(source)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            index: read_i32(source)?,
            from_layout: read_i32(source)? != 0,
            fragment_id: read_i32(source)?,
            container_id: read_i32(source)?,
            tag: proxy::read_string16_original(source)?.map(Arc::new),
            retained: read_i32(source)? != 0,
            detached: read_i32(source)? != 0,
            arguments: read_bundle(source)?,
            hidden: read_i32(source)? != 0,
            saved: read_bundle(source)?,
        })
    }

    fn write(&self, target: &mut BorrowedParcel<'_>) -> Result<()> {
        proxy::write_string16(target, Some(&self.class)).map_err(status_to_callback_failure)?;
        write_i32(target, self.index)?;
        write_i32(target, i32::from(self.from_layout))?;
        write_i32(target, self.fragment_id)?;
        write_i32(target, self.container_id)?;
        proxy::write_string16(target, self.tag.as_ref().map(|tag| tag.as_slice()))
            .map_err(status_to_callback_failure)?;
        write_i32(target, i32::from(self.retained))?;
        write_i32(target, i32::from(self.detached))?;
        write_bundle(target, self.arguments.as_ref())?;
        write_i32(target, i32::from(self.hidden))?;
        write_bundle(target, self.saved.as_ref())
    }

    fn capture(fragment: &Arc<Fragment>) -> Result<Self> {
        let (mut saved, save_now) = {
            let fields = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner);
            if fields.index < 0 {
                return Err(invalid_fragment("active fragment has cleared index"));
            }
            let saved = fields.saved.as_ref().map(|saved| unsafe {
                BundleReference::from_owner_reference(saved.as_owner_reference())
            });
            (Self { class: fragment.declared_class().to_vec(), index: fields.index,
                from_layout: fields.from_layout, fragment_id: fields.fragment_id,
                container_id: fields.container_id, tag: fields.tag.clone(), retained: fields.retain_instance,
                detached: fields.detached, arguments: None, hidden: fields.hidden, saved },
                fields.state > 0 && fields.saved.is_none())
        };
        if save_now { saved.saved = fragment.save_fragment_basic_state()?; }
        Ok(saved)
    }
}

impl FragmentManagerState {
    fn read(source: &BorrowedParcel<'_>) -> Result<Self> {
        let active = read_count(source)?.map(|count| {
            (0..count).map(|_| {
                if read_i32(source)? == 0 { Ok(None) } else { FragmentState::read(source).map(Some) }
            }).collect::<Result<Vec<_>>>()
        }).transpose()?;
        let added = read_count(source)?.map(|count| (0..count).map(|_| read_i32(source))
            .collect::<Result<Vec<_>>>()).transpose()?;
        if read_count(source)?.unwrap_or(0) != 0 {
            return Err(loader_boundary("FragmentManagerState BackStackState array"));
        }
        Ok(Self { active, added, primary_nav: read_i32(source)?, next_index: read_i32(source)? })
    }

    fn write(&self, target: &mut BorrowedParcel<'_>) -> Result<()> {
        write_i32(target, self.active.as_ref().map_or(-1, |active| active.len() as i32))?;
        if let Some(active) = &self.active {
            for state in active {
                write_i32(target, i32::from(state.is_some()))?;
                if let Some(state) = state { state.write(target)?; }
            }
        }
        write_i32(target, self.added.as_ref().map_or(-1, |added| added.len() as i32))?;
        if let Some(added) = &self.added {
            for index in added { write_i32(target, *index)?; }
        }
        write_i32(target, -1)?;
        write_i32(target, self.primary_nav)?;
        write_i32(target, self.next_index)
    }

    fn into_parcelable(self) -> Parcelable {
        unsafe { Parcelable::from_owned(ParcelableReference {
            object: Arc::into_raw(Arc::new(self)).cast(), operations: &OPERATIONS,
        }) }
    }
}

fn invalid_fragment(message: &str) -> CallbackFailure {
    let units: Vec<u16> = message.encode_utf16().collect();
    native_throwable_sdk::illegal_state_message(Some(&units))
}

// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn retain(value: *const c_void) -> *const c_void {
    Arc::increment_strong_count(value.cast::<FragmentManagerState>());
    value
}
// API: M:android.os.Parcelable.Creator#createFromParcel(android.os.Parcel)
unsafe extern "C" fn release(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<FragmentManagerState>()));
}
// API: M:java.lang.Object#getClass()
unsafe extern "C" fn class_name(_: *const c_void) -> Text {
    Text { data: CLASS.as_ptr(), length: CLASS.len() }
}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn describe_contents(_: *const c_void) -> i32 { 0 }
// API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn write(value: *const c_void, target: *mut c_void, _: i32) -> ParcelResult {
    let result = (|| {
        let mut target = BorrowedParcel::from_raw(target.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        (*value.cast::<FragmentManagerState>()).write(&mut target)
    })();
    match result {
        Ok(()) => ParcelResult::success(),
        Err(error) => ParcelResult { status: 0, failure: error.into_owned_handle() },
    }
}
static OPERATIONS: ParcelableOps = ParcelableOps { clone_reference: retain, release,
    class_name, write, describe_contents };

fn create_parcelable(class: &[u16], source: &BorrowedParcel<'_>) -> Result<Parcelable> {
    if !class.iter().copied().eq(CLASS.encode_utf16()) {
        return Err(loader_boundary("FragmentManagerState concrete Parcelable declaration"));
    }
    Ok(FragmentManagerState::read(source)?.into_parcelable())
}

fn parcelable_text(_: &Parcelable) -> Result<Arc<Vec<u16>>> {
    // This reads only on the shared Bundle's original malformed-length WTF path.
    Err(loader_boundary("FragmentManagerState inherited Object.toString for malformed Parcelable"))
}

impl FragmentManager {
    fn save_non_configuration(&self) -> Result<Option<Arc<FragmentNonConfiguration>>> {
        let active = self.state.lock().unwrap_or_else(PoisonError::into_inner).active.clone();
        let count = active.as_ref().map_or(0, |active| active.size());
        let mut retained = Vec::new();
        let mut children = Vec::new();
        for index in 0..count {
            let child_state = if let Some(fragment) = self.fragment_at(true, index as i32)? {
                let (retain, child, saved_child) = {
                    let fields = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner);
                    (fields.retain_instance, fields.child_manager.clone(), fields.child_non_config.clone())
                };
                if retain {
                    retained.push(fragment);
                }
                match child {
                    Some(child) => child.save_non_configuration()?,
                    None => saved_child,
                }
            } else {
                None
            };
            if children.is_empty() && child_state.is_some() {
                children.resize(index, None);
            }
            if !children.is_empty() || child_state.is_some() {
                children.push(child_state);
            }
        }
        let saved = (!retained.is_empty() || !children.is_empty())
            .then(|| Arc::new(FragmentNonConfiguration { retained, children }));
        let previous = {
            let mut fields = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut fields.saved_non_configuration, saved.clone())
        };
        drop(previous);
        Ok(saved)
    }

    pub(super) fn save_all_state(&self) -> Result<Option<Parcelable>> {
        {
            let fields = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if fields.postponed_transactions.as_ref().is_some_and(|entries| !entries.is_empty()) {
                return Err(loader_boundary("FragmentManager.forcePostponedTransactions.completeTransaction"));
            }
        }
        // The currently reached Fragment animation state has no animating-away Animator producer.
        self.exec_pending_actions()?;
        let (active, added, primary_nav, next_index, old_non_config) = {
            let mut fields = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            fields.state_saved = true;
            if fields.back_stack.as_ref().is_some_and(|entries| !entries.is_empty()) {
                return Err(loader_boundary("FragmentManager BackStackState serialization"));
            }
            (fields.active.clone(), fields.added.clone(), fields.primary_navigation.clone(),
                fields.next_fragment_index, fields.saved_non_configuration.take())
        };
        drop(old_non_config);
        let Some(active) = active else { return Ok(None); };
        let mut states = Vec::with_capacity(active.size());
        for index in 0..active.size() {
            states.push(self.fragment_at(true, index as i32)?.as_ref().map(FragmentState::capture).transpose()?);
        }
        if states.iter().all(Option::is_none) { return Ok(None); }
        let mut indices = Vec::with_capacity(added.size() as usize);
        for index in 0..added.size() {
            let entry = added.get(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let fragment = unsafe { super::sdk_owner::inward_acquire(entry.as_reference())? };
            let index = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner).index;
            if index < 0 { return Err(invalid_fragment("added fragment has cleared index")); }
            indices.push(index);
        }
        let primary_nav = if let Some(primary_nav) = primary_nav {
            let fragment = unsafe { super::sdk_owner::inward_acquire(primary_nav.as_reference())? };
            let index = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner).index;
            index
        } else { -1 };
        self.save_non_configuration()?;
        Ok(Some(FragmentManagerState { active: Some(states), added: (!indices.is_empty()).then_some(indices),
            primary_nav, next_index }.into_parcelable()))
    }

    pub(super) fn restore_all_state(&self, bundle: &BundleReference,
        non_config: Option<&FragmentNonConfiguration>)
        -> Result<()> {
        let restored = Self::read_saved_state(bundle)?;
        let Some(restored) = restored.as_ref() else { return Ok(()); };
        self.restore_saved_parcelable(restored, non_config)
    }

    pub(super) fn read_saved_state(bundle: &BundleReference) -> Result<Option<Parcelable>> {
        #[cfg(target_os = "android")]
        return bundle.get_parcelable_with_creator(STATE_KEY, create_parcelable, parcelable_text);
        #[cfg(not(target_os = "android"))]
        return bundle.get_parcelable(STATE_KEY);
    }

    pub(super) fn restore_saved_parcelable(&self, restored: &Parcelable,
        non_config: Option<&FragmentNonConfiguration>) -> Result<()> {
        let reference = restored.as_borrowed();
        if !std::ptr::eq(reference.operations, &OPERATIONS) {
            return Err(loader_boundary("FragmentManagerState original owner cast"));
        }
        let restored = unsafe { &*reference.object.cast::<FragmentManagerState>() };
        let Some(active) = restored.active.as_ref() else { return Ok(()); };
        self.restore_active_fragments(active, restored.added.as_deref(), restored.primary_nav,
            restored.next_index, non_config)
    }

    fn restore_active_fragments(&self, records: &[Option<FragmentState>], added: Option<&[i32]>,
        primary_nav: i32, next_index: i32, non_config: Option<&FragmentNonConfiguration>) -> Result<()> {
        let host = self.host()?;
        let context = host.context()?;
        let active = Arc::new(crate::native_sparse_array::ResidentSparseArray::new());
        let mut retained = std::collections::BTreeMap::new();
        if let Some(non_config) = non_config {
            for fragment in &non_config.retained {
                let index = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner).index;
                if !records.iter().flatten().any(|record| record.index == index) {
                    return Err(invalid_fragment(&format!("Could not find active fragment with index {index}")));
                }
                retained.insert(index, fragment);
            }
        }
        for (position, record) in records.iter().enumerate() {
            let Some(record) = record else { continue; };
            let child_non_config = non_config.and_then(|saved| saved.children.get(position))
                .and_then(Clone::clone);
            let fragment = if let Some(fragment) = retained.remove(&record.index) {
                let mut fields = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner);
                fields.in_layout = false;
                fields.added = false;
                drop(fields);
                fragment.clone()
            } else {
                if record.arguments.is_some() {
                    return Err(loader_boundary("FragmentState declaring arguments"));
                }
                let fragment = unsafe { host.instantiate_fragment(&record.class, &context)? };
                self.assign_fragment_index(&fragment, record.index);
                fragment
            };
            {
                let mut fields = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner);
                fields.from_layout = record.from_layout;
                fields.restored = true;
                fields.fragment_id = record.fragment_id;
                fields.container_id = record.container_id;
                fields.tag = record.tag.clone();
                fields.detached = record.detached;
                fields.hidden = record.hidden;
                fields.retain_instance = record.retained;
                fields.child_non_config = child_non_config;
                fields.host = Some(Arc::downgrade(&host));
                fields.manager = Some(self.same.clone());
                fields.saved = record.saved.as_ref().map(|saved| unsafe {
                    let raw = saved.as_owner_reference();
                    native_bundle_object_client::Bundle::from_borrowed(raw)
                });
            }
            // The original Fragment owner supplies the resident object/reference pair.
            unsafe { active.put(record.index, &super::sdk_owner::inward_reference(fragment))?; }
        }
        let added_views = native_core_oj::native_array_list::ArrayList::new();
        if let Some(added) = added {
            for index in added {
                let value = active.get(*index).ok_or_else(|| invalid_fragment(
                    &format!("No instantiated fragment for index #{index}")))?;
                let fragment = unsafe { super::sdk_owner::inward_acquire(value.as_reference())? };
                {
                    let mut fields = fragment.fields.lock().unwrap_or_else(PoisonError::into_inner);
                    if fields.added { return Err(invalid_fragment("Already added!")); }
                    fields.added = true;
                }
                let object = super::sdk_owner::inward_reference(fragment);
                let element = unsafe { native_core_oj::native_array_list::Element::new(object) };
                added_views.add(Some(element))?;
            }
        }
        let primary_nav = if primary_nav >= 0 { active.get(primary_nav).map(|value| unsafe {
            // Active keeps the original resident Fragment descriptor.
            native_application_abi::SharedReference::from_owned(value.as_reference().clone())
        }) }
            else { None };
        let retired = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.next_fragment_index = next_index;
            (state.active.replace(active), std::mem::replace(&mut state.added, added_views),
                std::mem::replace(&mut state.primary_navigation, primary_nav))
        };
        drop(retired);
        Ok(())
    }
}
