// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native source of the original androidx.recyclerview:recyclerview library.
//! It is linked into its original APP product, never moved into Framework.
pub mod batching_list_update_callback;
pub mod diff_util;
pub mod adapter_data_observable;
pub mod accessibility_delegate;
pub mod adapter_helper;
pub mod state;
pub mod view_holder;
mod holder_list;
pub mod recycled_view_pool;
pub mod recycler;
pub mod recycler_view;
mod recycler_view_children;
mod recycler_view_layout;
mod recycler_view_control;
mod recycler_view_updates;
pub mod gap_worker;
pub mod view_info_store;
pub mod child_helper;
pub mod adapter;
pub mod layout_params;
pub mod span_size_lookup;
pub mod grid_borders;
pub mod item_decoration;
pub mod scroll_listener;
pub mod layout_measure;
pub mod layout_manager;
pub mod grid_layout_manager;
pub mod linear_layout_manager;
pub mod default_item_animator;
pub mod edge_effect_factory;
