//! Чтение JSON-каталогов и метаданных модулей из Git-тегов.
//!
//! Каталог описывает список Git-репозиториев с модулями. Каждый модуль
//! хранит `metadata/module.json` в корне тега и ссылку на документ Altium.
//! Содержимое читается через [`RepositorySnapshot`], чтобы не затрагивать
//! рабочие копии репозиториев пользователя.

use crate::{
    git::{self, RepositorySnapshot, Tag},
    storage::sha256_hex,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

/// Путь к описанию модуля внутри репозитория.
const MODULE_METADATA_PATH: &str = "metadata/module.json";
/// Максимальный размер файла метаданных модуля в байтах.
const MODULE_METADATA_LIMIT: u64 = 256 * 1024;
/// Максимальный размер изображения предпросмотра в байтах.
const PREVIEW_IMAGE_LIMIT: u64 = 5 * 1024 * 1024;
/// Максимальная длина описания каталога в символах для интерфейса.
const CATALOG_DESCRIPTION_CHAR_LIMIT: usize = 240;

/// Структура JSON-файла каталога.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CatalogFile {
    /// Версия формата каталога.
    schema_version: u32,
    /// Отображаемое название каталога.
    name: String,
    /// Список репозиториев с модулями.
    repositories: Vec<CatalogRepository>,
    /// Необязательные сведения о поставщике и описании.
    #[serde(flatten)]
    details: CatalogDetails,
}

/// Запись репозитория в файле каталога.
#[derive(Deserialize)]
struct CatalogRepository {
    /// Git-адрес или абсолютный путь к репозиторию.
    url: String,
}

/// Необязательные сведения о каталоге для отображения в интерфейсе.
#[derive(Default, Deserialize, Serialize)]
struct CatalogDetails {
    /// Описание каталога.
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// Название поставщика или подразделения.
    #[serde(skip_serializing_if = "Option::is_none")]
    supplier: Option<String>,
}

impl CatalogDetails {
    /// Подготавливает сведения каталога к показу в интерфейсе.
    ///
    /// Описание обрезается до [`CATALOG_DESCRIPTION_CHAR_LIMIT`] символов
    /// с многоточием, пробелы по краям удаляются. Исходный JSON при этом
    /// не меняется и по-прежнему определяет идентификатор каталога.
    fn for_display(self) -> Self {
        let description = self
            .description
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let description = description.map(|text| {
            let mut characters = text.chars();
            let mut summary: String = characters
                .by_ref()
                .take(CATALOG_DESCRIPTION_CHAR_LIMIT)
                .collect();
            // Если текст длиннее лимита, последний символ заменяется
            // многоточием, чтобы итоговая длина не превышала лимит.
            if characters.next().is_some() {
                summary.pop();
                summary.push('…');
            }
            summary
        });
        let supplier = self.supplier.and_then(|supplier| {
            let supplier = supplier.trim();
            (!supplier.is_empty()).then(|| supplier.to_owned())
        });
        Self {
            description,
            supplier,
        }
    }
}

/// Разобранный каталог для интерфейса и сборки проекта.
#[derive(Serialize)]
pub struct Catalog {
    /// Идентификатор каталога: SHA-256 исходного JSON.
    pub id: String,
    /// Название каталога.
    name: String,
    /// Проверенные адреса репозиториев.
    repositories: Vec<String>,
    /// Необязательные описание и поставщик.
    #[serde(flatten)]
    details: CatalogDetails,
    /// Причина, по которой каталог недоступен.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Результат импорта JSON-каталога вместе с исходным текстом.
#[derive(Serialize)]
pub struct CatalogImport {
    /// Разобранные данные каталога.
    #[serde(flatten)]
    pub catalog: Catalog,
    /// Исходный текст для сохранения копии без изменений.
    pub contents: String,
}

impl CatalogImport {
    /// Читает и проверяет каталог из файла.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let contents = fs::read_to_string(path)
            .map_err(|error| format!("Не удалось прочитать каталог «{name}». {error}"))?;
        Self::from_contents(contents).map_err(|error| format!("Каталог «{name}». {error}"))
    }

    /// Разбирает и проверяет JSON-каталог из строки.
    ///
    /// Поддерживается ведущая метка BOM. Идентификатор каталога считается
    /// по точному тексту, поэтому сохранённый оригинал всегда можно сверить.
    pub fn from_contents(contents: String) -> Result<Self, String> {
        let catalog: CatalogFile = serde_json::from_str(contents.trim_start_matches('\u{feff}'))
            .map_err(|error| format!("Проверьте JSON. {error}"))?;
        if catalog.schema_version != 1 {
            return Err(format!(
                "Версия каталога {} не поддерживается.",
                catalog.schema_version
            ));
        }
        // Проверяем каждый адрес до сохранения: относительные локальные
        // пути зависят от текущей папки и потому не допускаются.
        let repositories = catalog
            .repositories
            .into_iter()
            .map(|repository| git::validate_repository_address(&repository.url).map(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?;
        let id = sha256_hex(contents.as_bytes());
        Ok(Self {
            catalog: Catalog {
                details: catalog.details.for_display(),
                ..Catalog::new(id, catalog.name, repositories)
            },
            contents,
        })
    }
}

impl Catalog {
    /// Создаёт доступный каталог с заданными данными.
    pub fn new(id: String, name: String, repositories: Vec<String>) -> Self {
        Self {
            id,
            name,
            repositories,
            details: CatalogDetails::default(),
            error: None,
        }
    }

    /// Создаёт каталог, который не удалось загрузить.
    ///
    /// Интерфейс показывает сообщение `error`, но позволяет удалить
    /// такое подключение из настроек.
    pub fn unavailable(id: &str, name: String, error: String) -> Self {
        Self {
            error: Some(error),
            ..Self::new(id.into(), name, Vec::new())
        }
    }
}

/// Тип документа модуля.
#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModuleType {
    /// Схемный лист `.SchDoc`.
    Schematic,
    /// Печатная плата `.PcbDoc`.
    Pcb,
}

impl ModuleType {
    /// Возвращает ожидаемое расширение файла без точки.
    fn extension(self) -> &'static str {
        match self {
            Self::Schematic => "SchDoc",
            Self::Pcb => "PcbDoc",
        }
    }
}

