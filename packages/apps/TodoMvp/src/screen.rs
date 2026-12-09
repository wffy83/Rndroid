// SPDX-FileCopyrightText: 2026 wffy@hotmail.com
// SPDX-License-Identifier: Apache-2.0
// Rust port of the ToDo MVP screens from the Android Architecture Samples.

//! The four ToDo MVP views and their Looper-local presentation state.

use crate::repository::{Change, Command, Data, Query, Repository, Response, TaskSnapshot};
use crate::storage::{Task, TaskSummary, TaskText};
use crate::{failure, r, Result, DETAIL, EDIT, STATISTICS};
use native_activity_client::Activity;
use native_application_abi::ActivitySavedState;
use native_application_client::ApplicationContext;
use native_bundle_object_client::Bundle;
use native_component_name_sdk::ComponentName;
use native_context_sdk::Context;
use native_handler_runtime::{CallbackToken, Looper, RunnableAction};
use native_intent_sdk::Intent;
use native_motion_event_client::BorrowedMotionEvent;
use native_text_view_client::TextView;
use native_view_client::{
    adapter::{BaseAdapter, BaseAdapterCallbacks, ItemValue},
    list_view::ListView,
    menu::PopupMenu,
    ClickAction, ClickListener, ScopedViewResult, View, ViewMember, ViewResult, ViewTagClass,
};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const VISIBLE: i32 = 0;
const GONE: i32 = 8;
const TASK_ID: &str = "TASK_ID";
const EDIT_ID: &str = "EDIT_TASK_ID";
const FILTER_STATE: &str = "CURRENT_FILTERING_KEY";
const DRAFT_TITLE: &str = "draft_title";
const DRAFT_DESCRIPTION: &str = "draft_description";

thread_local! {
    static SCREENS: RefCell<BTreeMap<u64, Weak<Screen>>> = const { RefCell::new(BTreeMap::new()) };
    static REPOSITORY: RefCell<Option<Repository>> = const { RefCell::new(None) };
    static SAVE_MESSAGE: Cell<bool> = const { Cell::new(false) };
    static EDITED_TASK: RefCell<Option<Arc<[u16]>>> = const { RefCell::new(None) };
}
static NEXT_SCREEN: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Default)]
enum Filter {
    #[default]
    All,
    Active,
    Completed,
}

impl Filter {
    fn from_id(id: i32) -> Self {
        match id {
            1 => Self::Active,
            2 => Self::Completed,
            _ => Self::All,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "All TO-DOs",
            Self::Active => "Active TO-DOs",
            Self::Completed => "Completed TO-DOs",
        }
    }

    fn empty(self) -> &'static str {
        match self {
            Self::All => "You have no TO-DOs!",
            Self::Active => "You have no active TO-DOs!",
            Self::Completed => "You have no completed TO-DOs!",
        }
    }

    fn accepts(self, task: &TaskSummary) -> bool {
        match self {
            Self::All => true,
            Self::Active => !task.completed,
            Self::Completed => task.completed,
        }
    }
}

struct TouchStart {
    x: f32,
    y: f32,
    pull_to_refresh: bool,
}

pub(crate) struct Screen {
    pub base: Activity,
    page: u32,
    id: u64,
    root: RefCell<Option<ViewResult>>,
    list: RefCell<Option<ListView>>,
    adapter: RefCell<Option<BaseAdapter>>,
    id_extra: RefCell<Option<Arc<[u16]>>>,
    tasks: RefCell<TaskSnapshot>,
    rows: RefCell<Vec<usize>>,
    filter: Cell<Filter>,
    editor_populated: Cell<bool>,
    drawer_open: Cell<bool>,
    loading: Cell<bool>,
    saving: Cell<bool>,
    message_generation: Cell<u64>,
    gesture: Cell<Option<TouchStart>>,
}

