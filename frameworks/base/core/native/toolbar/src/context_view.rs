// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/StandaloneActionMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! Original ActionBarContextView, including its dedicated contextual menu and child layout.
use super::{action_menu::{ActionMenuPresenter, ActionMenuView}, r, Toolbar};
use crate::native_layout_inflater::LayoutInflaterReference;
use crate::native_menu::{MenuBuilder, Presenter};
use crate::native_spannable::TextRef;
use crate::native_view::{ConstructorResources, LayoutParams, LayoutParamsObject, MarginLayoutParams, MeasureSpec,
    OnClickListener, View, ViewBinding, ViewContext, ViewGroup, ViewGroupLayout, ViewObject, ViewReadLoan, ViewReference};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use native_utf16::EncodeUtf16 as _;
use std::sync::{Arc, Mutex, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
const GONE: i32 = 8;
const MATCH_PARENT: i32 = -1;
const WRAP_CONTENT: i32 = -2;

#[derive(Clone)]
struct TitleViews {
    root: ViewBinding,
    title: ViewBinding,
    subtitle: ViewBinding,
}

struct Fields {
    close: Option<ViewBinding>,
    title: Option<TextRef>,
    subtitle: Option<TextRef>,
    title_views: Option<TitleViews>,
    custom: Option<ViewBinding>,
    menu: Option<Arc<ActionMenuView>>,
    presenter: Option<Arc<ActionMenuPresenter>>,
    height: i32,
    title_optional: bool,
}

/// The same ContextView and its children. The close listener holds only the
/// mode's inward backedge, and the menu retains its actual presenter via its view.
pub(crate) struct ActionBarContextView {
    group: Arc<ViewGroup>,
    same: Weak<Self>,
    popup_context: Arc<dyn ViewContext>,
    title_styles: [i32; 2],
    close_layout: u32,
    fields: Mutex<Fields>,
}

impl ActionBarContextView {
    pub(crate) unsafe fn new(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        mut parser: Option<&mut XmlResourceParser>, source_layout: u32) -> Result<Arc<Self>> {
        let group = ViewGroup::new_styled_with_style(context.clone(), Self::name(), ids,
            parser.as_deref_mut(), source_layout, [r::ACTION_MODE_STYLE, 0])?;
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut themed_popup = theme.obtain_styled_attributes_null_classified(&[r::ACTION_BAR_POPUP_THEME], 0, 0)?;
        let popup_theme = themed_popup.get_resource_id_classified(0, 0)? as u32;
        themed_popup.recycle_classified()?;
        let popup_context: Arc<dyn ViewContext> = if popup_theme == 0 { context.clone() }
            else { crate::native_context_theme_wrapper::InflationThemeContext::new(context.clone(), popup_theme)? };
        let mut attributes = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::ACTIONMODE,
                r::ACTION_MODE_STYLE, 0)?,
            None => theme.obtain_styled_attributes_null_classified(&r::ACTIONMODE, r::ACTION_MODE_STYLE, 0)?,
        };
        let background = crate::native_system_resources::styled_drawable(&attributes, r::ACTIONMODE_BACKGROUND)?;
        let title_styles = [
            attributes.get_resource_id_classified(r::ACTIONMODE_TITLETEXTSTYLE, 0)?,
            attributes.get_resource_id_classified(r::ACTIONMODE_SUBTITLETEXTSTYLE, 0)?,
        ];
        let height = attributes.get_dimension_pixel_size(r::ACTIONMODE_HEIGHT, 0)?;
        let close_layout = attributes.get_resource_id_classified(r::ACTIONMODE_CLOSEITEMLAYOUT,
            r::ACTION_MODE_CLOSE_ITEM as i32)? as u32;
        attributes.recycle_classified()?;
        let result = Arc::new_cyclic(|same| Self { group, same: same.clone(), popup_context, title_styles, close_layout, fields: Mutex::new(Fields {
            close: None, title: None, subtitle: None, title_views: None, custom: None,
            menu: None, presenter: None, height, title_optional: false,
        }) });
        let owner: Arc<dyn ViewObject> = result.clone();
        result.group.view().bind_allocation(&owner);
        let background = background.map(|drawable| Arc::new(Mutex::new(drawable)));
        result.group.view().set_background_drawable(background)?;
        Ok(result)
    }

    fn name() -> &'static [u16] {
        crate::native_view::declaration_name!("com.android.internal.widget.ActionBarContextView")
    }

    fn fields(&self) -> std::sync::MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn context(&self) -> Result<Arc<dyn ViewContext>> {
        self.group.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn reference(&self) -> Result<ViewReference> { self.group.view().reference() }

    pub(crate) fn original(&self) -> Result<Arc<Self>> {
        self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn set_height(&self, height: i32) { self.fields().height = height; }

    unsafe fn inflate(&self, resource: u32, attach: bool) -> Result<ViewReference> {
        let inflater = self.context()?.layout_inflater_reference()?;
        let inflater = LayoutInflaterReference::from_borrowed_reference(&inflater)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        inflater.inflate(resource, Some(self.reference()?), attach, &ConstructorResources::framework())
    }

    fn contains(&self, view: &View) -> Result<bool> {
        Ok(view.parent()?.and_then(|parent| parent.inherited_group())
            .is_some_and(|parent| Arc::ptr_eq(&parent, &self.group)))
    }

    fn child(root: &ViewReference, id: u32) -> Result<ViewReference> {
        root.find_view_by_id(id as i32)?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    unsafe fn set_text(view: &ViewReference, text: Option<TextRef>) -> Result<()> {
        let allocation = view.allocation()?;
        let text_view = allocation.text_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        view.with_read(|read| text_view.set_text_sequence_super(text.as_ref().map(TextRef::rooted), read))
    }

    pub(crate) unsafe fn set_title(&self, text: Option<TextRef>, subtitle: bool) -> Result<()> {
        let retired = {
            let mut fields = self.fields();
            let slot = if subtitle { &mut fields.subtitle } else { &mut fields.title };
            std::mem::replace(slot, text)
        };
        drop(retired);
        let label = self.fields().title_views.clone();
        let label = match label {
            Some(label) => label,
            None => {
                let root = self.inflate(r::ACTION_BAR_TITLE_ITEM, false)?;
                self.group.add_view_default(Some(root.allocation()?))?;
                let label = TitleViews {
                    title: Self::child(&root, r::ACTION_BAR_TITLE)?.inward_binding(),
                    subtitle: Self::child(&root, r::ACTION_BAR_SUBTITLE)?.inward_binding(),
                    root: root.inward_binding(),
                };
                self.fields().title_views = Some(label.clone());
                for (binding, style) in [&label.title, &label.subtitle].into_iter().zip(self.title_styles) {
                    if style != 0 {
                        let view = binding.rooted()?;
                        let allocation = view.allocation()?;
                        let text = allocation.text_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
                        view.with_read(|read| text.set_text_appearance_super(style, read))?;
                    }
                }
                label
            }
        };
        let title = self.title(false);
        Self::set_text(&label.title.rooted()?, title)?;
        let subtitle_view = label.subtitle.rooted()?;
        let subtitle = self.title(true);
        Self::set_text(&subtitle_view, subtitle)?;
        let (title, subtitle) = {
            let fields = self.fields();
            (fields.title.clone(), fields.subtitle.clone())
        };
        let empty = |text: &Option<TextRef>| text.as_ref().map_or(Ok(true), |text| text.text().len().map(|len| len == 0));
        let subtitle_visible = !empty(&subtitle)?;
        let visible = !empty(&title)? || subtitle_visible;
        subtitle_view.view().set_visibility(if subtitle_visible { 0 } else { GONE })?;
        let root = label.root.rooted()?;
        root.view().set_visibility(if visible { 0 } else { GONE })?;
        if !self.contains(root.view())? { self.group.add_view_default(Some(root.allocation()?))?; }
        Ok(())
    }

    pub(crate) fn title(&self, subtitle: bool) -> Option<TextRef> {
        let fields = self.fields();
        if subtitle { fields.subtitle.clone() } else { fields.title.clone() }
    }

    pub(crate) unsafe fn set_custom(&self, child: Option<&ViewReference>) -> Result<()> {
        let old = self.fields().custom.clone();
        if let Some(old) = old {
            let view = old.rooted()?;
            self.group.remove_view(Some(view.allocation()?), None, Some(&view))?;
        }
        let title = {
            let mut fields = self.fields();
            let old = std::mem::replace(&mut fields.custom, child.map(ViewReference::inward_binding));
            let title = fields.title_views.as_ref().filter(|_| child.is_some())
                .map(|title| title.root.clone());
            (old, title)
        };
        let (retired, title) = title;
        drop(retired);
        if let Some(title) = title {
            let view = title.rooted()?;
            self.group.remove_view(Some(view.allocation()?), None, Some(&view))?;
            let retired = self.fields().title_views.take();
            drop(retired);
        }
        if let Some(child) = child { self.group.add_view_default(Some(child.allocation()?))?; }
        self.group.view().request_layout()
    }

    pub(crate) fn set_title_optional(&self, value: bool) -> Result<()> {
        if self.title_optional() != value {
            self.group.view().request_layout()?;
        }
        self.fields().title_optional = value;
        Ok(())
    }

    pub(crate) fn title_optional(&self) -> bool { self.fields().title_optional }

    pub(crate) unsafe fn show_overflow(&self) -> Result<()> {
        let presenter = self.fields().presenter.clone();
        if let Some(presenter) = presenter { presenter.show_overflow_menu()?; }
        Ok(())
    }

    /// Installs the actual button and menu presenter for the current mode.
    pub(crate) unsafe fn init_mode(&self, menu: Option<&Arc<MenuBuilder>>, finish: Arc<dyn OnClickListener>) -> Result<()> {
        let prior_close = self.fields().close.clone();
        if let Some(close) = prior_close {
            if close.inherited_view().parent()?.is_none() {
                self.group.add_view_default(Some(close.rooted()?.allocation()?))?;
            }
        } else {
            let close = self.inflate(self.close_layout, false)?;
            let retired = self.fields().close.replace(close.inward_binding());
            drop(retired);
            self.group.add_view_default(Some(close.allocation()?))?;
        }
        let close = self.fields().close.clone();
        let close = close.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        Self::child(&close, r::ACTION_MODE_CLOSE_BUTTON)?.view().set_click_listener(Some(finish))?;
        let menu = menu.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let prior_presenter = self.fields().presenter.clone();
        if let Some(presenter) = prior_presenter { presenter.dismiss_popup_menus()?; }
        let presenter = ActionMenuPresenter::new(self.context()?);
        let retired_presenter = self.fields().presenter.replace(presenter.clone());
        drop(retired_presenter);
        presenter.set_reserve_overflow(true);
        {
            let installed: Arc<dyn Presenter> = presenter;
            menu.add_presenter(&installed, &self.popup_context)?;
        }
        let presenter = self.fields().presenter.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = presenter.menu_view(self.reference()?)?;
        let retired_view = self.fields().menu.replace(view.clone());
        drop(retired_view);
        view.inherited_view().set_background_drawable(None)?;
        let view = self.fields().menu.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.group.add_view(Some(view), -1, Arc::new(MarginLayoutParams::new(WRAP_CONTENT, MATCH_PARENT)))?;
        Ok(())
    }

    pub(crate) unsafe fn kill_mode(&self) -> Result<()> {
        let detached = self.reference().and_then(|read| self.group.remove_all_views(Some(&read)));
        let (custom, menu, presenter) = {
            let mut fields = self.fields();
            (fields.custom.take(), fields.menu.take(), fields.presenter.take())
        };
        let dismissed = presenter.map_or(Ok(()), |presenter| presenter.dismiss_popup_menus().map(|_| ()));
        drop(custom);
        drop(menu);
        detached.and(dismissed)
    }

    fn children(&self) -> Result<Children> {
        let fields = self.fields();
        let (close, title, custom, menu, height, optional) = (fields.close.clone(),
            fields.title_views.as_ref().map(|title| title.root.clone()), fields.custom.clone(),
            fields.menu.clone(), fields.height, fields.title_optional);
        drop(fields);
        let root = |binding: Option<ViewBinding>| binding.map(|view| view.rooted()).transpose();
        Ok(Children { close: root(close)?, title: root(title)?, custom: root(custom)?,
            menu, height, optional })
    }
}

struct Children {
    close: Option<ViewReference>,
    title: Option<ViewReference>,
    custom: Option<ViewReference>,
    menu: Option<Arc<ActionMenuView>>,
    height: i32,
    optional: bool,
}

unsafe fn measure_child(child: &ViewReference, width: i32, height_spec: i32) -> Result<i32> {
    child.measure(MeasureSpec::make(width, MeasureSpec::AT_MOST), height_spec)?;
    Ok(width.wrapping_sub(child.view().measured_width()).max(0))
}

unsafe fn place_child(child: &ViewReference, x: i32, top: i32, height: i32, rtl: bool) -> Result<i32> {
    let view = child.view();
    let width = view.measured_width();
    let child_height = view.measured_height();
    let y = top.wrapping_add(height.wrapping_sub(child_height) / 2);
    let left = if rtl { x.wrapping_sub(width) } else { x };
    child.layout(left, y, left.wrapping_add(width), y.wrapping_add(child_height))?;
    Ok(if rtl { width.wrapping_neg() } else { width })
}

impl ViewObject for ActionBarContextView {
    fn declaration_name(&self) -> Result<&'static [u16]> { Ok(Self::name()) }
    fn inherited_view(&self) -> Arc<View> { self.group.view().clone() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { Some(self.group.clone()) }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> { Some(self) }
    #[allow(private_interfaces, reason = "ActionBarContextView is internal to Framework")]
    fn native_action_bar_context_view(&self) -> Option<&Self> { Some(self) }
    fn should_delay_child_pressed_state_super(&self) -> bool { false }
    fn on_finish_inflate(&self) -> Result<()> { Ok(()) }
    fn on_set_alpha(&self, _: i32) -> Result<bool> { Ok(false) }
    fn has_transient_state(&self) -> bool { self.group.has_transient_state() }

    fn resolve_layout_params(&self) -> Result<()> { self.group.resolve_layout_params_super() }

    fn resolve_layout_params_in_read(&self, read: &ViewReadLoan<'_>) -> Result<()> {
        self.group.resolve_layout_params_super_in_read(Some(read))
    }

    unsafe fn invalidate_drawable(&self, drawable: *const std::ffi::c_void) -> Result<()> {
        self.group.view().invalidate_drawable_super(drawable)
    }

    unsafe fn on_configuration_changed(
        &self,
        configuration: Option<&crate::native_configuration::ConfigurationReference>,
    ) -> Result<()> {
        unsafe { self.group.on_configuration_changed(configuration)? };
        let context = self.context()?;
        let theme = unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = theme.obtain_styled_attributes_null_classified(&r::ACTIONBAR, r::ACTION_BAR_STYLE, 0)?;
        // AbsActionBarView uses the defaulting getLayoutDimension overload here.
        // ActionBarContextView's setContentHeight only writes the current height.
        let height = match attributes.get_type(r::ACTIONBAR_HEIGHT)? {
            5 => attributes.get_dimension_pixel_size(r::ACTIONBAR_HEIGHT, 0)?,
            0x10..=0x1f => attributes.get_integer(r::ACTIONBAR_HEIGHT, 0)?,
            _ => 0,
        };
        self.set_height(height);
        attributes.recycle_classified()?;
        let presenter = self.fields().presenter.clone();
        if let Some(presenter) = presenter {
            presenter.on_configuration_changed()?;
        }
        Ok(())
    }

    unsafe fn on_detached_from_window_in_read(&self, _: &ViewReadLoan<'_>) -> Result<()> {
        self.group.on_detached_from_window_super();
        let presenter = self.fields().presenter.clone();
        if let Some(presenter) = presenter { presenter.dismiss_popup_menus()?; }
        Ok(())
    }

    unsafe fn on_measure(&self, width_spec: i32, height_spec: i32) -> Result<()> {
        if MeasureSpec::mode(width_spec) != MeasureSpec::EXACTLY {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &r#"ActionBarContextView can only be used with android:layout_width="match_parent" (or fill_parent)"#.to_utf16_vec())));
        }
        if MeasureSpec::mode(height_spec) == MeasureSpec::UNSPECIFIED {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &r#"ActionBarContextView can only be used with android:layout_height="wrap_content""#.to_utf16_vec())));
        }
        let children = self.children()?;
        let width = MeasureSpec::size(width_spec);
        let height = if children.height > 0 { children.height } else { MeasureSpec::size(height_spec) };
        let [left, top, right, bottom] = self.group.view().padding();
        let mut available = width.wrapping_sub(left).wrapping_sub(right);
        let vertical = top.wrapping_add(bottom);
        let available_height = height.wrapping_sub(vertical);
        let child_height = MeasureSpec::make(available_height, MeasureSpec::AT_MOST);
        if let Some(close) = children.close.as_ref() {
            let [left, _, right, _] = Toolbar::child_margins(close.view());
            available = measure_child(close, available, child_height)?
                .wrapping_sub(left).wrapping_sub(right);
        }
        if let Some(menu) = children.menu.as_ref() {
            if self.contains(&menu.inherited_view())? {
                available = measure_child(&menu.inherited_view().reference()?, available, child_height)?;
            }
        }
        if let Some(title) = children.title.as_ref().filter(|_| children.custom.is_none()) {
            if children.optional {
                title.measure(MeasureSpec::safe_make(width, MeasureSpec::UNSPECIFIED), child_height)?;
                let fits = title.view().measured_width() <= available;
                if fits {
                    available = available.wrapping_sub(title.view().measured_width());
                }
                title.view().set_visibility(if fits { 0 } else { GONE })?;
            } else { measure_child(title, available, child_height)?; }
        }
        if let Some(custom) = children.custom.as_ref() {
            let params = custom.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let (w, h) = params.group_parameters().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?.base().size();
            let spec = |value: i32, space: i32| MeasureSpec::make(
                if value >= 0 { value.min(space) } else { space },
                if value == WRAP_CONTENT { MeasureSpec::AT_MOST } else { MeasureSpec::EXACTLY });
            custom.measure(spec(w, available), spec(h, available_height))?;
        }
        let mut measured_height = height;
        if children.height <= 0 {
            measured_height = 0;
            for index in 0..self.group.child_count() {
                self.group.with_child_at(index, |child| {
                    if let Some(child) = child {
                        measured_height = measured_height.max(child.inherited_view().measured_height().wrapping_add(vertical));
                    }
                    Ok(())
                })?;
            }
        }
        self.group.view().set_measured_dimension(self, width, measured_height)
    }

    unsafe fn on_layout(&self, _: bool, l: i32, t: i32, r: i32, b: i32) -> Result<()> {
        let children = self.children()?;
        let [left, top, right, bottom] = self.group.view().padding();
        let rtl = self.group.view().layout_direction()? == 1;
        let edge = r.wrapping_sub(l).wrapping_sub(right);
        let mut x = if rtl { edge } else { left };
        let height = b.wrapping_sub(t).wrapping_sub(top).wrapping_sub(bottom);
        if let Some(close) = children.close.as_ref().filter(|view| view.view().visibility() != GONE) {
            let [left, _, right, _] = Toolbar::child_margins(close.view());
            let (start, end) = if rtl { (right.wrapping_neg(), left.wrapping_neg()) } else { (left, right) };
            x = x.wrapping_add(start);
            x = x.wrapping_add(place_child(close, x, top, height, rtl)?);
            x = x.wrapping_add(end);
        }
        if let Some(child) = children.custom.as_ref().or_else(||
            children.title.as_ref().filter(|label| label.view().visibility() != GONE)) {
            place_child(child, x, top, height, rtl)?;
        }
        if let Some(menu) = children.menu.as_ref() {
            place_child(&menu.inherited_view().reference()?, if rtl { left } else { edge }, top, height, !rtl)?;
        }
        Ok(())
    }
}

impl ViewGroupLayout for ActionBarContextView {
    fn default_layout_params(&self) -> Result<Option<Arc<dyn LayoutParamsObject>>> {
        Ok(Some(Arc::new(MarginLayoutParams::new(MATCH_PARENT, WRAP_CONTENT))))
    }

    unsafe fn generate_layout_params(&self, parser: &mut XmlResourceParser) -> Result<Arc<dyn LayoutParamsObject>> {
        Ok(Arc::new(MarginLayoutParams::new_xml(self.context()?.as_ref(), parser)?))
    }

    fn on_view_removed(&self, _: &Arc<dyn ViewObject>, _: Option<&ViewReference>,
        _: Option<&ViewReference>) -> Result<()> { Ok(()) }

    fn check_layout_params(&self, _: &Arc<dyn LayoutParamsObject>) -> Result<bool> {
        Ok(true)
    }

    fn copy_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<Arc<dyn LayoutParamsObject>> {
        Ok(Arc::new(LayoutParams::copy_of(params.base())))
    }
}
