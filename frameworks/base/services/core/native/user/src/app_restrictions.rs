// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UserManagerService-owned per-package application restrictions.

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

use super::persistence::parse_document;
use super::types::{PersistedContent, PersistedNode};
use android_binary_xml::Writer;
use native_framework::native_atomic_file::{open_atomic_read, start_atomic_write};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const TAG_RESTRICTIONS: &str = "restrictions";
const TAG_ENTRY: &str = "entry";
const TAG_VALUE: &str = "value";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationRestrictionValue {
    Boolean(bool),
    Integer(i32),
    String(String),
    StringArray(Vec<String>),
    Bundle(ApplicationRestrictions),
    BundleArray(Vec<ApplicationRestrictions>),
}

pub type ApplicationRestrictions = BTreeMap<String, ApplicationRestrictionValue>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationRestrictionsDiagnostic {
    ReadFailed { path: PathBuf, error: String },
    WriteFailed { path: PathBuf, error: String },
    DeleteFailed { path: PathBuf, error: String },
}

#[derive(Clone, Debug)]
pub struct ApplicationRestrictionsStore {
    users_dir: PathBuf,
}

impl ApplicationRestrictionsStore {
    pub fn under_data_directory(data_directory: impl AsRef<Path>) -> Self {
        Self {
            users_dir: data_directory.as_ref().join("system/users"),
        }
    }

    pub fn file_path(&self, user_id: i32, package_name: &str) -> PathBuf {
        self.users_dir
            .join(user_id.to_string())
            .join(format!("res_{package_name}.xml"))
    }

    /// Missing files return an empty value. Malformed files return the same empty public value and
    /// retain a diagnostic, matching UMS's catch-and-log behavior.
    pub fn read(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> (
        ApplicationRestrictions,
        Vec<ApplicationRestrictionsDiagnostic>,
    ) {
        let path = self.file_path(user_id, package_name);
        let mut input = match open_atomic_read(&path) {
            Ok(input) => input,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return (ApplicationRestrictions::new(), Vec::new())
            }
            Err(error) => {
                return (
                    ApplicationRestrictions::new(),
                    vec![ApplicationRestrictionsDiagnostic::ReadFailed {
                        path,
                        error: error.to_string(),
                    }],
                )
            }
        };
        let mut bytes = Vec::new();
        let result = input
            .read_to_end(&mut bytes)
            .and_then(|_| parse_restrictions(&bytes));
        match result {
            Ok(restrictions) => (restrictions, Vec::new()),
            Err(error) => (
                ApplicationRestrictions::new(),
                vec![ApplicationRestrictionsDiagnostic::ReadFailed {
                    path,
                    error: error.to_string(),
                }],
            ),
        }
    }

    /// Non-empty writes use Android BinaryXmlSerializer and AtomicFile. The service owns the
    /// external app-restrictions mutex and registered-only broadcast.
    pub fn write(
        &self,
        user_id: i32,
        package_name: &str,
        restrictions: &ApplicationRestrictions,
    ) -> Vec<ApplicationRestrictionsDiagnostic> {
        let path = self.file_path(user_id, package_name);
        match write_atomic(&path, restrictions) {
            Ok(()) => Vec::new(),
            Err(error) => vec![ApplicationRestrictionsDiagnostic::WriteFailed {
                path,
                error: error.to_string(),
            }],
        }
    }