fn text(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

fn control(root: &View<'_>, id: u32) -> Result<ViewResult> {
    root.find_view_by_id(id as i32)?
        .ok_or_else(|| failure(format!("ToDo layout is missing view {id:#x}")))
}

fn with_screen(id: u64, call: impl FnOnce(&Rc<Screen>) -> Result) -> Result {
    let screen = SCREENS.with(|screens| screens.borrow().get(&id).and_then(Weak::upgrade));
    if let Some(screen) = screen {
        call(&screen)?;
    }
    Ok(())
}

struct Click<F>(F);

impl<F> ClickAction for Click<F>
where
    F: Fn(&ScopedViewResult<'_>) -> Result + 'static,
{
    fn click(&self, view: &ScopedViewResult<'_>) -> Result {
        (self.0)(view)
    }
}

fn click(view: &View<'_>, action: impl Fn(&ScopedViewResult<'_>) -> Result + 'static) -> Result {
    view.set_click_listener(Some(&ClickListener::new(Rc::new(Click(action)))))
}

impl Screen {
    pub(crate) fn new(page: u32) -> Result<Rc<Self>> {
        Ok(Rc::new(Self {
            base: Activity::new()?,
            page,
            id: NEXT_SCREEN.fetch_add(1, Ordering::Relaxed),
            root: RefCell::new(None),
            list: RefCell::new(None),
            adapter: RefCell::new(None),
            id_extra: RefCell::new(None),
            tasks: RefCell::default(),
            rows: RefCell::new(Vec::new()),
            filter: Cell::new(Filter::All),
            editor_populated: Cell::new(false),
            drawer_open: Cell::new(false),
            loading: Cell::new(false),
            saving: Cell::new(false),
            message_generation: Cell::new(0),
            gesture: Cell::new(None),
        }))
    }

    pub(crate) fn create(self: &Rc<Self>, state: Option<&ActivitySavedState>) -> Result {
        let root = self.base.layout_inflater()?.inflate(self.page, None)?;
        self.base.set_content_view(Some(root.view()))?;
        *self.root.borrow_mut() = Some(root);
        SCREENS.with(|screens| screens.borrow_mut().insert(self.id, Rc::downgrade(self)));

        if self.page != r::TASKS {
            self.click(r::UP, |screen, _| screen.base.finish())?;
        }
        let state = state.and_then(Bundle::from_activity_state);
        match self.page {
            r::TASKS => {
                if let Some(state) = state {
                    self.filter
                        .set(Filter::from_id(state.get_int(FILTER_STATE, 0)?));
                }
                let adapter = BaseAdapter::new(TaskRows(Rc::downgrade(self)))?;
                let list = ListView::try_from(self.view(r::LIST)?)?;
                list.set_adapter(Some(adapter.as_list_adapter()))?;
                *self.list.borrow_mut() = Some(list);
                *self.adapter.borrow_mut() = Some(adapter);
                self.click(r::PRIMARY_ACTION, |screen, _| screen.start(EDIT, None))?;
                self.click(r::FILTER, |screen, anchor| {
                    screen.popup(anchor.view(), Popup::Filter)
                })?;
                self.click(r::MORE, |screen, anchor| {
                    screen.popup(anchor.view(), Popup::Actions)
                })?;
                self.click(r::NAVIGATION, |screen, _| screen.set_drawer(true))?;
                self.click(r::DRAWER, |screen, _| screen.set_drawer(false))?;
                self.click(r::DRAWER_TASKS, |screen, _| screen.set_drawer(false))?;
                self.click(r::DRAWER_STATISTICS, |screen, _| {
                    screen.set_drawer(false)?;
                    screen.start(STATISTICS, None)
                })?;
            }
            r::TASK_DETAIL => {
                self.read_id(TASK_ID)?;
                self.view(r::PRIMARY_ACTION)?.view().set_enabled(false)?;
                self.view(r::COMPLETE)?.view().set_enabled(false)?;
                self.click(r::PRIMARY_ACTION, |screen, _| {
                    let id = screen.id_extra.borrow();
                    screen.start(EDIT, id.as_deref().map(|id| (EDIT_ID, id)))
                })?;
                self.click(r::MORE, |screen, _| {
                    match screen.id_extra.borrow().clone() {
                        Some(id) => screen.request(Command::Delete(id)),
                        None => Ok(()),
                    }
                })?;
                self.click(r::COMPLETE, |screen, checkbox| {
                    if let Some(id) = screen.id_extra.borrow().clone() {
                        screen.request(Command::Complete {
                            id,
                            completed: checkbox.view().checked()?,
                        })?;
                    }
                    Ok(())
                })?;
            }
            r::EDIT_TASK => {
                self.read_id(EDIT_ID)?;
                let editing = self.id_extra.borrow().is_some();
                if editing {
                    self.set_text(r::FILTERING_LABEL, "Edit TO-DO")?;
                    self.view(r::PRIMARY_ACTION)?.view().set_enabled(false)?;
                }
                if let Some(state) = state {
                    if let Some(title) = state.get_string(Some(DRAFT_TITLE))? {
                        self.set_units(r::TITLE, &title)?;
                        self.set_units(
                            r::DESCRIPTION,
                            &state
                                .get_string(Some(DRAFT_DESCRIPTION))?
                                .unwrap_or_default(),
                        )?;
                        self.editor_populated.set(true);
                    }
                }
                self.click(r::PRIMARY_ACTION, |screen, _| screen.save_task())?;
            }
            r::STATISTICS => {}
            _ => return Err(failure("Unexpected ToDo layout")),
        }
        Ok(())
    }

    fn read_id(&self, key: &str) -> Result {
        if let Some(intent) = self.base.intent()? {
            *self.id_extra.borrow_mut() = intent.get_string_extra(Some(key))?.map(Arc::from);
        }
        Ok(())
    }

    pub(crate) fn resume(&self) -> Result {
        if self.page == r::EDIT_TASK && self.id_extra.borrow().is_none() {
            return Ok(());
        }
        if self.page == r::TASK_DETAIL {
            let edited = EDITED_TASK.with(|edited| {
                let mut edited = edited.borrow_mut();
                if edited.is_some() && edited.as_ref() == self.id_extra.borrow().as_ref() {
                    edited.take();
                    true
                } else {
                    false
                }
            });
            if edited {
                return self.base.finish();
            }
        }
        if self.page == r::TASKS && self.tasks.borrow().is_empty() && !self.loading.replace(true) {
            self.view(r::PROGRESS)?.view().set_visibility(VISIBLE)?;
        }
        self.request(Command::Load {
            refresh: false,
        })
    }

    pub(crate) fn destroy(&self) {
        SCREENS.with(|screens| screens.borrow_mut().remove(&self.id));
        self.adapter.borrow_mut().take();
        self.list.borrow_mut().take();
        self.root.borrow_mut().take();
    }

    pub(crate) fn save_state(&self, state: Option<&ActivitySavedState>) -> Result {
        let Some(state) = state.and_then(Bundle::from_activity_state) else {
            return Ok(());
        };
        match self.page {
            r::TASKS => state.put_int(Some(FILTER_STATE), self.filter.get() as i32),
            r::EDIT_TASK => {
                state.put_string(Some(DRAFT_TITLE), Some(&self.edit_text(r::TITLE)?))?;
                state.put_string(
                    Some(DRAFT_DESCRIPTION),
                    Some(&self.edit_text(r::DESCRIPTION)?),
                )
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn back(&self) -> Result {
        if self.drawer_open.get() {
            self.set_drawer(false)
        } else {
            self.base.finish()
        }
    }

    fn set_drawer(&self, opened: bool) -> Result {
        self.view(r::DRAWER)?
            .view()
            .set_visibility(if opened { VISIBLE } else { GONE })?;
        self.drawer_open.set(opened);
        Ok(())
    }

    pub(crate) fn dispatch_touch(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        if self.page == r::TASKS && !self.drawer_open.get() {
            match event.action_masked()? {
                0 => {
                    let x = event.x(0)?;
                    let y = event.y(0)?;
                    let pull_to_refresh = self
                        .list
                        .borrow()
                        .as_ref()
                        .map(|list| list.first_visible_position())
                        .transpose()?
                        .unwrap_or_default()
                        == 0;
                    self.gesture.set(Some(TouchStart {
                        x,
                        y,
                        pull_to_refresh,
                    }));
                }
                1 => {
                    if let Some(start) = self.gesture.take() {
                        let dx = event.x(0)? - start.x;
                        let dy = event.y(0)? - start.y;
                        let handled = self.base.dispatch_touch_event(event)?;
                        if start.x < 32.0 && dx > 100.0 && dx > dy.abs() {
                            self.set_drawer(true)?;
                            return Ok(true);
                        }
                        if start.pull_to_refresh && start.y > 112.0 && dy > 110.0 && dy > dx.abs() {
                            self.refresh()?;
                            return Ok(true);
                        }
                        return Ok(handled);
                    }
                }
                3 => self.gesture.set(None),
                _ => {}
            }
        }
        self.base.dispatch_touch_event(event)
    }

    fn view(&self, id: u32) -> Result<ViewResult> {
        let root = self.root.borrow();
        control(
            root.as_ref()
                .ok_or_else(|| failure("ToDo activity has no view"))?
                .view(),
            id,
        )
    }

    fn set_text(&self, id: u32, value: &str) -> Result {
        self.set_units(id, &text(value))
    }

    fn set_units(&self, id: u32, value: &[u16]) -> Result {
        TextView::set_text(self.view(id)?.view(), Some(value))
    }

    fn edit_text(&self, id: u32) -> Result<Vec<u16>> {
        TextView::original_text(self.view(id)?.view(), false)?
            .map(|value| {
                value
                    .to_string_value()
                    .map(|value| value.as_units().to_vec())
            })
            .transpose()
            .map(Option::unwrap_or_default)
    }

    fn click(
        &self,
        control_id: u32,
        action: impl Fn(&Rc<Screen>, &ScopedViewResult<'_>) -> Result + 'static,
    ) -> Result {
        let id = self.id;
        click(self.view(control_id)?.view(), move |view| {
            with_screen(id, |screen| action(screen, view))
        })
    }

    fn start(&self, class: &str, extra: Option<(&str, &[u16])>) -> Result {
        let package = Context::from(&self.context()?).package_name();
        let component = ComponentName::new(Some(&text(&package)), Some(&text(class)))?;
        let intent = Intent::new()?;
        intent.set_component(Some(&component))?;
        if let Some((key, value)) = extra {
            intent.put_string_extra(key, Some(value))?;
        }
        self.base.start_activity(&intent, None)
    }

    fn context(&self) -> Result<ApplicationContext> {
        self.base
            .application_context()?
            .ok_or_else(|| failure("ToDo Application context is missing"))
    }

    fn request(&self, command: Command) -> Result {
        let context = self.context()?;
        let handler =
            Looper::main_handler().ok_or_else(|| failure("ToDo main Looper is absent"))?;
        let id = self.id;
        let query = if matches!(self.page, r::TASK_DETAIL | r::EDIT_TASK) {
            Query::Task(self.id_extra.borrow().clone())
        } else {
            Query::Summaries
        };
        REPOSITORY.with(|repository| {
            let mut repository = repository.borrow_mut();
            if repository.is_none() {
                *repository = Some(Repository::new(context.clone())?);
            }
            repository.as_ref().expect("initialized repository").send(
                command,
                query,
                handler,
                context,
                move |response| with_screen(id, |screen| screen.receive(response)),
            )
        })
    }

    fn refresh(&self) -> Result {
        if !self.loading.replace(true) {
            self.view(r::PROGRESS)?.view().set_visibility(VISIBLE)?;
            self.request(Command::Load { refresh: true })?;
        }
        Ok(())
    }

    fn receive(&self, response: Response) -> Result {
        if self.page == r::TASKS
            && matches!(response.change, Change::Load)
            && self.loading.replace(false)
        {
            self.view(r::PROGRESS)?.view().set_visibility(GONE)?;
        }
        if self.saving.replace(false) {
            self.view(r::PRIMARY_ACTION)?.view().set_enabled(true)?;
        }
        let data = match response.data {
            Ok(data) => data,
            Err(error) => {
                eprintln!("ToDo MVP SQLite: {error}");
                return self.message("Error while loading tasks");
            }
        };
        match data {
            Data::Summaries(tasks) => {
                self.tasks.replace(tasks);
                if self.page == r::TASKS {
                    self.render_list()?;
                } else {
                    self.render_statistics()?;
                }
            }
            Data::Task(task) => {
                if self.page == r::TASK_DETAIL {
                    self.render_detail(task.as_ref())?;
                } else {
                    self.render_editor(task.as_ref())?;
                }
            }
            Data::Finished => {}
        }
        match response.change {
            Change::Save => {
                if let Some(id) = self.id_extra.borrow().clone() {
                    EDITED_TASK.with(|edited| edited.replace(Some(id)));
                } else {
                    SAVE_MESSAGE.with(|message| message.set(true));
                }
                self.base.finish()
            }
            Change::Delete => self.base.finish(),
            Change::Complete(true) => self.message("Task marked complete"),
            Change::Complete(false) => self.message("Task marked active"),
            Change::ClearCompleted => self.message("Completed tasks cleared"),
            Change::Load
                if self.page == r::TASKS && SAVE_MESSAGE.with(|message| message.replace(false)) =>
            {
                self.message("TO-DO saved")
            }
            Change::Load => Ok(()),
        }
    }

    fn render_list(&self) -> Result {
        let filter = self.filter.get();
        let mut rows = self.rows.borrow_mut();
        rows.clear();
        rows.extend(
            self.tasks
                .borrow()
                .iter()
                .enumerate()
                .filter_map(|(index, task)| filter.accepts(task).then_some(index)),
        );
        let empty = rows.is_empty();
        drop(rows);
        self.set_text(r::FILTERING_LABEL, filter.label())?;
        self.set_text(r::DESCRIPTION, filter.empty())?;
        self.view(r::DESCRIPTION)?
            .view()
            .set_visibility(if empty { VISIBLE } else { GONE })?;
        self.list
            .borrow()
            .as_ref()
            .expect("tasks list")
            .view()
            .set_visibility(if empty { GONE } else { VISIBLE })?;
        self.adapter
            .borrow()
            .as_ref()
            .expect("tasks adapter")
            .notify_data_set_changed()
    }

    fn render_detail(&self, task: Option<&Task>) -> Result {
        let Some(task) = task else {
            self.set_text(r::DESCRIPTION, "Task not found")?;
            self.view(r::PRIMARY_ACTION)?.view().set_enabled(false)?;
            self.view(r::COMPLETE)?.view().set_enabled(false)?;
            return Ok(());
        };
        self.set_units(r::TITLE, &task.text.title)?;
        self.set_units(r::DESCRIPTION, &task.text.description)?;
        let complete = self.view(r::COMPLETE)?;
        complete.view().set_content_description(Some(&task.text.title))?;
        complete.view().set_checked(task.completed)?;
        complete.view().set_enabled(true)?;
        self.view(r::PRIMARY_ACTION)?.view().set_enabled(true)
    }

    fn render_editor(&self, task: Option<&Task>) -> Result {
        if self.id_extra.borrow().is_some() && task.is_none() {
            return self.message("Task not found");
        }
        if !self.editor_populated.replace(true) {
            if let Some(task) = task {
                self.set_units(r::TITLE, &task.text.title)?;
                self.set_units(r::DESCRIPTION, &task.text.description)?;
            }
        }
        self.view(r::PRIMARY_ACTION)?.view().set_enabled(true)
    }

    fn render_statistics(&self) -> Result {
        let tasks = self.tasks.borrow();
        if tasks.is_empty() {
            return self.set_text(r::DESCRIPTION, "You have no tasks.");
        }
        let completed = tasks.iter().filter(|task| task.completed).count();
        self.set_text(
            r::DESCRIPTION,
            &format!(
                "Active tasks: {}\nCompleted tasks: {}",
                tasks.len() - completed,
                completed,
            ),
        )
    }

    fn save_task(&self) -> Result {
        if self.saving.get() {
            return Ok(());
        }
        let title = self.edit_text(r::TITLE)?;
        let description = self.edit_text(r::DESCRIPTION)?;
        let task = match self.id_extra.borrow().as_ref() {
            Some(id) => Task {
                id: id.clone(),
                text: TaskText { title, description },
                completed: false,
            },
            None => Task::new(title, description),
        };
        if task.is_empty() {
            return self.message("TO DOs cannot be empty");
        }
        self.saving.set(true);
        self.view(r::PRIMARY_ACTION)?.view().set_enabled(false)?;
        self.request(Command::Save(Arc::new(task)))
    }

    fn message(&self, message: &str) -> Result {
        let status = self.view(r::STATUS)?;
        TextView::set_text(status.view(), Some(&text(message)))?;
        status.view().set_visibility(VISIBLE)?;
        let generation = self.message_generation.get() + 1;
        self.message_generation.set(generation);
        let handler =
            Looper::main_handler().ok_or_else(|| failure("ToDo main Looper is absent"))?;
        handler.post_delayed_local(
            Rc::new(HideMessage {
                screen: self.id,
                generation,
            }),
            CallbackToken::new(),
            3000,
            &self.context()?.shared_application_reference(),
        )?;
        Ok(())
    }
}

struct HideMessage {
    screen: u64,
    generation: u64,
}

impl RunnableAction for HideMessage {
    fn run(&self) -> Result {
        with_screen(self.screen, |screen| {
            if screen.message_generation.get() == self.generation {
                screen.view(r::STATUS)?.view().set_visibility(GONE)?;
            }
            Ok(())
        })
    }
}

#[derive(Clone, Copy)]
enum Popup {
    Filter,
    Actions,
}

impl Screen {
    fn popup(&self, anchor: &View<'_>, kind: Popup) -> Result {
        let menu = PopupMenu::new(&self.base.constructor_context()?, Some(anchor))?;
        let items: &[(i32, u32)] = match kind {
            Popup::Filter => &[(0, r::NAV_ALL), (1, r::NAV_ACTIVE), (2, r::NAV_COMPLETED)],
            Popup::Actions => &[(0, r::MENU_CLEAR), (1, r::REFRESH)],
        };
        let content = menu.menu()?;
        for &(id, title) in items {
            content.add_resource(0, id, id, title)?;
        }
        let id = self.id;
        menu.set_on_item_click(Some(Rc::new(
            move |item: &native_view_client::menu::MenuItem| {
                let item = item.id()?;
                with_screen(id, |screen| match kind {
                    Popup::Filter => {
                        screen.filter.set(Filter::from_id(item));
                        screen.render_list()
                    }
                    Popup::Actions if item == 1 => screen.refresh(),
                    Popup::Actions => screen.request(Command::ClearCompleted),
                })?;
                Ok(true)
            },
        )))?;
        menu.show()
    }
}

struct TaskRows(Weak<Screen>);

struct RowBinding {
    title: ViewMember,
    complete: ViewMember,
    id: RefCell<Arc<[u16]>>,
    background_completed: Cell<Option<bool>>,
}

impl RowBinding {
    fn install(row: &View<'_>, screen_id: u64, task: &TaskSummary) -> Result<Rc<Self>> {
        let complete = control(row, r::COMPLETE)?;
        let binding = Rc::new(Self {
            title: control(row, r::TITLE)?.into_member(),
            complete: complete.member().clone(),
            id: RefCell::new(task.id.clone()),
            background_completed: Cell::new(None),
        });
        let weak = Rc::downgrade(&binding);
        click(row, move |_| {
            if let Some(binding) = weak.upgrade() {
                let id = binding.id.borrow().clone();
                with_screen(screen_id, |screen| screen.start(DETAIL, Some((TASK_ID, &id))))?;
            }
            Ok(())
        })?;
        let weak = Rc::downgrade(&binding);
        click(complete.view(), move |checkbox| {
            if let Some(binding) = weak.upgrade() {
                let id = binding.id.borrow().clone();
                with_screen(screen_id, |screen| {
                    screen.request(Command::Complete {
                        id,
                        completed: checkbox.view().checked()?,
                    })
                })?;
            }
            Ok(())
        })?;
        Ok(binding)
    }

    fn bind(&self, row: &View<'_>, task: &TaskSummary) -> Result {
        self.id.replace(task.id.clone());
        self.title.with_rooted(|title| TextView::set_text(title.view(), Some(&task.text)))?;
        self.complete.with_rooted(|complete| {
            complete.view().set_checked(task.completed)?;
            complete.view().set_content_description(Some(&task.text))
        })?;
        if self.background_completed.get() != Some(task.completed) {
            row.set_background_color(if task.completed { 0xffcccccc } else { 0x00000000 })?;
            self.background_completed.set(Some(task.completed));
        }
        Ok(())
    }
}

impl BaseAdapterCallbacks for TaskRows {
    fn count(&self) -> Result<i32> {
        Ok(self
            .0
            .upgrade()
            .map_or(0, |screen| screen.rows.borrow().len()) as i32)
    }

    fn item(&self, _position: i32) -> Result<Option<ItemValue>> {
        Ok(None)
    }

    fn item_id(&self, position: i32) -> Result<i64> {
        Ok(i64::from(position))
    }

    fn view<'row>(
        &self,
        position: i32,
        convert_view: Option<ScopedViewResult<'row>>,
        parent: Option<ScopedViewResult<'row>>,
    ) -> Result<Option<ScopedViewResult<'row>>> {
        let Some(screen) = self.0.upgrade() else {
            return Ok(None);
        };
        let Some(&index) = screen.rows.borrow().get(position as usize) else {
            return Ok(None);
        };
        let tasks = screen.tasks.borrow();
        let task = &tasks[index];
        let row = match convert_view {
            Some(row) => row,
            None => screen.base.layout_inflater()?.inflate_with_attach(
                r::TASK_ROW,
                parent.as_ref().map(ScopedViewResult::view),
                false,
            )?,
        };
        static BINDING: ViewTagClass<RowBinding> = ViewTagClass::new();
        let key = r::TASK_ROW as i32;
        let tag = match row.view().get_keyed_tag(key)? {
            Some(tag) => tag,
            None => {
                let tag = BINDING.tag(RowBinding::install(row.view(), screen.id, task)?);
                row.view().set_keyed_tag(key, Some(&tag))?;
                tag
            }
        };
        let binding = BINDING.borrow(&tag).ok_or_else(|| failure("Invalid ToDo row binding"))?;
        binding.bind(row.view(), task)?;
        Ok(Some(row))
    }
}
