// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CalendarProvider2 immutable column mappings consumed by the selected
//! explicit projections. This is metadata, not a replacement Map/SQL authority.
use crate::error::text;
pub(crate) type Projection = Vec<(Vec<u16>, Vec<u16>)>;
fn columns(names: &[&str]) -> Projection {
    names.iter().map(|name| (text(name), text(name))).collect()
}
fn put(map: &mut Projection, key: &str, value: &str) {
    let key = text(key);
    if let Some(entry) = map.iter_mut().find(|entry| entry.0 == key) { entry.1 = text(value); }
    else { map.push((key, text(value))); }
}
fn calendar_columns(map: &mut Projection) {
    for name in ["calendar_color", "calendar_color_index", "calendar_access_level", "visible",
        "calendar_timezone", "ownerAccount", "calendar_displayName", "allowedReminders",
        "allowedAttendeeTypes", "allowedAvailability", "maxReminders", "canOrganizerRespond",
        "canModifyTimeZone"] { put(map, name, name); }
    put(map, "isPrimary", "COALESCE(isPrimary, ownerAccount = account_name) AS isPrimary");
}
pub(crate) fn calendars() -> Projection {
    let mut map = columns(&["_id", "account_name", "account_type", "_sync_id", "dirty", "mutators",
        "name", "calendar_displayName", "calendar_color", "calendar_color_index", "calendar_access_level",
        "visible", "sync_events", "calendar_location", "calendar_timezone", "ownerAccount", "isPrimary",
        "canOrganizerRespond", "canModifyTimeZone", "canPartiallyUpdate", "maxReminders",
        "allowedReminders", "allowedAvailability", "allowedAttendeeTypes", "deleted"]);
    put(&mut map, "isPrimary", "COALESCE(isPrimary, ownerAccount = account_name) AS isPrimary");
    for index in 1..=10 { let name = format!("cal_sync{index}"); put(&mut map, &name, &name); }
    map
}
fn shared_events() -> Projection {
    columns(&["account_name", "account_type", "title", "eventLocation", "description", "eventStatus",
        "eventColor", "eventColor_index", "selfAttendeeStatus", "dtstart", "dtend", "eventTimezone",
        "eventEndTimezone", "duration", "allDay", "accessLevel", "availability", "hasAlarm",
        "hasExtendedProperties", "rrule", "rdate", "exrule", "exdate", "original_sync_id", "original_id",
        "originalInstanceTime", "originalAllDay", "lastDate", "hasAttendeeData", "calendar_id",
        "guestsCanInviteOthers", "guestsCanModify", "guestsCanSeeGuests", "organizer", "isOrganizer",
        "customAppPackage", "customAppUri", "uid2445", "deleted", "_sync_id"])
}
pub(crate) fn events() -> Projection {
    let mut map = shared_events(); calendar_columns(&mut map);
    put(&mut map, "displayColor", "displayColor");
    put(&mut map, "_id", "_id");
    for index in 1..=10 {
        let name = format!("sync_data{index}"); put(&mut map, &name, &name);
        let name = format!("cal_sync{index}"); put(&mut map, &name, &name);
    }
    for name in ["dirty", "mutators", "lastSynced"] { put(&mut map, name, name); }
    map
}
pub(crate) fn instances() -> Projection {
    // Original copy occurs BEFORE events-only sync/dirty fields are appended.
    let mut map = shared_events(); calendar_columns(&mut map);
    put(&mut map, "displayColor", "displayColor");
    for (key, value) in [("deleted", "Events.deleted as deleted"), ("begin", "begin"), ("end", "end"),
        ("event_id", "Instances.event_id AS event_id"), ("_id", "Instances._id AS _id"),
        ("startDay", "startDay"), ("endDay", "endDay"), ("startMinute", "startMinute"),
        ("endMinute", "endMinute")] { put(&mut map, key, value); }
    map
}
pub(crate) fn attendees() -> Projection {
    // Original copy precedes adding Calendar columns to the Events map.
    let mut map = shared_events();
    for (key, value) in [("event_id", "event_id"), ("_id", "Attendees._id AS _id"),
        ("attendeeName", "attendeeName"), ("attendeeEmail", "attendeeEmail"),
        ("attendeeStatus", "attendeeStatus"), ("attendeeRelationship", "attendeeRelationship"),
        ("attendeeType", "attendeeType"), ("attendeeIdentity", "attendeeIdentity"),
        ("attendeeIdNamespace", "attendeeIdNamespace"), ("deleted", "Events.deleted AS deleted"),
        ("_sync_id", "Events._sync_id AS _sync_id")] { put(&mut map, key, value); }
    map
}
pub(crate) fn views(map: &Projection) -> Vec<(Option<&[u16]>, Option<&[u16]>)> {
    map.iter().map(|(key, value)| (Some(key.as_slice()), Some(value.as_slice()))).collect()
}
