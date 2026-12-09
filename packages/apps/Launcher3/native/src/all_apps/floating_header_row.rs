// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original finite FloatingHeaderRow interface on the SAME inflated Views.
//! Arrays are original VM-array lowering, including mFixedRows/mAllRows aliasing.
use crate::appprediction::{prediction_row_view::PredictionRowView, apps_divider_view::AppsDividerView};
use native_handler_runtime::{CallbackFailure, Looper, LooperError};
use native_view_client::{OwnedView, ViewMember, ViewOwner, ViewResult, ViewWeak};
use std::rc::Rc;
use super::floating_header_view::FloatingHeaderView;

#[derive(Clone)]
pub enum FloatingHeaderRow {
    Prediction(ViewMember<PredictionRowView>),
    Divider(ViewMember<AppsDividerView>),
}

pub type Rows = Rc<Vec<FloatingHeaderRow>>;

impl FloatingHeaderRow {
    pub fn from_result(value: ViewResult) -> Result<Option<Self>, CallbackFailure> {
        if let Some(view) = crate::appprediction::prediction_row_view::CLASS.borrow(&value)? {
            return Ok(Some(Self::Prediction(view.member())));
        }
        if let Some(view) = crate::appprediction::apps_divider_view::CLASS.borrow(&value)? {
            return Ok(Some(Self::Divider(view.member())));
        }
        Ok(None)
    }

    pub unsafe fn setup(&self, parent: &ViewMember<FloatingHeaderView>, rows: &Rows,
        tabs_hidden: bool) -> Result<(), CallbackFailure> {
        match self {
            Self::Prediction(row) => acquire(row)?.fields().setup(parent, rows, tabs_hidden),
            Self::Divider(row) => {
                let view = acquire(row)?;
                unsafe { view.fields().setup_in_source(view.result(), parent, rows, tabs_hidden) }
            }
        }
    }

    pub fn expected_height(&self) -> Result<i32, CallbackFailure> {
        match self {
            Self::Prediction(row) => {
                let view = acquire(row)?;
                view.fields().expected_height_in_source(view.view())
            }
            Self::Divider(row) => {
                let view = acquire(row)?;
                view.fields().expected_height_in_source(view.view())
            }
        }
    }

    pub fn should_draw(&self) -> Result<bool, CallbackFailure> {
        match self {
            Self::Prediction(row) => {
                let view = acquire(row)?;
                view.fields().should_draw_in_source(view.view())
            }
            Self::Divider(row) => Ok(acquire(row)?.fields().should_draw()),
        }
    }

    pub fn has_visible_content(&self) -> Result<bool, CallbackFailure> {
        match self {
            Self::Prediction(row) => Ok(acquire(row)?.fields().has_visible_content()),
            Self::Divider(_) => Ok(false),
        }
    }

    pub fn set_vertical_scroll(&self, scroll: i32, out: bool) -> Result<(), CallbackFailure> {
        match self {
            Self::Prediction(row) => {
                let view = acquire(row)?;
                view.fields().set_vertical_scroll_in_source(view.result(), scroll, out)
            }
            Self::Divider(row) => {
                let view = acquire(row)?;
                view.fields().set_vertical_scroll_in_source(view.view(), scroll, out)
            }
        }
    }

    pub fn same_divider(&self, divider: &ViewWeak<AppsDividerView>) -> bool {
        matches!(self, Self::Divider(row) if row.identity() == divider.identity())
    }
}

/// The header can use its actual UI Looper before attachment and during layout.
fn acquire<T>(row: &ViewMember<T>) -> Result<OwnedView<T>, CallbackFailure> {
    let queue = Looper::current_queue().ok_or_else(|| CallbackFailure::new(LooperError::WrongThread))?;
    row.acquire(&ViewOwner::on_queue(&queue)?)
}
