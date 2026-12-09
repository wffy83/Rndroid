// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher3's packaged DefaultLayoutParser path. The current phone grids use
//! favorites and ordered URI fallback groups from their compiled XML resources.
use super::database_helper::DatabaseHelper;
use native_component_name_sdk::ComponentName;
use native_content_values_client::ContentValues;
use native_context_sdk::{Context, LauncherApps, PackageManager};
use native_handler_runtime::CallbackFailure;
use native_intent_sdk::Intent;
use native_sqlite_runtime_client::Database;
use native_system_resources_client::{ResourceReadError, Resources, XmlResourceParser};
use native_utf16::EncodeUtf16 as _;

const LAUNCHER_NAMESPACE: &str = "http://schemas.android.com/apk/res-auto/com.android.launcher3";
const MAIN: &str = "android.intent.action.MAIN";
const LAUNCHER: &str = "android.intent.category.LAUNCHER";
const INFO: &str = "android.intent.category.INFO";
const LAUNCH_FLAGS: i32 = 0x1020_0000;
const MATCH_DEFAULT_ONLY: i64 = 0x0001_0000;
type Result<T> = std::result::Result<T, CallbackFailure>;

pub(super) fn load(
    context: &Context,
    resources: &Resources,
    layout: u32,
    columns: i32,
    rows: i32,
    helper: &DatabaseHelper,
    db: &Database,
) -> Result<()> {
    let manager = context
        .package_manager()
        .map_err(native_context_sdk::Error::into_callback_failure)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let apps = context.launcher_apps()?;
    let mut loader = Loader {
        manager,
        apps,
        columns,
        rows,
        helper,
        db,
        user: native_process_priority_client::my_user_handle(),
    };
    loader.layout(resources, layout)
}

struct Loader<'a> {
    manager: PackageManager,
    apps: LauncherApps,
    columns: i32,
    rows: i32,
    helper: &'a DatabaseHelper,
    db: &'a Database,
    user: i32,
}

