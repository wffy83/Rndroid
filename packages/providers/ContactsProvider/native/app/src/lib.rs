// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ContactsProvider APP image and its six selected Provider classes.
//! Shared Android state/engines are accessed through their actual SDK owners.
mod abstract_provider;
mod account_queries;
mod account_with_data_set;
mod call_composer_location;
mod call_log_copy;
mod call_log_database;
mod call_log_insertion;
mod call_log_provider;
mod call_log_query;
mod call_log_schema;
mod call_log_sync;
mod contact_locale_utils;
mod contacts_accounts;
mod contacts_aggregation;
mod contacts_database;
mod contacts_directories;
mod contacts_initialization;
mod contacts_locale;
mod contacts_permissions;
mod contacts_photo_cleanup;
mod contacts_properties;
mod contacts_provider;
mod contacts_search;
mod contacts_status;
mod contacts_table_util;
mod contacts_tables;
mod contacts_tasks;
mod contacts_triggers;
mod contacts_views;
mod country_monitor;
mod data_row_handlers;
mod database_creation_time;
mod database_ids;
mod database_on_open;
mod deleted_contacts;
mod dump_file;
mod fast_scrolling_index_cache;
mod image;
mod locale_set;
mod locale_values;
mod maintenance;
mod package_monitor;
mod phone_account_migration;
mod photo_dimensions;
mod photo_store;
mod property_utils;
mod provider_policy;
mod resource_ids;
mod selection_builder;
mod task_scheduler;
mod voicemail_cleanup;
mod voicemail_permissions;
mod voicemail_provider;

use native_application_abi::image::Component;
