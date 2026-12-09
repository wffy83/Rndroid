// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ArrayAdapter.java
//   Copyright (C) 2006 The Android Open Source Project

//! android.widget.ArrayAdapter and its ArrayFilter on the same source list.

use super::{
    filter::{object_string, Filter, FilterOverrides, FilterResults, Filterable},
    section_indexer::SectionIndexer,
    Adapter, AdapterItem, AutofillOptions, BaseAdapterState, ListAdapter, Result, SpinnerAdapter,
};
use crate::{
    native_context_theme_wrapper::InflationThemeContext,
    native_core_oj::{
        native_array_list::List,
        native_arrays::{sort_locked, sort_snapshot},
        native_core_libart::native_string_case_sdk_owner::lowercase_default,
        native_java_lang_string,
    },
    native_database_observable::DataSetObserver,
    native_growing_array_utils::ObjectArray,
    native_layout_inflater::{LayoutInflater, LayoutInflaterReference},
    native_spannable::{PlainText, SpanObject, SpannableString, SpannedString, Text, TextRef},
    native_system_resources,
    native_view::{
        object_owner::check_ui_owner, ConstructorResources, ViewContext, ViewGroup, ViewReference,
    },
};
use native_monitor_client::Monitor;
use native_object_sdk::ComparableOperand;
use native_system_resources_client::Theme;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Item = Option<Arc<AdapterItem>>;
type Items = List<AdapterItem>;
type CompareItems<'a> = dyn FnMut(&Item, &Item) -> Result<i32> + 'a;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Original ArrayAdapter constructors take a mutable list or a fixed-size
/// Arrays.asList. The latter retains the same caller array, including nulls.
#[derive(Clone)]
pub(super) enum Source {
    List(Arc<Items>),
    Fixed(ObjectArray<AdapterItem>),
}

impl Source {
    pub(super) fn from_items(items: Vec<Item>, fixed: bool) -> Self {
        if fixed {
            Self::Fixed(Arc::new(Mutex::new(items.into_boxed_slice())))
        } else {
            Self::List(Arc::new(Items::from_collection_array(items)))
        }
    }

    pub(super) fn count(&self) -> i32 {
        match self {
            Self::List(list) => list.size(),
            Self::Fixed(array) => lock(array).len() as i32,
        }
    }

    pub(super) fn item(&self, index: i32) -> Result<Item> {
        match self {
            Self::List(list) => list.get(index),
            Self::Fixed(array) => {
                let array = lock(array);
                array.get(index as usize).cloned().ok_or_else(|| array_index_out_of_bounds(array.len(), index))
            }
        }
    }

    pub(super) fn replace(&self, index: i32, item: Item) -> Result<Item> {
        match self {
            Self::List(list) => list.set(index, item),
            Self::Fixed(array) => {
                let mut array = lock(array);
                let length = array.len();
                let slot = array.get_mut(index as usize).ok_or_else(|| array_index_out_of_bounds(length, index))?;
                Ok(std::mem::replace(slot, item))
            }
        }
    }

    pub(super) fn insert(&self, position: i32, item: Item) -> Result<()> {
        match self {
            Self::List(list) => list.add_at(position, item),
            Self::Fixed(_) => Err(native_throwable_sdk::unsupported_operation_message(None)),
        }
    }

    pub(super) fn remove_at(&self, position: i32) -> Result<Item> {
        match self {
            Self::List(list) => list.remove(position),
            Self::Fixed(_) => Err(native_throwable_sdk::unsupported_operation_message(None)),
        }
    }

    fn array_copy(&self) -> Result<Vec<Item>> {
        match self {
            Self::List(list) => list.to_array(),
            Self::Fixed(array) => copy_items(&lock(array)),
        }
    }

    fn position(&self, item: Option<&AdapterItem>) -> Result<i32> {
        if let Self::List(list) = self {
            return list.index_of(&mut |candidate| equal_items(item, candidate.map(Arc::as_ref)));
        }
        for index in 0..self.count() {
            let candidate = self.item(index)?;
            if equal_items(item, candidate.as_deref())? {
                return Ok(index);
            }
        }
        Ok(-1)
    }
}