impl Loader<'_> {
    fn layout(&mut self, resources: &Resources, layout: u32) -> Result<()> {
        let mut parser = resources
            .xml(layout)
            .map_err(ResourceReadError::into_callback_failure)?;
        let result = self.elements(&mut parser, resources);
        parser.close();
        result
    }

    fn elements(&mut self, parser: &mut XmlResourceParser, resources: &Resources) -> Result<()> {
        let depth = loop {
            let event = parser
                .next_event_classified()
                .map_err(ResourceReadError::into_callback_failure)?;
            if event.event_type == 2 {
                if event.name.as_deref() != Some("favorites") {
                    return Err(failure("wrong root for packaged Launcher favorites"));
                }
                break event.depth;
            }
            if event.event_type == 1 {
                return Err(failure("missing packaged Launcher favorites root"));
            }
        };
        loop {
            let event = parser
                .next_event_classified()
                .map_err(ResourceReadError::into_callback_failure)?;
            if event.event_type == 1 || event.event_type == 3 && event.depth <= depth {
                return Ok(());
            }
            if event.event_type != 2 {
                continue;
            }
            let name = event.name.as_deref().unwrap_or("");
            if name == "include" {
                let id = parser.attribute_resource_value_original(
                    Some(LAUNCHER_NAMESPACE),
                    "workspace",
                    0,
                )?;
                if id != 0 {
                    self.layout(resources, id as u32)?;
                }
                continue;
            }
            let position = Position {
                container: attr_int(parser, "container")?.unwrap_or(-100),
                screen: attr_int(parser, "screen")?
                    .ok_or_else(|| failure("missing workspace screen"))?,
                x: cell(attr_int(parser, "x")?, self.columns),
                y: cell(attr_int(parser, "y")?, self.rows),
            };
            match name {
                "favorite" => {
                    self.add_favorite(parser, &position)?;
                }
                "resolve" => {
                    let mut added = false;
                    loop {
                        let item = parser
                            .next_event_classified()
                            .map_err(ResourceReadError::into_callback_failure)?;
                        if item.event_type == 1 || item.event_type == 3 && item.depth <= event.depth
                        {
                            break;
                        }
                        if item.event_type == 2
                            && !added
                            && item.name.as_deref() == Some("favorite")
                        {
                            added = self.add_favorite(parser, &position)?;
                        }
                    }
                }
                "shortcut" | "folder" | "appwidget" | "searchwidget" | "partner-folder" => {
                    return Err(failure(
                        "selected workspace item needs Launcher layout parser support",
                    ))
                }
                _ => {} // AutoInstallsLayout ignores unknown tags.
            }
        }
    }

    fn add_favorite(&mut self, parser: &XmlResourceParser, position: &Position) -> Result<bool> {
        let package = attr(parser, "packageName")?.filter(|value| !value.is_empty());
        let class = attr(parser, "className")?.filter(|value| !value.is_empty());
        let (launch, label_source) = if let (Some(package), Some(class)) = (package, class) {
            let component = ComponentName::new(Some(&package), Some(&class))?;
            let launch = Intent::make_main_activity(Some(&component))?;
            (launch.clone(), launch)
        } else {
            let Some(uri) = attr(parser, "uri")?.filter(|value| !value.is_empty()) else {
                return Ok(false);
            };
            let meta = match Intent::parse_uri(Some(&uri), 0) {
                Ok(intent) => intent,
                Err(error) if native_throwable_sdk::is_exception(&error) => return Ok(false),
                Err(error) => return Err(error),
            };
            let Some(activity) = self
                .manager
                .resolve_activity_info(Some(&meta), MATCH_DEFAULT_ONLY)?
            else {
                return Ok(false);
            };
            let package = activity.package_name()?;
            let class = activity.name()?;
            if package == "android".to_utf16_vec()
                && class == "com.android.internal.app.ResolverActivity".to_utf16_vec()
            {
                return Err(failure(
                    "workspace favorite needs PackageManager's resolver-candidate query",
                ));
            }
            let component = ComponentName::new(Some(&package), Some(&class))?;
            let label_source = Intent::make_main_activity(Some(&component))?;
            let mut launch = None;
            for category in [INFO, LAUNCHER] {
                let intent = Intent::new_action(Some(&MAIN.to_utf16_vec()))?;
                intent
                    .add_category(Some(&category.to_utf16_vec()))?
                    .set_package(Some(&package))?;
                if let Some(target) = self.manager.resolve_activity_info(Some(&intent), 0)? {
                    let component =
                        ComponentName::new(Some(&target.package_name()?), Some(&target.name()?))?;
                    intent.set_component(Some(&component))?;
                    launch = Some(intent);
                    break;
                }
            }
            let Some(launch) = launch else {
                return Ok(false);
            };
            (launch, label_source)
        };
        let Some(info) = self
            .apps
            .resolve_activity(Some(&label_source), Some(self.user))?
        else {
            return Ok(false);
        };
        let title = info
            .label()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        launch.set_flags(LAUNCH_FLAGS)?;
        let values = ContentValues::new()?;
        for (name, value) in [
            ("container", Some(position.container)),
            ("screen", Some(position.screen)),
            ("cellX", position.x),
            ("cellY", position.y),
            ("spanX", Some(1)),
            ("spanY", Some(1)),
            (
                "itemType",
                Some(crate::launcher_settings::ITEM_TYPE_APPLICATION),
            ),
            ("_id", Some(self.helper.generate_new_item_id()?)),
        ] {
            values.put_integer(Some(&name.to_utf16_vec()), value)?;
        }
        values.put_string(Some(&"title".to_utf16_vec()), Some(&title))?;
        values.put_string(Some(&"intent".to_utf16_vec()), Some(&launch.to_uri(0)?))?;
        self.helper
            .db_insert_and_check(
                self.db,
                &crate::launcher_settings::TABLE.to_utf16_vec(),
                Some(&values),
            )
            .map(|id| id >= 0)
    }
}

struct Position {
    container: i32,
    screen: i32,
    x: Option<i32>,
    y: Option<i32>,
}

fn attr(parser: &XmlResourceParser, name: &str) -> Result<Option<Vec<u16>>> {
    if let Some(value) = parser.attribute_value_original(Some(LAUNCHER_NAMESPACE), name)? {
        Ok(Some(value))
    } else {
        parser.attribute_value_original(None, name)
    }
}

fn attr_int(parser: &XmlResourceParser, name: &str) -> Result<Option<i32>> {
    attr(parser, name)?
        .filter(|value| !value.is_empty())
        .map(|value| native_integer_client::parse_int(Some(&value)))
        .transpose()
}

fn cell(value: Option<i32>, length: i32) -> Option<i32> {
    value.map(|value| if value < 0 { length + value } else { value })
}

fn failure(detail: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        detail.to_owned(),
    ))
}
