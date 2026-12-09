// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CalendarDatabaseHelper's schema 601, in the original Calendar APP owner.
//! SQL is executed one statement at a time by its same SQLiteOpenHelper transaction.

pub(crate) const DATABASE_NAME: &str = "calendar.db";
pub(crate) const DATABASE_VERSION: i32 = 601;
/// Original Calendar APP table names; no additional database or table namespace.
pub mod tables {
    /// Calendar rows.
    pub const CALENDARS: &str = "Calendars";
    /// Event rows.
    pub const EVENTS: &str = "Events";
    /// Original RFC2445 raw event times.
    pub const EVENTS_RAW_TIMES: &str = "EventsRawTimes";
    /// Expanded instances.
    pub const INSTANCES: &str = "Instances";
    /// Event attendees.
    pub const ATTENDEES: &str = "Attendees";
    /// Event reminders.
    pub const REMINDERS: &str = "Reminders";
    /// Fired calendar alerts.
    pub const CALENDAR_ALERTS: &str = "CalendarAlerts";
    /// Event extended properties.
    pub const EXTENDED_PROPERTIES: &str = "ExtendedProperties";
    /// Expansion range and timezone metadata.
    pub const CALENDAR_META_DATA: &str = "CalendarMetaData";
    /// Persistent CalendarCache rows.
    pub const CALENDAR_CACHE: &str = "CalendarCache";
    /// Original android-common SyncState table name.
    pub const SYNC_STATE: &str = "_sync_state";
    /// Original android-common SyncState metadata table name.
    pub const SYNC_STATE_META: &str = "_sync_state_metadata";
    /// Per-account color palettes.
    pub const COLORS: &str = "Colors";
}
/// Original Calendar APP SQL views.
pub mod views {
    /// Event/Calendar joined view.
    pub const EVENTS: &str = "view_events";
}

pub(crate) const CREATE_COLORS: &str = concat!(
    "CREATE TABLE Colors (_id INTEGER PRIMARY KEY,account_name TEXT NOT NULL,",
    "account_type TEXT NOT NULL,data TEXT,color_type INTEGER NOT NULL,",
    "color_index TEXT NOT NULL,color INTEGER NOT NULL);");

pub(crate) const CREATE_CALENDARS: &str = concat!(
    "CREATE TABLE Calendars (_id INTEGER PRIMARY KEY,account_name TEXT,account_type TEXT,",
    "_sync_id TEXT,dirty INTEGER,mutators TEXT,name TEXT,calendar_displayName TEXT,",
    "calendar_color INTEGER,calendar_color_index TEXT,calendar_access_level INTEGER,",
    "visible INTEGER NOT NULL DEFAULT 1,sync_events INTEGER NOT NULL DEFAULT 0,",
    "calendar_location TEXT,calendar_timezone TEXT,ownerAccount TEXT, isPrimary INTEGER, ",
    "canOrganizerRespond INTEGER NOT NULL DEFAULT 1,canModifyTimeZone INTEGER DEFAULT 1,",
    "canPartiallyUpdate INTEGER DEFAULT 0,maxReminders INTEGER DEFAULT 5,",
    "allowedReminders TEXT DEFAULT '0,1',allowedAvailability TEXT DEFAULT '0,1',",
    "allowedAttendeeTypes TEXT DEFAULT '0,1,2',deleted INTEGER NOT NULL DEFAULT 0,",
    "cal_sync1 TEXT,cal_sync2 TEXT,cal_sync3 TEXT,cal_sync4 TEXT,cal_sync5 TEXT,",
    "cal_sync6 TEXT,cal_sync7 TEXT,cal_sync8 TEXT,cal_sync9 TEXT,cal_sync10 TEXT);");

pub(crate) const CALENDAR_CLEANUP: &str = concat!(
    "CREATE TRIGGER calendar_cleanup DELETE ON Calendars BEGIN ",
    "DELETE FROM Events WHERE calendar_id=old._id;END");

