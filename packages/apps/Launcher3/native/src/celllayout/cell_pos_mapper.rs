// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CellPosMapper and its selected TwoPanelCellPosMapper declaration.
//! The mapping is APP model/presenter data, not another grid or UI authority.
use crate::model::data::item_info::ItemInfo;
use crate::launcher_settings::CONTAINER_DESKTOP;
use once_cell::sync::OnceCell;
use std::sync::Arc;

pub struct CellPosMapperClassFields { default: OnceCell<Arc<CellPosMapper>> }
impl CellPosMapperClassFields {
    pub fn new() -> Self { Self { default: OnceCell::new() } }
    pub fn default_mapper(&self) -> Arc<CellPosMapper> {
        self.default.get_or_init(|| Arc::new(CellPosMapper::Default)).clone()
    }
}
pub enum CellPosMapper { Default, TwoPanel { column_count: i32 } }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPos { pub cell_x: i32, pub cell_y: i32, pub screen_id: i32 }
impl CellPos {
    pub fn hash_code(self) -> i32 {
        1_i32.wrapping_mul(31).wrapping_add(self.cell_x)
            .wrapping_mul(31).wrapping_add(self.cell_y)
            .wrapping_mul(31).wrapping_add(self.screen_id)
    }
}
impl CellPosMapper {
    pub fn two_panel(column_count: i32) -> Arc<Self> { Arc::new(Self::TwoPanel { column_count }) }
    pub fn map_model_to_presenter(&self, info: &ItemInfo) -> CellPos {
        if let Self::TwoPanel { column_count } = self {
            if info.container == CONTAINER_DESKTOP && info.screen_id % 2 != 0 {
                return CellPos { cell_x: info.cell_x.wrapping_add(*column_count),
                    cell_y: info.cell_y, screen_id: info.screen_id.wrapping_sub(1) };
            }
        }
        CellPos { cell_x: info.cell_x, cell_y: info.cell_y, screen_id: info.screen_id }
    }
    pub fn map_presenter_to_model(&self, x: i32, y: i32, screen: i32, container: i32) -> CellPos {
        if let Self::TwoPanel { column_count } = self {
            if container == CONTAINER_DESKTOP && screen % 2 == 0 && x >= *column_count {
                return CellPos { cell_x: x.wrapping_sub(*column_count), cell_y: y,
                    screen_id: screen.wrapping_add(1) };
            }
        }
        CellPos { cell_x: x, cell_y: y, screen_id: screen }
    }
}