pub(super) fn array_index_out_of_bounds(length: usize, index: i32) -> native_handler_runtime::CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").encode_utf16().collect::<Vec<_>>(),
    ))
}

struct Values {
    /// Same source list / shared with its caller / replaced by publishResults.
    current: Option<Source>,
    /// Filter's original unfiltered list / owned / initialized on first filter until retirement.
    original: Option<Arc<Items>>,
    from_resources: bool,
    notify_on_change: bool,
}

/// Shared state of the same ArrayAdapter. ArrayFilter holds this exact data
/// and observable while a result is pending; there is no back-edge to mFilter.
struct Data {
    values: Mutex<Values>,
    monitor: Monitor,
    base: BaseAdapterState,
}

impl Data {
    fn changed(&self) -> Result<()> {
        self.base.data_set.notify_changed()?;
        lock(&self.values).notify_on_change = true;
        Ok(())
    }

    fn current(&self) -> Result<Source> {
        lock(&self.values)
            .current
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn mutate(&self, mutation: impl FnOnce(&Source) -> Result<()>) -> Result<()> {
        self.change(|source| {
            mutation(source)?;
            lock(&self.values).from_resources = false;
            Ok(())
        })
    }

    fn change(&self, mutation: impl FnOnce(&Source) -> Result<()>) -> Result<()> {
        {
            let _monitor = self.monitor.enter();
            let source = {
                let values = lock(&self.values);
                values
                    .original
                    .as_ref()
                    .map(|list| Source::List(list.clone()))
                    .or_else(|| values.current.clone())
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            };
            mutation(&source)?;
        }
        let notify = lock(&self.values).notify_on_change;
        if notify {
            self.changed()?;
        }
        Ok(())
    }
}

/// Same inflater and exact original themed Context. Converted references are
/// acquired only at the call boundary and released after any row/factory work.
#[derive(Clone)]
struct Inflater {
    inflater: Arc<LayoutInflater>,
    context: Arc<dyn ViewContext>,
}

struct Dropdown {
    resource: u32,
    /// mDropDownInflater / same allocation or explicit theme wrapper / replacement or adapter drop.
    inflater: Option<Inflater>,
}

pub(crate) struct ArrayAdapter {
    /// Shared original source/observer state / retained for the filter's pending work.
    data: Arc<Data>,
    /// Original mFilter / retains only the data above / final adapter or pending request.
    filter: Mutex<Option<Arc<Filter>>>,
    /// mContext / same adapter constructor input / resource lookup / final adapter drop.
    context: Arc<dyn ViewContext>,
    /// mInflater / inward / assigns the original row layout / final adapter drop.
    inflater: Inflater,
    dropdown: Mutex<Dropdown>,
    resource: u32,
    field_id: i32,
    indexer: Option<Box<dyn SectionIndexer>>,
}

impl ArrayAdapter {
    /// Original empty and field-ID constructors.
    ///
    /// The original Context and its cached inflater belong to the current caller.
    pub(super) unsafe fn empty(
        context: Arc<dyn ViewContext>,
        resource: u32,
        field_id: i32,
        indexer: Option<Box<dyn SectionIndexer>>,
    ) -> Result<Arc<Self>> {
        unsafe {
            Self::new(
                context,
                resource,
                field_id,
                Some(Source::List(Arc::new(Items::new()))),
                false,
                indexer,
            )
        }
    }