pub(crate) const CREATE_EVENTS: &str = concat!(
    "CREATE TABLE Events (_id INTEGER PRIMARY KEY AUTOINCREMENT,_sync_id TEXT,dirty INTEGER,",
    "mutators TEXT,lastSynced INTEGER DEFAULT 0,calendar_id INTEGER NOT NULL,title TEXT,",
    "eventLocation TEXT,description TEXT,eventColor INTEGER,eventColor_index TEXT,",
    "eventStatus INTEGER,selfAttendeeStatus INTEGER NOT NULL DEFAULT 0,dtstart INTEGER,",
    "dtend INTEGER,eventTimezone TEXT,duration TEXT,allDay INTEGER NOT NULL DEFAULT 0,",
    "accessLevel INTEGER NOT NULL DEFAULT 0,availability INTEGER NOT NULL DEFAULT 0,",
    "hasAlarm INTEGER NOT NULL DEFAULT 0,hasExtendedProperties INTEGER NOT NULL DEFAULT 0,",
    "rrule TEXT,rdate TEXT,exrule TEXT,exdate TEXT,original_id INTEGER,original_sync_id TEXT,",
    "originalInstanceTime INTEGER,originalAllDay INTEGER,lastDate INTEGER,",
    "hasAttendeeData INTEGER NOT NULL DEFAULT 0,guestsCanModify INTEGER NOT NULL DEFAULT 0,",
    "guestsCanInviteOthers INTEGER NOT NULL DEFAULT 1,guestsCanSeeGuests INTEGER NOT NULL DEFAULT 1,",
    "organizer STRING,isOrganizer INTEGER,deleted INTEGER NOT NULL DEFAULT 0,",
    "eventEndTimezone TEXT,customAppPackage TEXT,customAppUri TEXT,uid2445 TEXT,",
    "sync_data1 TEXT,sync_data2 TEXT,sync_data3 TEXT,sync_data4 TEXT,sync_data5 TEXT,",
    "sync_data6 TEXT,sync_data7 TEXT,sync_data8 TEXT,sync_data9 TEXT,sync_data10 TEXT);");

pub(crate) const BEFORE_CACHE: &[&str] = &[
    CREATE_COLORS,
    CREATE_CALENDARS,
    CALENDAR_CLEANUP,
    CREATE_EVENTS,
    "CREATE INDEX eventsCalendarIdIndex ON Events (calendar_id);",
    concat!("CREATE TABLE EventsRawTimes (_id INTEGER PRIMARY KEY,event_id INTEGER NOT NULL,",
        "dtstart2445 TEXT,dtend2445 TEXT,originalInstanceTime2445 TEXT,lastDate2445 TEXT,",
        "UNIQUE (event_id));"),
    concat!("CREATE TABLE Instances (_id INTEGER PRIMARY KEY,event_id INTEGER,begin INTEGER,",
        "end INTEGER,startDay INTEGER,endDay INTEGER,startMinute INTEGER,endMinute INTEGER,",
        "UNIQUE (event_id, begin, end));"),
    "CREATE INDEX instancesStartDayIndex ON Instances (startDay);",
    concat!("CREATE TABLE CalendarMetaData (_id INTEGER PRIMARY KEY,localTimezone TEXT,",
        "minInstance INTEGER,maxInstance INTEGER);"),
    "DROP TABLE IF EXISTS CalendarCache;",
    concat!("CREATE TABLE IF NOT EXISTS CalendarCache (_id INTEGER PRIMARY KEY,",
        "key TEXT NOT NULL,value TEXT);"),
];

pub(crate) const AFTER_CACHE: &[&str] = &[
    concat!("CREATE TABLE Attendees (_id INTEGER PRIMARY KEY,event_id INTEGER,attendeeName TEXT,",
        "attendeeEmail TEXT,attendeeStatus INTEGER,attendeeRelationship INTEGER,attendeeType INTEGER,",
        "attendeeIdentity TEXT,attendeeIdNamespace TEXT);"),
    "CREATE INDEX attendeesEventIdIndex ON Attendees (event_id);",
    concat!("CREATE TABLE Reminders (_id INTEGER PRIMARY KEY,event_id INTEGER,minutes INTEGER,",
        "method INTEGER NOT NULL DEFAULT 0);"),
    "CREATE INDEX remindersEventIdIndex ON Reminders (event_id);",
    concat!("CREATE TABLE CalendarAlerts (_id INTEGER PRIMARY KEY,event_id INTEGER,",
        "begin INTEGER NOT NULL,end INTEGER NOT NULL,alarmTime INTEGER NOT NULL,",
        "creationTime INTEGER NOT NULL DEFAULT 0,receivedTime INTEGER NOT NULL DEFAULT 0,",
        "notifyTime INTEGER NOT NULL DEFAULT 0,state INTEGER NOT NULL,minutes INTEGER,",
        "UNIQUE (alarmTime, begin, event_id));"),
    "CREATE INDEX calendarAlertsEventIdIndex ON CalendarAlerts (event_id);",
    concat!("CREATE TABLE ExtendedProperties (_id INTEGER PRIMARY KEY,event_id INTEGER,",
        "name TEXT,value TEXT);"),
    "CREATE INDEX extendedPropertiesEventIdIndex ON ExtendedProperties (event_id);",
];