    /// `cleanAppRestrictionsForPackageLAr` checks and deletes only the base file, rather than
    /// calling `AtomicFile.delete()` on its auxiliary paths.
    pub fn clear(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> (bool, Vec<ApplicationRestrictionsDiagnostic>) {
        let path = self.file_path(user_id, package_name);
        if !path.exists() {
            return (false, Vec::new());
        }
        match fs::remove_file(&path) {
            Ok(()) => (true, Vec::new()),
            Err(error) => (
                true,
                vec![ApplicationRestrictionsDiagnostic::DeleteFailed {
                    path,
                    error: error.to_string(),
                }],
            ),
        }
    }
}

fn parse_restrictions(bytes: &[u8]) -> io::Result<ApplicationRestrictions> {
    let root = parse_document(bytes)?;
    if root.name != TAG_RESTRICTIONS {
        return Err(invalid_data(format!(
            "expected restrictions root, found {:?}",
            root.name
        )));
    }
    parse_bundle(&root)
}

fn parse_bundle(container: &PersistedNode) -> io::Result<ApplicationRestrictions> {
    let mut output = ApplicationRestrictions::new();
    for entry in element_children(container).filter(|node| node.name == TAG_ENTRY) {
        let Some(key) = attribute_string(entry, "key") else {
            continue;
        };
        let value_type = attribute_string(entry, "type").unwrap_or_else(|| "s".into());
        let value = if let Some(count) = attribute_i32(entry, "m") {
            ApplicationRestrictionValue::StringArray(
                element_children(entry)
                    .filter(|child| child.name == TAG_VALUE)
                    .take(count.max(0) as usize)
                    .map(|child| node_text(child).unwrap_or_default().trim().to_owned())
                    .collect(),
            )
        } else {
            match value_type.as_str() {
                "B" => ApplicationRestrictionValue::Bundle(parse_bundle(entry)?),
                "BA" => ApplicationRestrictionValue::BundleArray(
                    element_children(entry)
                        .map(parse_bundle)
                        .collect::<io::Result<Vec<_>>>()?,
                ),
                "b" => ApplicationRestrictionValue::Boolean(
                    node_text(entry)
                        .unwrap_or_default()
                        .trim()
                        .eq_ignore_ascii_case("true"),
                ),
                "i" => ApplicationRestrictionValue::Integer(
                    node_text(entry)
                        .unwrap_or_default()
                        .trim()
                        .parse()
                        .map_err(|_| invalid_data("invalid integer application restriction"))?,
                ),
                _ => ApplicationRestrictionValue::String(
                    node_text(entry).unwrap_or_default().trim().to_owned(),
                ),
            }
        };
        output.insert(key, value);
    }
    Ok(output)
}

fn write_atomic(path: &Path, restrictions: &ApplicationRestrictions) -> io::Result<()> {
    let (mut output, new_path) = start_atomic_write(path)?;
    let result = write_restrictions(&mut output, restrictions).and_then(|()| output.sync_all());
    if let Err(error) = result {
        let _ = output.sync_all();
        drop(output);
        let _ = fs::remove_file(new_path);
        return Err(error);
    }
    drop(output);
    fs::rename(new_path, path)
}

fn write_restrictions<W: Write>(
    output: W,
    restrictions: &ApplicationRestrictions,
) -> io::Result<()> {
    let mut writer = Writer::new(output)?;
    writer.start_document()?;
    writer.start_tag(TAG_RESTRICTIONS)?;
    write_bundle(&mut writer, restrictions)?;
    writer.end_tag(TAG_RESTRICTIONS)?;
    writer.end_document()
}

fn write_bundle<W: Write>(
    writer: &mut Writer<W>,
    restrictions: &ApplicationRestrictions,
) -> io::Result<()> {
    for (key, value) in restrictions {
        writer.start_tag(TAG_ENTRY)?;
        writer.attribute_string("key", key)?;
        match value {
            ApplicationRestrictionValue::Boolean(value) => {
                writer.attribute_string("type", "b")?;
                writer.text(if *value { "true" } else { "false" })?;
            }
            ApplicationRestrictionValue::Integer(value) => {
                writer.attribute_string("type", "i")?;
                writer.text(&value.to_string())?;
            }
            ApplicationRestrictionValue::String(value) => {
                writer.attribute_string("type", "s")?;
                writer.text(value)?;
            }
            ApplicationRestrictionValue::StringArray(values) => {
                writer.attribute_string("type", "sa")?;
                writer.attribute_int("m", values.len() as i32)?;
                for value in values {
                    writer.start_tag(TAG_VALUE)?;
                    writer.text(value)?;
                    writer.end_tag(TAG_VALUE)?;
                }
            }
            ApplicationRestrictionValue::Bundle(bundle) => {
                writer.attribute_string("type", "B")?;
                write_bundle(writer, bundle)?;
            }
            ApplicationRestrictionValue::BundleArray(bundles) => {
                writer.attribute_string("type", "BA")?;
                for bundle in bundles {
                    writer.start_tag(TAG_ENTRY)?;
                    writer.attribute_string("type", "B")?;
                    write_bundle(writer, bundle)?;
                    writer.end_tag(TAG_ENTRY)?;
                }
            }
        }
        writer.end_tag(TAG_ENTRY)?;
    }
    Ok(())
}

fn element_children(node: &PersistedNode) -> impl Iterator<Item = &PersistedNode> {
    node.children.iter().filter_map(|content| match content {
        PersistedContent::Element(child) => Some(child),
        PersistedContent::Text(_) => None,
    })
}

fn node_text(node: &PersistedNode) -> Option<String> {
    let mut value = String::new();
    let mut found = false;
    for content in &node.children {
        if let PersistedContent::Text(text) = content {
            value.push_str(text);
            found = true;
        }
    }
    found.then_some(value)
}

fn attribute_string(node: &PersistedNode, name: &str) -> Option<String> {
    node.attributes.get(name)?.as_string()
}

fn attribute_i32(node: &PersistedNode, name: &str) -> Option<i32> {
    node.attributes.get(name)?.as_i32()
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_atomic_file::appended_path;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn store(name: &str) -> (ApplicationRestrictionsStore, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "native-user-app-restrictions-{name}-{}-{nonce}",
            std::process::id()
        ));
        (
            ApplicationRestrictionsStore::under_data_directory(&root),
            root,
        )
    }

    fn fixture() -> ApplicationRestrictions {
        BTreeMap::from([
            (
                "boolean_0".into(),
                ApplicationRestrictionValue::Boolean(false),
            ),
            (
                "boolean_1".into(),
                ApplicationRestrictionValue::Boolean(true),
            ),
            ("integer".into(), ApplicationRestrictionValue::Integer(100)),
            (
                "string".into(),
                ApplicationRestrictionValue::String("text".into()),
            ),
            (
                "string[]".into(),
                ApplicationRestrictionValue::StringArray(vec!["<tag".into(), "<![CDATA[".into()]),
            ),
            (
                "bundle".into(),
                ApplicationRestrictionValue::Bundle(BTreeMap::from([(
                    "nested".into(),
                    ApplicationRestrictionValue::String("value".into()),
                )])),
            ),
            (
                "bundle_array".into(),
                ApplicationRestrictionValue::BundleArray(vec![BTreeMap::from([(
                    "item".into(),
                    ApplicationRestrictionValue::Integer(1),
                )])]),
            ),
        ])
    }

    #[test]
    fn api34_abx_round_trip_preserves_all_six_value_shapes() {
        let (store, root) = store("abx");
        let expected = fixture();
        assert!(store.write(0, "com.example", &expected).is_empty());
        assert!(fs::read(store.file_path(0, "com.example"))
            .unwrap()
            .starts_with(b"ABX\0"));
        let (actual, diagnostics) = store.read(0, "com.example");
        assert!(diagnostics.is_empty());
        assert_eq!(actual, expected);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_text_reader_trims_values_and_honors_multiple_count() {
        let (store, root) = store("text");
        let path = store.file_path(10, "com.example");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            br#"<restrictions>
                <entry key="boolean" type="b"> TRUE </entry>
                <entry key="integer" type="i"> 42 </entry>
                <entry key="array" type="sa" m="1"><value> first </value><value>ignored</value></entry>
            </restrictions>"#,
        )
        .unwrap();
        let (actual, diagnostics) = store.read(10, "com.example");
        assert!(diagnostics.is_empty());
        assert_eq!(
            actual["boolean"],
            ApplicationRestrictionValue::Boolean(true)
        );
        assert_eq!(actual["integer"], ApplicationRestrictionValue::Integer(42));
        assert_eq!(
            actual["array"],
            ApplicationRestrictionValue::StringArray(vec!["first".into()])
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_document_returns_empty_and_diagnostic() {
        let (store, root) = store("malformed");
        let path = store.file_path(0, "com.example");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"not xml").unwrap();
        let (actual, diagnostics) = store.read(0, "com.example");
        assert!(actual.is_empty());
        assert_eq!(diagnostics.len(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn clear_matches_base_file_only_changed_contract() {
        let (store, root) = store("clear");
        let path = store.file_path(0, "com.example");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(appended_path(&path, ".bak"), b"backup").unwrap();
        assert_eq!(store.clear(0, "com.example"), (false, Vec::new()));
        fs::write(&path, b"base").unwrap();
        assert_eq!(store.clear(0, "com.example"), (true, Vec::new()));
        assert!(appended_path(&path, ".bak").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