    /// Both retained list and varargs array constructor families.
    ///
    /// The caller retains the Context/component on its original owner thread.
    pub(super) unsafe fn new(
        context: Arc<dyn ViewContext>,
        resource: u32,
        field_id: i32,
        source: Option<Source>,
        from_resources: bool,
        indexer: Option<Box<dyn SectionIndexer>>,
    ) -> Result<Arc<Self>> {
        let reference = unsafe { context.layout_inflater_reference()? };
        let original = unsafe { LayoutInflaterReference::from_borrowed_reference(&reference) }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Arc::new(Self {
            data: Arc::new(Data {
                values: Mutex::new(Values {
                    current: source,
                    original: None,
                    from_resources,
                    notify_on_change: true,
                }),
                monitor: Monitor::new(),
                base: BaseAdapterState::new(),
            }),
            filter: Mutex::new(None),
            context,
            inflater: Inflater {
                inflater: original.inflater().clone(),
                context: original.context().clone(),
            },
            dropdown: Mutex::new(Dropdown {
                resource,
                inflater: None,
            }),
            resource,
            field_id,
            indexer,
        }))
    }

    /// ListView's XML entries and ArrayAdapter.createFromResource use the same
    /// Resources array objects. Only the latter sets mObjectsFromResources.
    pub(super) unsafe fn from_texts(
        context: Arc<dyn ViewContext>,
        resource: u32,
        text: Vec<Option<TextRef>>,
        from_resources: bool,
    ) -> Result<Arc<Self>> {
        let mut items = Vec::new();
        items
            .try_reserve_exact(text.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        items.extend(
            text.into_iter()
                .map(|value| value.map(|value| Arc::new(AdapterItem::Text(value)))),
        );
        let source = Source::from_items(items, true);
        unsafe { Self::new(context, resource, 0, Some(source), from_resources, None) }
    }

    pub(super) unsafe fn create_from_resource(
        context: Arc<dyn ViewContext>,
        text_resource: u32,
        row_resource: u32,
    ) -> Result<Arc<Self>> {
        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let text = native_system_resources::resource_text_array(&resources, text_resource)?;
        unsafe { Self::from_texts(context, row_resource, text, true) }
    }

    pub(super) fn add(&self, value: Item) -> Result<()> {
        self.data.mutate(|source| match source {
            Source::List(list) => list.add(value).map(|_| ()),
            Source::Fixed(_) => Err(native_throwable_sdk::unsupported_operation_message(None)),
        })
    }

    pub(super) fn insert(&self, value: Item, position: i32) -> Result<()> {
        self.data.mutate(|source| source.insert(position, value))
    }

    pub(super) fn add_all(&self, added: Option<&Items>) -> Result<()> {
        self.data.mutate(|source| {
            let added = added.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            match source {
                Source::List(list) => list.add_all(added).map(|_| ()),
                Source::Fixed(_) if added.size() == 0 => Ok(()),
                Source::Fixed(_) => Err(native_throwable_sdk::unsupported_operation_message(None)),
            }
        })
    }

    pub(super) fn add_all_array(&self, added: Option<&[Item]>) -> Result<()> {
        self.data.mutate(|source| {
            for item in added.ok_or_else(native_throwable_sdk::null_pointer_failure)? {
                match source {
                    Source::List(list) => {
                        list.add(item.clone())?;
                    }
                    Source::Fixed(_) => {
                        return Err(native_throwable_sdk::unsupported_operation_message(None))
                    }
                }
            }
            Ok(())
        })
    }

    pub(super) fn remove(&self, value: Option<&AdapterItem>) -> Result<()> {
        self.data.mutate(|source| match source {
            Source::List(list) => list
                .remove_where(&mut |item| equal_items(value, item.map(Arc::as_ref)))
                .map(|_| ()),
            Source::Fixed(_) if source.position(value)? < 0 => Ok(()),
            Source::Fixed(_) => Err(native_throwable_sdk::unsupported_operation_message(None)),
        })
    }

    pub(super) fn clear(&self) -> Result<()> {
        self.data.mutate(|source| match source {
            Source::List(list) => list.clear(),
            Source::Fixed(_) if source.count() == 0 => Ok(()),
            Source::Fixed(_) => Err(native_throwable_sdk::unsupported_operation_message(None)),
        })
    }

    pub(super) fn sort(&self, compare: &mut CompareItems<'_>) -> Result<()> {
        self.data.change(|source| match source {
            Source::List(list) => list.sort_for_collections(compare),
            Source::Fixed(array) => {
                if crate::native_vm_runtime::target_sdk_version() > 25 {
                    let length = lock(array).len();
                    return sort_locked(array, length, compare);
                }

                // Legacy Collections.sort sorts toArray() before writing back through set().
                let mut snapshot = copy_items(&lock(array))?;
                sort_snapshot(&mut snapshot, compare)?;
                for (index, value) in snapshot.into_iter().enumerate() {
                    let previous = std::mem::replace(&mut lock(array)[index], value);
                    drop(previous);
                }
                Ok(())
            }
        })
    }

    pub(super) fn sort_naturally(&self) -> Result<()> {
        self.sort(&mut |left, right| natural_order(left.as_deref(), right.as_deref()))
    }

    pub(super) fn position(&self, value: Option<&AdapterItem>) -> Result<i32> {
        self.data.current()?.position(value)
    }

    pub(super) fn context(&self) -> &Arc<dyn ViewContext> {
        &self.context
    }

    pub(super) fn notify_data_set_changed(&self) -> Result<()> {
        self.data.changed()
    }

    pub(super) fn notify_data_set_invalidated(&self) -> Result<()> {
        self.data.base.data_set.notify_invalidated()
    }

    pub(super) fn set_notify_on_change(&self, state: bool) {
        lock(&self.data.values).notify_on_change = state;
    }

    pub(super) fn set_autofill_options(&self, options: Option<AutofillOptions>) {
        self.data.base.set_autofill_options(options);
    }

    pub(super) fn set_drop_down_view_resource(&self, resource: u32) {
        lock(&self.dropdown).resource = resource;
    }

    /// Same original adapter and theme on this Context's synchronous caller.
    pub(super) unsafe fn set_drop_down_view_theme(&self, theme: Option<Theme>) -> Result<()> {
        let replacement = match theme {
            None => None,
            Some(theme) => {
                let original = unsafe { self.inflater.context.view_theme()? };
                if original
                    .as_ref()
                    .is_some_and(|candidate| candidate.borrowed_handle() == theme.borrowed_handle())
                {
                    Some(self.inflater.clone())
                } else {
                    let wrapper = unsafe {
                        InflationThemeContext::new_with_theme(self.context().clone(), theme)?
                    };
                    let inflater = unsafe {
                        wrapper.layout_inflater_from(|| {
                            let reference = self.context.layout_inflater_reference()?;
                            let original =
                                LayoutInflaterReference::from_borrowed_reference(&reference)
                                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                            Ok(original.inflater().clone())
                        })?
                    };
                    Some(Inflater {
                        inflater,
                        context: wrapper,
                    })
                }
            }
        };
        let previous = std::mem::replace(&mut lock(&self.dropdown).inflater, replacement);
        drop(previous);
        Ok(())
    }

    /// Same original drop-down Context and owner through its virtual getter.
    pub(super) unsafe fn drop_down_view_theme(&self) -> Result<Option<Theme>> {
        let inflater = lock(&self.dropdown).inflater.clone();
        match inflater {
            Some(inflater) => unsafe { inflater.context.view_theme() },
            None => Ok(None),
        }
    }

    fn create_view_from_resource(
        &self,
        inflater: &Inflater,
        resource: u32,
        position: i32,
        convert_view: Option<&ViewReference>,
        parent: Option<&ViewGroup>,
    ) -> Result<ViewReference> {
        let view = if let Some(view) = convert_view {
            view.clone()
        } else {
            let parent = parent
                .map(|parent| {
                    check_ui_owner(parent.view())?;
                    parent.view().reference()
                })
                .transpose()?;
            // Original ArrayAdapter row callbacks run on the parent/Context owner.
            unsafe {
                inflater.inflater.inflate(
                    resource,
                    parent,
                    false,
                    &ConstructorResources::framework(),
                )?
            }
        };

        let text = if self.field_id == 0 {
            view.clone()
        } else {
            match view.find_view_by_id(self.field_id)? {
                Some(text) => text,
                None => {
                    let resources = unsafe { self.context.view_resources()? }
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let name = resources.resource_name(self.field_id as u32).map_err(
                        native_system_resources_client::ResourceReadError::into_callback_failure,
                    )?;
                    let message: Vec<u16> =
                        format!("Failed to find view with ID {name} in item layout")
                            .encode_utf16()
                            .collect();
                    return Err(native_throwable_sdk::runtime_exception_message(Some(
                        &message,
                    )));
                }
            }
        };
        check_ui_owner(text.view())?;
        let object = text.allocation()?;
        let Some(owner) = object.text_view_superclass() else {
            let mut cast = object.declaration_name()?.to_vec();
            cast.extend_from_slice(crate::native_view::declaration_name!(
                " cannot be cast to android.widget.TextView"
            ));
            let failure = native_throwable_sdk::class_cast_message(Some(&cast));
            crate::native_log_output::error(
                crate::native_log_output::MAIN,
                "ArrayAdapter",
                "You must supply a resource ID for a TextView",
            );
            let message = crate::native_view::declaration_name!(
                "ArrayAdapter requires the resource ID to be a TextView"
            );
            return Err(match native_throwable_sdk::retained_cause(&failure) {
                Some(cause) => {
                    native_throwable_sdk::illegal_state_message_cause(Some(message), cause)
                }
                None => failure,
            });
        };
        let item = self.data
            .current()?
            .item(position)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = match item.as_ref() {
            AdapterItem::Text(text) => Some(text.rooted()),
            AdapterItem::Object(object) => {
                object_string(object)?.map(|units| PlainText::from_value(units).rooted())
            }
        };
        // The actual TextView receiver and its component/derived allocation stay rooted.
        text.with_read(|read| unsafe { owner.set_text_sequence_super(value, read) })?;
        Ok(view)
    }
}

impl Adapter for ArrayAdapter {
    fn register_data_set_observer(
        &self,
        observer: Option<&Arc<dyn DataSetObserver>>,
    ) -> Result<()> {
        self.data.base.data_set.register_observer(observer)
    }

