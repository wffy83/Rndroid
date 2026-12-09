// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CalendarProvider2's selected NMS/CalendarTracker query paths. SQL construction,
//! compatibility lookup, Uri matching and live Cursor ownership remain Framework APIs.
use crate::{calendar_cache::TIMEZONE_TYPE_HOME, error::{text, Error, Result},
    projections, provider::CalendarProvider2};
use native_database_cursor_client::Cursor;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, QueryBuilder};
use native_uri_client::{Uri, UriMatcher};
use once_cell::sync::Lazy;

static MATCHER: Lazy<std::result::Result<UriMatcher, CallbackFailure>> = Lazy::new(|| {
    let mut matcher = UriMatcher::new(-1);
    // Same UriMatcher metadata, including recognized but unissued API paths; those
    // must not be mistaken for the original unknown-URL IllegalArgumentException.
    for (path, code) in [
        ("instances/when/*/*", 3), ("instances/whenbyday/*/*", 15),
        ("instances/search/*/*/*", 26), ("instances/searchbyday/*/*/*", 27),
        ("instances/groupbyday/*/*", 20), ("events", 1), ("events/#", 2),
        ("event_entities", 18), ("event_entities/#", 19),
        ("calendars", 4), ("calendars/#", 5), ("calendar_entities", 24),
        ("calendar_entities/#", 25), ("attendees", 6), ("attendees/#", 7),
        ("reminders", 8), ("reminders/#", 9), ("extendedproperties", 10),
        ("extendedproperties/#", 11), ("calendar_alerts", 12),
        ("calendar_alerts/#", 13), ("calendar_alerts/by_instance", 14),
        ("syncstate", 16), ("syncstate/#", 17), ("schedule_alarms_remove", 22),
        ("time/#", 23), ("time", 23), ("properties", 28),
        ("exception/#", 29), ("exception/#/#", 30), ("emma", 31), ("colors", 32),
        ("enterprise/events", 33), ("enterprise/events/#", 34),
        ("enterprise/calendars", 35), ("enterprise/calendars/#", 36),
        ("enterprise/instances/when/*/*", 37),
        ("enterprise/instances/whenbyday/*/*", 38),
        ("enterprise/instances/search/*/*/*", 39),
        ("enterprise/instances/searchbyday/*/*/*", 40),
    ] { matcher.add_uri(Some(&text("com.android.calendar")), Some(&text(path)), code)?; }
    Ok(matcher)
});

