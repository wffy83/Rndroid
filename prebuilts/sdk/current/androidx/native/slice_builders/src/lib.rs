// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ListBuilder's Basic and List layouts for the rows and deeplink used by
//! Keyguard. SliceConvert delegates to the original platform Slice.Builder.
use native_bundle_object_client::{Parcelable, ParcelableList};
use native_handler_runtime::CallbackFailure;
use native_icon_sdk::Icon;
use native_pending_intent_sdk::PendingIntent;
use native_slice_sdk::{read_spec, SliceBuilder};
use native_throwable_sdk::{illegal_argument_message, illegal_state_message, null_pointer_failure};
use native_uri_client::Uri;

const LIST: &str = "androidx.slice.LIST";
const BASIC: &str = "androidx.slice.BASIC";
const INFINITY: i64 = -1;
const MILLIS: &str = "millis";
const TITLE: &str = "title";
const CONTENT_DESCRIPTION: &str = "content_description";
const LIST_ITEM: &str = "list_item";
const ACTIVITY: &str = "activity";
const SHORTCUT: &str = "shortcut";

type Result<T> = std::result::Result<T, CallbackFailure>;

/// Original explicit-URI RowBuilder fields used in the lockscreen template.
pub struct Row<'a> {
    /// Explicit URI assigned to the original row.
    pub uri: &'a Uri,
    /// Optional row title.
    pub title: Option<&'a [u16]>,
    /// Description for accessibility.
    pub content_description: Option<&'a [u16]>,
    /// End icon, using the original tintable icon image mode.
    pub icon: Option<&'a Icon>,
}

/// SliceAction.createDeeplink's original title, icon and PendingIntent.
pub struct Deeplink<'a> {
    /// URI of the row holding this action.
    pub uri: &'a Uri,
    /// Original action label.
    pub title: Option<&'a [u16]>,
    /// Image supplied to the action.
    pub icon: &'a Icon,
    /// Sender used for the original deeplink.
    pub intent: Option<&'a PendingIntent>,
}

/// ListBuilder input with the original Keyguard row shape and infinite TTL.
pub struct List<'a> {
    /// URI of the root slice.
    pub uri: &'a Uri,
    /// Optional separate header.
    pub header: Option<Row<'a>>,
    /// Actual ordered list rows.
    pub rows: &'a [Row<'a>],
    /// Action placed in the final row.
    pub primary_action: Deeplink<'a>,
}

enum Template {
    List(i32),
    Basic,
}

impl Template {
    fn select(specs: &ParcelableList) -> Result<Self> {
        let mut list = 0;
        let mut basic = false;
        for index in 0..specs.len() {
            let spec = specs.get(index as i32)?.ok_or_else(null_pointer_failure)?;
            let (kind, revision) = read_spec(&spec).ok_or_else(|| illegal_argument_message(None))?;
            let kind = kind.ok_or_else(null_pointer_failure)?;
            if kind.iter().copied().eq(LIST.encode_utf16()) {
                list = list.max(revision.min(2));
            } else if kind.iter().copied().eq(BASIC.encode_utf16()) && revision >= 1 {
                basic = true;
            }
        }
        if list >= 1 {
            Ok(Self::List(list))
        } else if basic {
            Ok(Self::Basic)
        } else {
            Err(illegal_argument_message(Some(&"No valid specs found".encode_utf16().collect::<Vec<_>>())))
        }
    }
}