    fn unregister_data_set_observer(
        &self,
        observer: Option<&Arc<dyn DataSetObserver>>,
    ) -> Result<()> {
        self.data.base.data_set.unregister_observer(observer)
    }

    fn count(&self) -> Result<i32> {
        Ok(self.data.current()?.count())
    }

    fn item(&self, position: i32) -> Result<Option<AdapterItem>> {
        Ok(self.data.current()?.item(position)?.as_deref().cloned())
    }

    fn item_id(&self, position: i32) -> Result<i64> {
        Ok(i64::from(position))
    }

    fn has_stable_ids(&self) -> Result<bool> {
        Ok(false)
    }

    fn view(
        &self,
        position: i32,
        convert_view: Option<&ViewReference>,
        parent: Option<&ViewGroup>,
    ) -> Result<Option<ViewReference>> {
        self.create_view_from_resource(
            &self.inflater,
            self.resource,
            position,
            convert_view,
            parent,
        )
        .map(Some)
    }

    fn item_view_type(&self, _position: i32) -> Result<i32> {
        Ok(0)
    }

    fn view_type_count(&self) -> Result<i32> {
        Ok(1)
    }

    fn is_empty(&self) -> Result<bool> {
        Ok(self.count()? == 0)
    }

    fn autofill_options(&self) -> Result<Option<AutofillOptions>> {
        if let Some(options) = self.data.base.autofill_options() {
            return Ok(Some(options));
        }
        let source = {
            let values = lock(&self.data.values);
            if !values.from_resources {
                return Ok(None);
            }
            values.current.clone()
        };
        let Some(source) = source else {
            return Ok(None);
        };
        let project = |items: &[Item]| -> Result<_> {
            let mut options = Vec::new();
            options
                .try_reserve_exact(items.len())
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            for item in items {
                options.push(match item.as_deref() {
                    Some(AdapterItem::Text(text)) => Some(text.shared_text()),
                    Some(AdapterItem::Object(_)) => {
                        return Err(native_throwable_sdk::runtime_exception_declared_message(
                            "java.lang.ArrayStoreException",
                            None,
                        ));
                    }
                    None => None,
                });
            }
            Ok(options)
        };
        let options = match source {
            Source::List(list) => list.with_elements(project)?,
            Source::Fixed(array) => project(&lock(&array))?,
        };
        if options.is_empty() { return Ok(None); }
        Ok(Some(Arc::new(Mutex::new(options.into_boxed_slice()))))
    }
}

impl ListAdapter for ArrayAdapter {
    fn into_spinner_adapter(self: Arc<Self>) -> Option<Arc<dyn SpinnerAdapter>> {
        Some(self)
    }

