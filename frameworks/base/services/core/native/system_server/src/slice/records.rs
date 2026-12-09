// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SliceClientPermissions and SliceProviderPermissions, including their original XML.

use native_framework::{native_atomic_file::{self, AtomicFile},
    native_fast_xml_serializer::{FastXmlSerializer, Utf8Serializer}, native_uri, native_uri_encode,
    native_xml::{Element, Event, ResolvedReader}};
use std::{collections::{BTreeMap, BTreeSet}, fmt, io, path::{Path, PathBuf}};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct PackageUser {
    pub package: String,
    pub user: i32,
}

impl PackageUser {
    pub fn parse(value: &str) -> Option<Self> {
        let (package, user) = value.split_once('@')?;
        Some(Self { package: package.to_owned(), user: user.parse().ok()? })
    }

    fn file(&self, directory: &Path, prefix: &str) -> io::Result<PathBuf> {
        if self.package.contains(['/', '\0']) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid slice package filename"));
        }
        Ok(directory.join(format!("{prefix}_{self}")))
    }
}

impl fmt::Display for PackageUser {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}@{}", self.package, self.user)
    }
}

type Segment = Vec<u16>;
pub(crate) type SlicePath = Vec<Segment>;

/// The same unqualified authority is keyed independently for each provider user.
pub(crate) type Authorities<T> = BTreeMap<String, T>;

#[derive(Default)]
pub(crate) struct Client {
    pub full_access: bool,
    pub authorities: BTreeMap<(String, i32), ClientAuthority>,
}

pub(crate) struct ClientAuthority {
    pub provider: PackageUser,
    pub paths: Vec<SlicePath>,
}

impl ClientAuthority {
    pub fn grant(&mut self, path: SlicePath) -> bool {
        if self.allows(&path) {
            return false;
        }
        self.paths.retain(|existing| !existing.starts_with(&path));
        self.paths.push(path);
        true
    }

    pub fn revoke(&mut self, path: &[Segment]) -> bool {
        let count = self.paths.len();
        self.paths.retain(|existing| !existing.starts_with(path));
        self.paths.len() != count
    }

    pub fn allows(&self, path: &[Segment]) -> bool {
        self.paths.iter().any(|granted| path.starts_with(granted))
    }
}

pub(crate) type Provider = Authorities<BTreeSet<PackageUser>>;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum RecordKey {
    Client(PackageUser),
    Provider(PackageUser),
}

pub(crate) enum Record {
    Client(Client),
    Provider(Provider),
}

struct Reader(ResolvedReader);

impl Reader {
    fn root(&mut self, tag: &str, package: &PackageUser) -> io::Result<Element> {
        loop {
            match self.0.next_event()? {
                Event::Start(element) if element.name == tag => {
                    if element.string("pkg").as_deref().and_then(PackageUser::parse).as_ref()
                        != Some(package) {
                        return Err(invalid("Slice permission owner differs from filename"));
                    }
                    return Ok(element);
                }
                Event::EndDocument => return Err(invalid("Missing slice permissions root")),
                _ => {}
            }
        }
    }

    fn next_child(&mut self, parent: &Element) -> io::Result<Option<Element>> {
        loop {
            match self.0.next_event()? {
                Event::Start(element) if element.depth == parent.depth + 1 => return Ok(Some(element)),
                Event::End { depth, .. } if depth == parent.depth => return Ok(None),
                Event::EndDocument => return Err(invalid("Incomplete slice permissions")),
                _ => {}
            }
        }
    }

    fn text(&mut self, element: &Element) -> io::Result<String> {
        let mut text = String::new();
        loop {
            match self.0.next_event()? {
                Event::Text(part) => text.push_str(&part),
                Event::End { depth, .. } if depth == element.depth => return Ok(text),
                _ => return Err(invalid("Expected slice permission text")),
            }
        }
    }

    fn client(&mut self, package: &PackageUser) -> io::Result<Client> {
        let root = self.root("client", package)?;
        let full_access = root.string("fullAccess").map(|value| value.parse::<i32>())
            .transpose().map_err(io::Error::other)?.unwrap_or(0) != 0;
        let mut client = Client { full_access, ..Client::default() };
        while let Some(authority) = self.next_child(&root)? {
            if authority.name != "authority" {
                continue;
            }
            let Some(name) = authority.string("authority") else { continue };
            let Some(provider) = authority.string("pkg").as_deref().and_then(PackageUser::parse)
                else { continue };
            let mut paths = Vec::new();
            while let Some(path) = self.next_child(&authority)? {
                if path.name == "path" {
                    let text = self.text(&path)?;
                    let segments = text.split('/').map(|segment|
                        native_uri::decode_utf16(&segment.encode_utf16().collect::<Vec<_>>())
                            .map_err(io::Error::other)
                    ).collect::<io::Result<_>>()?;
                    paths.push(segments);
                }
            }
            client.authorities.insert((name, provider.user), ClientAuthority { provider, paths });
        }
        Ok(client)
    }