impl List<'_> {
    /// Builds the same template selected by ListBuilder.selectImpl. The clock
    /// is read only by ListBuilderImpl.apply at its last-updated insertion.
    pub fn build(&self, specs: &ParcelableList, clock: impl FnOnce() -> i64) -> Result<Parcelable> {
        let template = Template::select(specs)?;
        let (kind, revision) = match template {
            Template::List(revision) => (LIST, revision),
            Template::Basic => (BASIC, 1),
        };
        let kind = kind.encode_utf16().collect::<Vec<_>>();
        let mut root = SliceBuilder::new(self.uri, Some((&kind, revision)))?;
        root.add_long(INFINITY, MILLIS, &["ttl"])?;
        match template {
            Template::List(_) => self.build_list(&mut root, clock)?,
            Template::Basic => self.build_basic(&mut root)?,
        }
        root.build(&[])
    }

    fn build_list(&self, root: &mut SliceBuilder, clock: impl FnOnce() -> i64) -> Result<()> {
        let header = self.header.as_ref().map(build_header).transpose()?;
        let first_has_text = self.header.is_some()
            || self.rows.first().is_some_and(|row| row.title.is_some());
        for row in self.rows {
            root.add_sub_slice(&row.build()?)?;
        }
        let action = SliceBuilder::new(self.primary_action.uri, None)?;
        root.add_sub_slice(&self.primary_action.add_to(action, self.primary_action.uri, &[LIST_ITEM, ACTIVITY])?)?;
        root.add_long(clock(), MILLIS, &["last_updated"])?;
        if let Some(header) = header {
            root.add_sub_slice(&header)?;
        }
        if !first_has_text {
            return Err(illegal_state_message(Some(
                &"A slice requires the first row to have some text.".encode_utf16().collect::<Vec<_>>(),
            )));
        }
        Ok(())
    }

    fn build_basic(&self, root: &mut SliceBuilder) -> Result<()> {
        // ListBuilderBasicImpl uses the first title and primary action. Row
        // end icons do not become the leading image in the Basic template.
        let title = self.header.as_ref().and_then(|row| row.title)
            .or_else(|| self.rows.iter().find_map(|row| row.title))
            .or(self.primary_action.title);
        let uri = child(self.uri);
        let mut row = SliceBuilder::new(&uri, None)?;
        self.primary_action.set_primary_action(&mut row, &uri)?;
        if let Some(title) = title {
            row.add_text(Some(title), None, &[TITLE])?;
        }
        root.add_icon(self.primary_action.icon, &[TITLE])?;
        root.add_sub_slice(&row.build(&[ACTIVITY])?)
    }
}

fn build_header(row: &Row<'_>) -> Result<Parcelable> {
    let title = row.title.ok_or_else(|| illegal_state_message(Some(
        &"Header requires a title or subtitle to be set.".encode_utf16().collect::<Vec<_>>(),
    )))?;
    let mut header = SliceBuilder::new(row.uri, None)?;
    header.add_text(Some(title), None, &[TITLE])?;
    if let Some(description) = row.content_description {
        header.add_text(Some(description), Some(CONTENT_DESCRIPTION), &[])?;
    }
    header.build(&[])
}

impl Row<'_> {
    fn build(&self) -> Result<Parcelable> {
        let mut row = SliceBuilder::new(self.uri, None)?;
        if let Some(title) = self.title {
            row.add_text(Some(title), None, &[TITLE])?;
        }
        if let Some(icon) = self.icon {
            let end_uri = child(self.uri);
            let mut end = SliceBuilder::new(&end_uri, None)?;
            end.add_icon(icon, &[])?;
            row.add_sub_slice(&end.build(&[])?)?;
        }
        if let Some(description) = self.content_description {
            row.add_text(Some(description), Some(CONTENT_DESCRIPTION), &[])?;
        }
        row.build(&[LIST_ITEM])
    }
}

impl Deeplink<'_> {
    fn add_to(&self, mut builder: SliceBuilder, uri: &Uri, hints: &[&str]) -> Result<Parcelable> {
        self.set_primary_action(&mut builder, uri)?;
        builder.build(hints)
    }

    fn set_primary_action(&self, builder: &mut SliceBuilder, uri: &Uri) -> Result<()> {
        let content_uri = child(uri);
        let mut content = SliceBuilder::new(&content_uri, None)?;
        content.add_icon(self.icon, &[])?;
        if let Some(title) = self.title {
            content.add_text(Some(title), None, &[TITLE])?;
        }
        builder.add_action(self.intent.ok_or_else(null_pointer_failure)?,
            &content.build(&[SHORTCUT, TITLE])?)
    }
}

fn child(uri: &Uri) -> Uri {
    let generated: Vec<u16> = "_gen".encode_utf16().collect();
    uri.with_appended_path(Some(&generated)).with_appended_path(Some(&[b'0' as u16]))
}