pub(crate) const DROP_EVENTS_VIEW: &str = "DROP VIEW IF EXISTS view_events;";
pub(crate) const CREATE_EVENTS_VIEW: &str = concat!(
    "CREATE VIEW view_events AS SELECT Events._id AS _id,title,description,eventLocation,",
    "eventColor,eventColor_index,eventStatus,selfAttendeeStatus,dtstart,dtend,duration,",
    "eventTimezone,eventEndTimezone,allDay,accessLevel,availability,hasAlarm,hasExtendedProperties,",
    "rrule,rdate,exrule,exdate,original_sync_id,original_id,originalInstanceTime,originalAllDay,",
    "lastDate,hasAttendeeData,calendar_id,guestsCanInviteOthers,guestsCanModify,guestsCanSeeGuests,",
    "organizer,COALESCE(isOrganizer, organizer = ownerAccount) AS isOrganizer,customAppPackage,",
    "customAppUri,uid2445,sync_data1,sync_data2,sync_data3,sync_data4,sync_data5,sync_data6,",
    "sync_data7,sync_data8,sync_data9,sync_data10,Events.deleted AS deleted,",
    "Events._sync_id AS _sync_id,Events.dirty AS dirty,Events.mutators AS mutators,lastSynced,",
    "Calendars.account_name AS account_name,Calendars.account_type AS account_type,",
    "calendar_timezone,calendar_displayName,calendar_location,visible,calendar_color,",
    "calendar_color_index,calendar_access_level,maxReminders,allowedReminders,allowedAttendeeTypes,",
    "allowedAvailability,canOrganizerRespond,canModifyTimeZone,canPartiallyUpdate,isPrimary,",
    "cal_sync1,cal_sync2,cal_sync3,cal_sync4,cal_sync5,cal_sync6,cal_sync7,cal_sync8,cal_sync9,",
    "cal_sync10,ownerAccount,sync_events,ifnull(eventColor,calendar_color) AS displayColor",
    " FROM Events JOIN Calendars ON (Events.calendar_id=Calendars._id)");

pub(crate) const FINAL_TRIGGERS: &[&str] = &[
    concat!("CREATE TRIGGER events_cleanup_delete DELETE ON Events BEGIN ",
        "DELETE FROM Instances WHERE event_id=old._id;",
        "DELETE FROM EventsRawTimes WHERE event_id=old._id;",
        "DELETE FROM Attendees WHERE event_id=old._id;",
        "DELETE FROM Reminders WHERE event_id=old._id;",
        "DELETE FROM CalendarAlerts WHERE event_id=old._id;",
        "DELETE FROM ExtendedProperties WHERE event_id=old._id;END"),
    concat!("CREATE TRIGGER event_color_update UPDATE OF eventColor_index ON Events",
        " WHEN new.eventColor_index NOT NULL BEGIN UPDATE Events SET eventColor=",
        "(SELECT color FROM Colors WHERE account_name=(SELECT account_name FROM Calendars",
        " WHERE _id=new.calendar_id) AND account_type=(SELECT account_type FROM Calendars",
        " WHERE _id=new.calendar_id) AND color_index=new.eventColor_index AND color_type=1) ",
        " WHERE _id=old._id; END"),
    concat!("CREATE TRIGGER calendar_color_update UPDATE OF calendar_color_index ON Calendars",
        " WHEN new.calendar_color_index NOT NULL BEGIN UPDATE Calendars SET calendar_color=",
        "(SELECT color FROM Colors WHERE account_name=new.account_name AND ",
        "account_type=new.account_type AND color_index=new.calendar_color_index AND color_type=0) ",
        " WHERE _id=old._id; END"),
    concat!("CREATE TRIGGER original_sync_update UPDATE OF _sync_id ON Events BEGIN ",
        "UPDATE Events SET original_sync_id=new._sync_id WHERE original_id=old._id; END"),
];
