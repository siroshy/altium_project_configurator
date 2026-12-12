use crate::{
    git::{self, Snapshot, Tag},
    storage::sha256_hex,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

const METADATA: &str = "metadata/module.json";
const METADATA_LIMIT: u64 = 256 * 1024;
const PREVIEW_LIMIT: u64 = 5 * 1024 * 1024;

pub const DEFAULT_REPOSITORY: &str =
    "https://git.nau-ra.local/oreu/projectbase-electronics/altium-modules/pcb-modules/default-pcb.git";
pub const DEFAULT_TAG: &str = "0.0.1";

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct CatalogFile {
    schema_version: u32,
    name: String,
    repositories: Vec<Repository>,
}

#[derive(Deserialize, Serialize)]
struct Repository {
    url: String,
}

#[derive(Serialize)]
pub struct Catalog {
    pub id: String,
    name: String,
    repositories: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
pub struct CatalogImport {
    #[serde(flatten)]
    pub catalog: Catalog,
    pub contents: String,
}

impl CatalogImport {
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let contents = fs::read_to_string(path)
            .map_err(|error| format!("Не удалось прочитать каталог «{name}». {error}"))?;
        Self::from_contents(contents).map_err(|error| format!("Каталог «{name}». {error}"))
    }

    pub fn from_contents(contents: String) -> Result<Self, String> {
        let catalog: CatalogFile = serde_json::from_str(contents.trim_start_matches('\u{feff}'))
            .map_err(|error| format!("Проверьте JSON. {error}"))?;
        if catalog.schema_version != 1 {
            return Err(format!(
                "Версия каталога {} не поддерживается.",
                catalog.schema_version
            ));
        }
        let repositories = catalog
            .repositories
            .into_iter()
            .map(|repository| git::repository_address(&repository.url).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?;
        let id = sha256_hex(contents.as_bytes());
        Ok(Self {
            catalog: Catalog {
                id,
                name: catalog.name,
                repositories,
                error: None,
            },
            contents,
        })
    }

    pub fn standard_board() -> Self {
        let file = CatalogFile {
            schema_version: 1,
            name: "Стандартная плата".into(),
            repositories: vec![Repository {
                url: DEFAULT_REPOSITORY.into(),
            }],
        };
        let contents =
            serde_json::to_string_pretty(&file).expect("standard catalog consists of strings");
        Self::from_contents(contents).expect("standard catalog must be valid")
    }
}

impl Catalog {
    pub fn unavailable(id: &str, name: String, error: String) -> Self {
        Self {
            id: id.into(),
            name,
            repositories: Vec::new(),
            error: Some(error),
        }
    }
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModuleType {
    Schematic,
    Pcb,
}

impl ModuleType {
    fn extension(self) -> &'static str {
        match self {
            Self::Schematic => "SchDoc",
            Self::Pcb => "PcbDoc",
        }
    }
}

#[derive(Deserialize, Serialize)]
pub struct Metadata {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: ModuleType,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub subcategory: String,
    // Paths in metadata use Git tree syntax on every supported OS.
    pub document: String,
    #[serde(skip_serializing)]
    pub image: Option<String>,
}

impl Metadata {
    pub fn read(snapshot: &Snapshot) -> Result<Self, String> {
        let bytes = snapshot.read(METADATA, METADATA_LIMIT)?;
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        let metadata: Self = serde_json::from_slice(bytes)
            .map_err(|error| format!("Проверьте {METADATA}. {error}"))?;
        let valid_type = Path::new(&metadata.document)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case(metadata.kind.extension()));
        if !valid_type || !valid_tree_path(&metadata.document) {
            return Err(format!(
                "В {METADATA} укажите относительный путь к файлу .{}.",
                metadata.kind.extension()
            ));
        }
        Ok(metadata)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleVersion {
    pub repository: String,
    pub tag: Tag,
}

impl ModuleVersion {
    pub fn open(
        &self,
        cache: Option<&Path>,
        verify_cached_tag: bool,
    ) -> Result<(Snapshot, Metadata), String> {
        let cached =
            cache.map(|path| crate::module_cache::snapshot_path(path, &self.repository, &self.tag));
        let snapshot = Snapshot::fetch(
            &self.repository,
            &self.tag,
            cached.as_deref(),
            verify_cached_tag,
        )?;
        let metadata = Metadata::read(&snapshot)?;
        Ok((snapshot, metadata))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModulePreview {
    metadata: Metadata,
    image: Option<String>,
    image_error: Option<String>,
}

impl ModulePreview {
    pub fn load(version: &ModuleVersion, cache: Option<&Path>) -> Result<Self, String> {
        let (snapshot, metadata) = version.open(cache, false)?;
        let (image, image_error) = match metadata.image.as_deref() {
            Some(path) => match image_data(&snapshot, path) {
                Ok(image) => (Some(image), None),
                Err(error) => (None, Some(error)),
            },
            None => (None, None),
        };
        Ok(Self {
            metadata,
            image,
            image_error,
        })
    }
}

fn valid_tree_path(path: &str) -> bool {
    !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

fn image_data(snapshot: &Snapshot, path: &str) -> Result<String, String> {
    if !valid_tree_path(path) {
        return Err("Путь к изображению должен отсчитываться от корня репозитория.".into());
    }
    let bytes = snapshot.read(path, PREVIEW_LIMIT)?;
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return Err("Изображение должно быть в формате PNG, JPG, GIF или WebP.".into());
    };
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}
