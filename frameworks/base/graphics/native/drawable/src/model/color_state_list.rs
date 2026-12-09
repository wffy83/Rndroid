// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ColorStateListDrawable's own state and per-instance ColorDrawable, not DrawableWrapper.
use super::*;

#[derive(Clone, Debug)]
pub(crate) struct State {
    pub(crate) color: Option<ColorStateList>,
    pub(crate) tint: Option<ColorStateList>,
    pub(crate) alpha: i32,
    pub(crate) blend_mode: i32,
    pub(crate) changing_configurations: u32,
}
impl Default for State {
    fn default() -> Self {
        Self {
            color: None,
            tint: None,
            alpha: -1,
            blend_mode: 5,
            changing_configurations: 0,
        }
    }
}
impl State {
    pub(crate) fn configurations(&self) -> u32 {
        self.changing_configurations
            | self
                .color
                .as_ref()
                .map_or(0, ColorStateList::changing_configurations)
            | self
                .tint
                .as_ref()
                .map_or(0, ColorStateList::changing_configurations)
    }
    pub(crate) fn can_apply_theme(&self) -> bool {
        self.color
            .as_ref()
            .map_or(false, ColorStateList::can_apply_theme)
            || self
                .tint
                .as_ref()
                .map_or(false, ColorStateList::can_apply_theme)
    }
    pub(crate) fn is_stateful(&self) -> Result<bool, DrawableError> {
        Ok(self.color
            .as_ref()
            .map_or(Ok(false), ColorStateList::is_stateful)?
            || self
                .tint
                .as_ref()
                .map_or(Ok(false), ColorStateList::is_stateful)?)
    }
}

impl DrawableInstance {
    pub(crate) fn color_list_apply_theme(&mut self, theme: super::super::DrawableThemeRef<'_>)
        -> Result<(), DrawableError> {
        let state = self.color_list_state();
        let color = state.lock().unwrap().color.clone();
        if let Some(color) = color {
            state.lock().unwrap().color = Some(theme.obtain_color(&color)?);
            self.color_list_on_state_change()?;
        }
        let tint = state.lock().unwrap().tint.clone();
        if let Some(tint) = tint {
            state.lock().unwrap().tint = Some(theme.obtain_color(&tint)?);
            // This existing ColorDrawable Paint/filter consumer is not migrated by the
            // Vector work-badge path. Keep its failure explicit after the original state write.
            return Err(DrawableError::Invalid(
                "ColorStateListDrawable child tint receiver is not attached".to_owned()));
        }
        Ok(())
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn from_color_state_list(
        color: ColorStateList,
        authority: Arc<DrawableResourceAuthority>,
        uptime: u64,
    ) -> Result<Self, DrawableError> {
        // Public constructor initializes an empty state and child before assigning the list.
        let constant = Arc::new(super::super::inflate::simple_constant(
            DrawableKind::ColorStateList(Arc::new(Mutex::new(State::default()))),
            -1,
            -1,
        ));
        let mut instance = Self::construct(constant, authority, uptime, None)?;
        instance.color_list_state().lock().unwrap().color = Some(color);
        instance.color_list_on_state_change()?;
        Ok(instance)
    }

    fn color_list_state(&self) -> Arc<Mutex<State>> {
        let DrawableKind::ColorStateList(state) = &self.constant.kind else { unreachable!() };
        state.clone()
    }

    pub(crate) fn color_list_initialize(&mut self, uptime: u64) -> Result<(), DrawableError> {
        let DrawableKind::ColorStateList(state) = &self.constant.kind else { return Ok(()) };
        let state = state.lock().unwrap().clone();
        let constant = Arc::new(super::super::inflate::simple_constant(
            DrawableKind::Color(Arc::new(Mutex::new(ColorState::new(0)))),
            -1,
            -1,
        ));
        let mut child = Self::construct(constant, self.resource_authority()?.clone(), uptime, None)?;
        child.set_callback(Some(self.callback.clone()));
        // No tint/blend setter is reached by the admitted null-theme constructor. Do not
        // pretend metadata-only ColorDrawable tint is its original Paint/filter path.
        if state.tint.is_some() || state.blend_mode != 5 {
            return Err(DrawableError::Invalid(
                "ColorStateListDrawable nondefault child tint/blend construction is not attached"
                    .to_owned(),
            ));
        }
        self.color_list_child = Some(Box::new(child));
        self.color_list_on_state_change()?;
        Ok(())
    }

    pub(crate) fn color_list_on_state_change(&mut self) -> Result<bool, DrawableError> {
        let state = self.color_list_state().lock().unwrap().clone();
        let Some(colors) = state.color else { return Ok(false) };
        let mut color = colors.get_color_for_state(self.state_values().as_deref(), colors.default_color())?;
        if state.alpha != -1 {
            color = (color & 0x00ff_ffff) | ((state.alpha.clamp(0, 255) as u32) << 24);
        }
        let child = self.color_list_child.as_mut().unwrap();
        // ColorDrawable.getColor returns mUseColor, not mBaseColor.
        let old = match &child.constant.kind {
            DrawableKind::Color(state) => state.lock().unwrap().use_color,
            _ => unreachable!(),
        };
        if color != old {
            child.set_color(color)?;
            child.set_state_reference(self.state.clone())?;
            Ok(true)
        } else {
            child.set_state_reference(self.state.clone())
        }
    }

    pub(crate) fn color_list_set_alpha(&mut self, alpha: u8) -> Result<bool, DrawableError> {
        self.color_list_state().lock().unwrap().alpha = i32::from(alpha);
        self.color_list_on_state_change()
    }

    pub(crate) fn color_list_constant_state(&self) -> Arc<DrawableConstantState> {
        let shared = self.color_list_state();
        let mut state = shared.lock().unwrap();
        let configurations = self.resource_configurations | state.configurations();
        let own = configurations & !state.configurations();
        state.changing_configurations |= own;
        self.constant.clone()
    }

    pub(crate) fn color_list_mutate(&mut self) {
        if self.mutated {
            return;
        }
        let state = self.color_list_state().lock().unwrap().clone();
        let mut constant = (*self.constant).clone();
        constant.kind = DrawableKind::ColorStateList(Arc::new(Mutex::new(state)));
        self.constant = Arc::new(constant);
        // Original mutate does not mutate or replace mColorDrawable.
        self.mutated = true;
    }
}