    fn set_base_autofill_options(&self, options: Option<AutofillOptions>) -> Result<()> {
        self.set_autofill_options(options);
        Ok(())
    }
    fn section_indexer(&self) -> Option<&dyn SectionIndexer> {
        self.indexer.as_deref()
    }

    fn array_adapter(&self) -> Option<&ArrayAdapter> {
        Some(self)
    }

    fn are_all_items_enabled(&self) -> Result<bool> {
        Ok(true)
    }
    fn is_enabled(&self, _position: i32) -> Result<bool> {
        Ok(true)
    }
    fn filterable(&self) -> Option<&dyn Filterable> {
        Some(self)
    }
}

impl SpinnerAdapter for ArrayAdapter {
    fn as_list_adapter(&self) -> Option<&dyn ListAdapter> {
        Some(self)
    }

    fn drop_down_view(
        &self,
        position: i32,
        convert_view: Option<&ViewReference>,
        parent: Option<&ViewGroup>,
    ) -> Result<Option<ViewReference>> {
        let (resource, inflater) = {
            let fields = lock(&self.dropdown);
            (fields.resource, fields.inflater.clone())
        };
        self.create_view_from_resource(
            inflater.as_ref().unwrap_or(&self.inflater),
            resource,
            position,
            convert_view,
            parent,
        )
        .map(Some)
    }
}

impl Filterable for ArrayAdapter {
    fn get_filter(&self) -> Result<Option<Arc<Filter>>> {
        let existing = lock(&self.filter).clone();
        if let Some(existing) = existing {
            return Ok(Some(existing));
        }
        let filter = Filter::new(Arc::new(ArrayFilter(self.data.clone())))?;
        let previous = lock(&self.filter).replace(filter.clone());
        drop(previous);
        Ok(Some(filter))
    }
}

struct ArrayFilter(Arc<Data>);

impl FilterOverrides for ArrayFilter {
    fn perform_filtering(
        &self,
        constraint: Option<&[u16]>,
    ) -> Result<Option<Arc<Mutex<FilterResults>>>> {
        let mut values = {
            let _monitor = self.0.monitor.enter();
            let original = lock(&self.0.values).original.clone();
            let original = match original {
                Some(original) => original,
                None => {
                    let original = Arc::new(Items::from_collection_array(
                        self.0.current()?.array_copy()?,
                    ));
                    lock(&self.0.values).original = Some(original.clone());
                    original
                }
            };
            original.to_array()?
        };
        if let Some(constraint) = constraint.filter(|constraint| !constraint.is_empty()) {
            let lower = lowercase_default(constraint)?;
            let prefix = lower.as_deref().unwrap_or(constraint);
            // Keep every snapshot entry alive through callbacks. Move the matching
            // entries to the front in order and reuse the snapshot for the result.
            let mut matched = 0;
            for position in 0..values.len() {
                let text = match values[position]
                    .as_deref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                {
                    AdapterItem::Text(text) => Some(text.text().string_value()?),
                    AdapterItem::Object(object) => object_string(object)?,
                }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let lower = lowercase_default(&text)?;
                let text = lower.as_deref().unwrap_or(&text);
                if text.starts_with(prefix)
                    || text
                        .split(|unit| *unit == 0x20)
                        .any(|word| word.starts_with(prefix))
                {
                    values.swap(matched, position);
                    matched += 1;
                }
            }
            values.truncate(matched);
            values.shrink_to_fit();
        }
        let count = values.len() as i32;
        let values = Arc::new(Items::from_collection_array(values));
        Ok(Some(Arc::new(Mutex::new(FilterResults {
            count,
            values: Some(values),
        }))))
    }