fn unissued(message: &'static str) -> Error {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)).into()
}
fn illegal(prefix: &str, value: &[u16]) -> Error {
    let mut message = text(prefix); message.extend_from_slice(value);
    native_throwable_sdk::illegal_argument_message(Some(&message)).into()
}
fn bound(value: &[u16], label: &str) -> Result<i64> {
    match native_long_client::parse_radix(Some(value), 10) {
        Ok(value) => Ok(value),
        Err(native_long_client::ParseLongError::Allocation) =>
            Err(native_throwable_sdk::out_of_memory_failure().into()),
        Err(native_long_client::ParseLongError::NumberFormat(message)) => {
            let original = native_throwable_sdk::number_format_message(Some(&message));
            if native_throwable_sdk::has_catch_membership(&original,
                native_throwable_sdk::CatchMembership::NumberFormat) {
                Err(illegal(label, value))
            } else { Err(original.into()) }
        }
    }
}
impl CalendarProvider2 {
    pub(crate) fn get_type(&self, uri: &Uri) -> Result<Option<Vec<u16>>> {
        let code = MATCHER.as_ref().map_err(Clone::clone)?.matches(uri)?;
        let value = match code {
            1 => "vnd.android.cursor.dir/event", 2 => "vnd.android.cursor.item/event",
            8 => "vnd.android.cursor.dir/reminder", 9 => "vnd.android.cursor.item/reminder",
            12 => "vnd.android.cursor.dir/calendar-alert",
            14 => "vnd.android.cursor.dir/calendar-alert-by-instance",
            13 => "vnd.android.cursor.item/calendar-alert",
            3 | 15 | 20 => "vnd.android.cursor.dir/event-instance",
            23 => "time/epoch", 28 => "vnd.android.cursor.dir/property",
            _ => return Err(illegal("Unknown URL ", &uri.spelling()?)),
        };
        Ok(Some(text(value)))
    }
    pub(crate) fn is_home_timezone(&self) -> Result<bool> {
        Ok(self.cache()?.read_timezone_type()?.as_deref() == Some(text(TIMEZONE_TYPE_HOME).as_slice()))
    }
    pub(crate) fn query_internal(&self, uri: &Uri, projection: Option<&[Option<Vec<u16>>]>,
        selection: Option<&[u16]>, arguments: Option<&[Option<Vec<u16>>]>, order: Option<&[u16]>,
        uid: i32) -> Result<Option<Cursor>> {
        if native_log_output::is_loggable("CalendarProvider2", 2) {
            let mut message = text("query uri - "); message.extend(uri.spelling()?);
            native_log_output::verbose_nullable(native_log_output::MAIN,
                Some(&text("CalendarProvider2")), Some(&message))?;
        }
        let parameters = uri.query_parameter_names()?;
        for name in &parameters {
            if !["caller_is_syncadapter", "account_name", "account_type"].iter()
                .any(|allowed| name == &text(allowed)) {
                return Err(illegal("Invalid URI parameter: ", name));
            }
        }
        let database = self.helper()?.readable()?;
        let mut builder = QueryBuilder::new()?;
        if native_compat_changes_client::is_change_enabled_by_uid(143_231_523, uid)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)? {
            builder.set_strict(true);
        }
        let segments = uri.path_segments()?;
        let code = MATCHER.as_ref().map_err(Clone::clone)?.matches(uri)?;
        // Classification reuses only the already-evaluated original matcher result.
        // Do not parse/print a URI or perform another owner call for diagnostics.
        let operation = match code {
            3 | 15 => "instances", 4 | 24 | 5 | 25 => "calendars",
            6 | 7 => "attendees", _ => "other",
        };
        crate::diagnostic(|| format!("query.selected.enter provider_local={:p} op={operation}", self));
        let result: Result<Option<Cursor>> = (|| {
        // The actual NMS selected URIs have no query parameters and supply explicit
        // projections. Do not substitute Uri.getQueryParameter for Calendar's distinct
        // QueryParameterUtils parser, or invent a HashMap default projection order.
        if !parameters.is_empty() {
            return Err(unissued("Calendar QueryParameterUtils positive parameters are not issued by the selected NMS queries"));
        }
        if projection.map_or(true, |value| value.is_empty()) {
            return Err(unissued("Calendar null/empty default HashMap projection is not issued by the selected NMS queries"));
        }
        let mut owned_arguments = arguments.map(<[Option<Vec<u16>>]>::to_vec);
        let map = match code {
            4 | 24 | 5 | 25 => {
                builder.set_tables(Some(&text("Calendars")));
                let map = projections::calendars();
                builder.set_projection_map(Some(&projections::views(&map)));
                if code == 5 || code == 25 {
                    owned_arguments.get_or_insert_with(Vec::new).insert(0, Some(segments[1].clone()));
                    builder.append_where(Some(&text("_id=?")))?;
                }
                map
            }
            6 | 7 => {
                builder.set_tables(Some(&text("Attendees, Events, Calendars")));
                let map = projections::attendees();
                builder.set_projection_map(Some(&projections::views(&map)));
                let prefix = if code == 7 {
                    owned_arguments.get_or_insert_with(Vec::new).insert(0, Some(segments[1].clone()));
                    "Attendees._id=? AND "
                } else { "" };
                builder.append_where(Some(&text(&format!("{prefix}Events._id=Attendees.event_id AND Events.calendar_id=Calendars._id"))))?;
                map
            }
            3 | 15 => {
                let begin = bound(&segments[2], "Cannot parse begin ")?;
                let end = bound(&segments[3], "Cannot parse end ")?;
                let timezone = self.cache()?.read_timezone_instances()?;
                let home = self.is_home_timezone()?;
                return self.handle_instance_query(&mut builder, InstanceQuery {
                    begin, end, projection, selection, arguments, order,
                    by_day: code == 15, force: false, timezone: timezone.as_deref(), home });
            }
            -1 => return Err(illegal("Unknown URL ", &uri.spelling()?)),
            _ => return Err(unissued("Calendar recognized query API outside the selected NMS/CalendarTracker paths is not implemented")),
        };
        let _map = map; // The builder already owns its original projection map values.
        self.query_database(&mut builder, &database, projection, selection, owned_arguments.as_deref(), order)
        })();
        crate::diagnostic(|| match &result {
            Ok(Some(cursor)) => format!("query.selected.return provider_local={:p} op={operation} result=nonnull cursor_local={:p}",
                self, cursor.as_c_reference().data),
            Ok(None) => format!("query.selected.return provider_local={:p} op={operation} result=null", self),
            Err(_) => format!("query.selected.return provider_local={:p} op={operation} result=error", self),
        });
        result
    }
    pub(crate) fn handle_instance_query(&self, builder: &mut QueryBuilder, input: InstanceQuery<'_>)
        -> Result<Option<Cursor>> {
        let database = std::sync::Arc::new(self.helper()?.writable()?);
        self.set_database(database.clone());
        builder.set_tables(Some(&text("Instances INNER JOIN view_events AS Events ON (Instances.event_id=Events._id)")));
        let map = projections::instances();
        builder.set_projection_map(Some(&projections::views(&map)));
        let events = projections::events();
        let events = projections::views(&events);
        let (begin, end) = if input.by_day {
            let time = native_calendar_common::time::Time::new(input.timezone)?;
            (time.set_julian_day(input.begin as i32)?,
                time.set_julian_day((input.end as i32).wrapping_add(1))?)
        } else { (input.begin, input.end) };
        self.range()?.acquire(&database, (begin, end), (true, input.force, input.home),
            input.timezone, &events)?;
        builder.append_where(Some(&text(if input.by_day { "startDay<=? AND endDay>=?" }
            else { "begin<=? AND end>=?" })))?;
        let mut arguments = vec![Some(text(&input.end.to_string())), Some(text(&input.begin.to_string()))];
        if let Some(original) = input.arguments { arguments.extend_from_slice(original); }
        // Original handleInstanceQuery returns qb.query directly. Ordinary query's
        // _count map, verbose SQL and notification registration are not on this path.
        let projection = input.projection.map(|p| p.iter().map(Option::as_deref).collect::<Vec<_>>());
        let arguments = arguments.iter().map(Option::as_deref).collect::<Vec<_>>();
        Ok(builder.query(Some(&database), projection.as_deref(), input.selection,
            Some(&arguments), input.order)?)
    }
    fn query_database(&self, builder: &mut QueryBuilder, database: &Database,
        projection: Option<&[Option<Vec<u16>>]>, selection: Option<&[u16]>,
        arguments: Option<&[Option<Vec<u16>>]>, order: Option<&[u16]>) -> Result<Option<Cursor>> {
        if projection.map_or(false, |p| p.len() == 1 && p[0].as_deref() == Some(text("_count").as_slice())) {
            builder.set_projection_map(Some(&[(Some(text("_count").as_slice()),
                Some(text("COUNT(*) AS _count").as_slice()))]));
        }
        if native_log_output::is_loggable("CalendarProvider2", 2) {
            let mut message = text("query sql - projection: ");
            append_array(&mut message, projection);
            message.extend(text(" selection: ")); append_nullable(&mut message, selection);
            message.extend(text(" selectionArgs: ")); append_array(&mut message, arguments);
            message.extend(text(" sortOrder: ")); append_nullable(&mut message, order);
            message.extend(text(" groupBy: null limit: null"));
            native_log_output::verbose_nullable(native_log_output::MAIN,
                Some(&text("CalendarProvider2")), Some(&message))?;
        }
        let projection = projection.map(|p| p.iter().map(Option::as_deref).collect::<Vec<_>>());
        let arguments = arguments.map(|p| p.iter().map(Option::as_deref).collect::<Vec<_>>());
        let cursor = builder.query(Some(database), projection.as_deref(), selection, arguments.as_deref(), order)?;
        if let Some(cursor) = &cursor {
            let uri = Uri::parse(Some(&text("content://com.android.calendar/events")))?;
            self.resolver()?.set_cursor_notification_uri(cursor, &uri)?;
        }
        Ok(cursor)
    }
}
/// One original handleInstanceQuery invocation's arguments; no state/readiness is added.
pub(crate) struct InstanceQuery<'a> {
    pub(crate) begin: i64, pub(crate) end: i64,
    pub(crate) projection: Option<&'a [Option<Vec<u16>>]>,
    pub(crate) selection: Option<&'a [u16]>,
    pub(crate) arguments: Option<&'a [Option<Vec<u16>>]>,
    pub(crate) order: Option<&'a [u16]>, pub(crate) by_day: bool,
    pub(crate) force: bool, pub(crate) timezone: Option<&'a [u16]>, pub(crate) home: bool,
}
fn append_nullable(output: &mut Vec<u16>, value: Option<&[u16]>) {
    output.extend_from_slice(value.unwrap_or(&[110, 117, 108, 108]));
}
fn append_array(output: &mut Vec<u16>, values: Option<&[Option<Vec<u16>>]>) {
    let Some(values) = values else { output.extend(text("null")); return; };
    output.push(u16::from(b'['));
    for (index, value) in values.iter().enumerate() {
        if index != 0 { output.extend(text(", ")); }
        append_nullable(output, value.as_deref());
    }
    output.push(u16::from(b']'));
}