/// Содержимое `metadata/module.json` выбранного тега.
#[derive(Deserialize, Serialize)]
pub struct Metadata {
    /// Название модуля.
    pub name: String,
    /// Тип модуля из JSON-поля `type`.
    #[serde(rename = "type")]
    pub kind: ModuleType,
    /// Категория модуля в каталоге.
    #[serde(default)]
    pub category: String,
    /// Подкатегория модуля в каталоге.
    #[serde(default)]
    pub subcategory: String,
    /// Путь к документу относительно корня репозитория.
    ///
    /// Пути в метаданных всегда используют синтаксис Git-дерева с `/`
    /// независимо от операционной системы.
    pub document: String,
    /// Путь к изображению предпросмотра.
    #[serde(skip_serializing)]
    pub image: Option<String>,
}

impl Metadata {
    /// Читает и проверяет метаданные модуля из снимка репозитория.
    ///
    /// Проверяется расширение документа и относительность пути в дереве Git.
    pub fn read(snapshot: &RepositorySnapshot) -> Result<Self, String> {
        let bytes = snapshot.read(MODULE_METADATA_PATH, MODULE_METADATA_LIMIT)?;
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        let metadata: Self = serde_json::from_slice(bytes)
            .map_err(|error| format!("Проверьте {MODULE_METADATA_PATH}. {error}"))?;
        // Тип модуля должен совпадать с расширением документа: так плата
        // не попадёт в список схем и наоборот.
        let valid_type = Path::new(&metadata.document)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case(metadata.kind.extension()));
        if !valid_type || !is_valid_tree_path(&metadata.document) {
            return Err(format!(
                "В {MODULE_METADATA_PATH} укажите относительный путь к файлу .{}.",
                metadata.kind.extension()
            ));
        }
        Ok(metadata)
    }
}

/// Выбранная версия модуля: репозиторий и тег.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleVersion {
    /// Git-адрес или абсолютный путь к репозиторию.
    pub repository: String,
    /// Тег с идентификатором объекта коммита.
    pub tag: Tag,
}

impl ModuleVersion {
    /// Открывает снимок выбранного тега и читает его метаданные.
    ///
    /// `cache` задаёт папку кэша снимков, если кэширование включено.
    /// При `verify_cached_tag == true` перед использованием готового снимка
    /// проверяется, что тег на удалённом репозитории не переместился.
    pub fn open_snapshot(
        &self,
        cache: Option<&Path>,
        verify_cached_tag: bool,
    ) -> Result<(RepositorySnapshot, Metadata), String> {
        let cached = cache.map(|path| {
            crate::module_cache::cached_snapshot_path(path, &self.repository, &self.tag)
        });
        let snapshot = RepositorySnapshot::fetch(
            &self.repository,
            &self.tag,
            cached.as_deref(),
            verify_cached_tag,
        )?;
        let metadata = Metadata::read(&snapshot)?;
        Ok((snapshot, metadata))
    }
}

/// Данные для карточки модуля в интерфейсе.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModulePreview {
    /// Метаданные документа.
    metadata: Metadata,
    /// Изображение предпросмотра в виде data URL.
    image: Option<String>,
    /// Ошибка загрузки изображения, не мешающая показывать метаданные.
    image_error: Option<String>,
}

impl ModulePreview {
    /// Загружает метаданные и, при наличии, изображение предпросмотра.
    ///
    /// Ошибка изображения возвращается отдельным полем, чтобы карточка
    /// модуля всё равно показывала название и тег.
    pub fn load(version: &ModuleVersion, cache: Option<&Path>) -> Result<Self, String> {
        let (snapshot, metadata) = version.open_snapshot(cache, false)?;
        let (image, image_error) = match metadata.image.as_deref() {
            Some(path) => match encode_preview_image(&snapshot, path) {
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

/// Проверяет, что строка — допустимый относительный путь Git-дерева.
///
/// Запрещены обратные косые черты, двоеточия, управляющие символы,
/// пустые сегменты, `.` и `..`.
fn is_valid_tree_path(path: &str) -> bool {
    !path.contains(['\\', ':'])
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

/// Читает изображение из снимка и возвращает data URL.
///
/// Поддерживаются форматы PNG, JPEG, GIF и WebP. Размер ограничен
/// [`PREVIEW_IMAGE_LIMIT`], а тип определяется по сигнатуре файла.
fn encode_preview_image(snapshot: &RepositorySnapshot, path: &str) -> Result<String, String> {
    if !is_valid_tree_path(path) {
        return Err("Путь к изображению должен отсчитываться от корня репозитория.".into());
    }
    let bytes = snapshot.read(path, PREVIEW_IMAGE_LIMIT)?;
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