    fn provider(&mut self, package: &PackageUser) -> io::Result<Provider> {
        let root = self.root("provider", package)?;
        let mut provider = BTreeMap::new();
        while let Some(authority) = self.next_child(&root)? {
            if authority.name != "authority" {
                continue;
            }
            let Some(name) = authority.string("authority") else { continue };
            let mut clients = BTreeSet::new();
            while let Some(client) = self.next_child(&authority)? {
                if client.name == "pkg" {
                    if let Some(client) = PackageUser::parse(&self.text(&client)?) {
                        clients.insert(client);
                    }
                }
            }
            provider.insert(name, clients);
        }
        Ok(provider)
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }

impl RecordKey {
    fn file(&self, directory: &Path) -> io::Result<PathBuf> {
        match self {
            Self::Client(package) => package.file(directory, "client"),
            Self::Provider(package) => package.file(directory, "provider"),
        }
    }

    pub fn read(&self, directory: &Path) -> io::Result<Option<Record>> {
        let file = AtomicFile::from_native_path(&self.file(directory)?)?;
        if !file.exists()? {
            return Ok(None);
        }
        let stream = file.open_read()?;
        let mut reader = Reader(ResolvedReader::from_utf8_input(&stream.0)?);
        let record = match self {
            Self::Client(package) => Record::Client(reader.client(package)?),
            Self::Provider(package) => Record::Provider(reader.provider(package)?),
        };
        Ok(Some(record))
    }

    pub fn write(&self, directory: &Path, record: &Record) -> io::Result<()> {
        let mut file = AtomicFile::from_native_path(&self.file(directory)?)?;
        let mut stream = file.start_write(0)?;
        let result = (|| {
            let mut xml = FastXmlSerializer::utf8(&mut stream).map_err(io::Error::other)?;
            match (self, record) {
                (Self::Client(package), Record::Client(client)) => {
                    write_client(&mut xml, package, client)?;
                }
                (Self::Provider(package), Record::Provider(provider)) => {
                    write_provider(&mut xml, package, provider)?;
                }
                _ => return Err(invalid("Slice permission record type differs from filename")),
            }
            xml.flush().map_err(io::Error::other)
        })();
        if let Err(error) = result {
            file.fail_write(Some(&stream))?;
            return Err(error);
        }
        file.finish_write(Some(&stream))
    }

    pub fn delete(&self, directory: &Path) -> io::Result<()> {
        native_atomic_file::delete_atomic_file(&self.file(directory)?)
    }
}

fn write_client(xml: &mut Utf8Serializer<'_>, package: &PackageUser, client: &Client)
    -> io::Result<()> {
    let wrote = (|| {
        xml.start_tag(None, "client")?;
        xml.attribute(None, "pkg", &units(&package.to_string()))?;
        xml.attribute(None, "fullAccess", &units(if client.full_access { "1" } else { "0" }))?;
        for ((authority, _), granted) in &client.authorities {
            xml.start_tag(None, "authority")?;
            xml.attribute(None, "authority", &units(authority))?;
            xml.attribute(None, "pkg", &units(&granted.provider.to_string()))?;
            for path in &granted.paths {
                let encoded = path.iter().map(|segment| native_uri_encode::encode_utf16(segment, false))
                    .collect::<Vec<_>>().join("/");
                xml.start_tag(None, "path")?;
                xml.text(&units(&encoded))?;
                xml.end_tag(None, "path")?;
            }
            xml.end_tag(None, "authority")?;
        }
        xml.end_tag(None, "client")
    })();
    wrote.map_err(io::Error::other)
}

fn write_provider(xml: &mut Utf8Serializer<'_>, package: &PackageUser, provider: &Provider)
    -> io::Result<()> {
    let wrote = (|| {
        xml.start_tag(None, "provider")?;
        xml.attribute(None, "pkg", &units(&package.to_string()))?;
        for (authority, clients) in provider {
            xml.start_tag(None, "authority")?;
            xml.attribute(None, "authority", &units(authority))?;
            for client in clients {
                xml.start_tag(None, "pkg")?;
                xml.text(&units(&client.to_string()))?;
                xml.end_tag(None, "pkg")?;
            }
            xml.end_tag(None, "authority")?;
        }
        xml.end_tag(None, "provider")
    })();
    wrote.map_err(io::Error::other)
}