    fn publish_results(
        &self,
        _constraint: Option<&[u16]>,
        results: Option<&Arc<Mutex<FilterResults>>>,
    ) -> Result<()> {
        let results = results.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (count, values) = {
            let results = lock(results);
            (results.count, results.values.clone())
        };
        let values = values
            .map(|values| {
                values
                    .downcast::<Items>()
                    .map(Source::List)
                    .map_err(|_| native_throwable_sdk::class_cast_message(None))
            })
            .transpose()?;
        let retired = std::mem::replace(&mut lock(&self.0.values).current, values);
        drop(retired);
        if count > 0 {
            self.0.changed()
        } else {
            self.0.base.data_set.notify_invalidated()
        }
    }
}

fn copy_items(items: &[Item]) -> Result<Vec<Item>> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(items.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    copy.extend(items.iter().cloned());
    Ok(copy)
}

fn equal_items(expected: Option<&AdapterItem>, candidate: Option<&AdapterItem>) -> Result<bool> {
    match (expected, candidate) {
        (None, None) => Ok(true),
        (Some(AdapterItem::Object(expected)), Some(AdapterItem::Object(candidate))) => {
            expected.equals(Some(candidate))
        }
        (Some(AdapterItem::Object(expected)), None) => expected.equals(None),
        (Some(AdapterItem::Text(expected)), Some(AdapterItem::Text(candidate)))
            if expected.same_object(candidate) =>
        {
            Ok(true)
        }
        (Some(AdapterItem::Text(expected)), Some(AdapterItem::Text(candidate))) => {
            match span_object(expected.text()) {
                Some(expected) => expected.object_equals(span_object(candidate.text())),
                None => Ok(false),
            }
        }
        _ => Ok(false),
    }
}

fn natural_order(left: Option<&AdapterItem>, right: Option<&AdapterItem>) -> Result<i32> {
    match left.ok_or_else(native_throwable_sdk::null_pointer_failure)? {
        AdapterItem::Text(left) => {
            let left = left.text().as_any().downcast_ref::<PlainText>()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            let right = match right.ok_or_else(native_throwable_sdk::null_pointer_failure)? {
                AdapterItem::Text(right) => right.text().as_any().downcast_ref::<PlainText>()
                    .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?,
                AdapterItem::Object(right) => return Err(right.borrow().class_cast_failure("java.lang.String")),
            };
            Ok(native_java_lang_string::compare_to(left.units(), right.units()))
        }
        AdapterItem::Object(left) => {
            let left = left.borrow();
            match right {
                None => left.compare_to(&ComparableOperand::Null),
                Some(AdapterItem::Object(right)) => left.compare_to(&ComparableOperand::Object(&right.borrow())),
                Some(AdapterItem::Text(right)) => {
                    let right = crate::native_spannable::sdk::reference(right.rooted());
                    left.compare_to(&ComparableOperand::Text(&right))
                }
            }
        }
    }
}

fn span_object(text: &dyn Text) -> Option<&dyn SpanObject> {
    let object = text.as_any();
    object
        .downcast_ref::<PlainText>()
        .map(|text| text as &dyn SpanObject)
        .or_else(|| {
            object
                .downcast_ref::<SpannedString>()
                .map(|text| text as &dyn SpanObject)
        })
        .or_else(|| {
            object
                .downcast_ref::<SpannableString>()
                .map(|text| text as &dyn SpanObject)
        })
}
