// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original calendar-common static library consumed by CalendarProvider's Instances owner.
/// Original checked/private exception transport.
pub mod error;
/// Original Duration parser and its integer-width arithmetic.
pub mod duration;
/// Original EventRecurrence fields and RRULE parser.
pub mod event_recurrence;
/// Original Time facade over the shared Java-class owners.
pub mod time;
/// Original RRULE/RDATE/exclusion initialization.
pub mod recurrence_set;
/// Original recurrence expansion/filter/normalization algorithm.
pub mod recurrence_processor;
