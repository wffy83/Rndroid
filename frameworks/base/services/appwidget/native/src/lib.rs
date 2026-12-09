// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppWidgetService's actual constructor, startup and selected query/restore/
//! notify/save/unlock path. One service owns the live graph and AtomicFile state.
mod service_state;
mod service_impl;
mod constructor_fields;
mod startup;
mod provider_info_parser;
mod provider_info_xml;
mod provider_notifications;
mod state_file;
mod user_unlocked;
mod lifecycle;
mod host_listening;
mod widget_deletion;
pub use lifecycle::AppWidgetService;
pub(crate) use service_impl::AppWidgetServiceImpl;
