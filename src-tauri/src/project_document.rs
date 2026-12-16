//! Разбор файла проекта Altium `.PrjPcb`.
//!
//! Файл имеет текстовый INI-подобный формат с пронумерованными секциями
//! `[DocumentN]` и `[ParameterN]`. Altium может сохранять его в UTF-8 или
//! UTF-16 с BOM, поэтому сначала выполняется декодирование текста.

use std::{borrow::Cow, path::Path};

/// Параметры и ссылки на документы из `.PrjPcb`.
#[derive(Default)]
pub struct ProjectDocument {
    /// Пути документов из секций `[DocumentN]`.
    pub paths: Vec<String>,
    /// Пары «имя — значение» из секций `[ParameterN]`.
    pub parameters: Vec<(String, String)>,
}

impl ProjectDocument {
    /// Разбирает содержимое `.PrjPcb`.
    ///
    /// Неизвестные секции и свойства пропускаются: для обзора и обновления
    /// нужны только список документов и параметры проекта.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let contents = decode_text(bytes).ok_or("Не удалось прочитать параметры и список файлов .PrjPcb. Поддерживаются UTF-8 и UTF-16 с BOM.")?;
        let mut document = Self::default();
        let mut section = Section::default();
        // Altium хранит каждый параметр и ссылку на документ в отдельных
        // пронумерованных секциях. Порядок свойств внутри секции произвольный.
        for line in contents.lines().map(str::trim) {
            // Строка вида [Document1] или [Parameter2] закрывает предыдущую
            // секцию и начинает новую.
            if let Some(header) = line
                .strip_prefix('[')
                .and_then(|line| line.strip_suffix(']'))
            {
                section.finish(&mut document);
                section = Section::from_header(header);
            } else if let Some((key, value)) = line.split_once('=') {
                // Свойства внутри секции имеют вид Key=Value. Значение может
                // содержать знак равенства, поэтому делим только по первому.
                section.set(key.trim(), value.trim());
            }
        }
        // Завершаем последнюю секцию файла.
        section.finish(&mut document);
        Ok(document)
    }

    /// Проверяет, ссылается ли проект на файл в корне папки проекта.
    pub fn references_root_file(&self, file_name: &str) -> bool {
        self.paths
            .iter()
            .any(|path| is_root_project_file(path, file_name))
    }
}

/// Проверяет, что путь из `.PrjPcb` указывает на файл в корне проекта.
///
/// В `.apclock` версии 1 записываются только имена файлов в корне проекта.
/// Совпадение имени во вложенном или чужом каталоге не делает файл модулем.
/// В Windows пути сравниваются без учёта регистра.
pub fn is_root_project_file(project_path: &str, file_name: &str) -> bool {
    let path = project_path.replace('\\', "/");
    let path = path.trim_start_matches("./");
    !path.contains('/')
        && (path == file_name || cfg!(windows) && path.eq_ignore_ascii_case(file_name))
}

/// Проверяет существование документа проекта по пути из `.PrjPcb`.
///
/// Возвращает `None`, если путь небезопасен или внешний (абсолютный, с
/// буквой диска или выходом через `..`), `Some(true)` — если файл есть, и
/// `Some(false)` — если файл отсутствует в папке проекта.
pub fn project_document_exists(directory: &Path, project_path: &str) -> Option<bool> {
    let path = project_path.replace('\\', "/");
    // Отклоняем внешние и потенциально опасные пути до обращения к диску.
    if path.contains(':') || Path::new(&path).has_root() || path.split('/').any(|part| part == "..")
    {
        return None;
    }
    Some(directory.join(path).is_file())
}

/// Распознанная секция `.PrjPcb`.
#[derive(Default)]
enum Section {
    /// Секции, не относящиеся к документам и параметрам.
    #[default]
    Other,
    /// Секция `[DocumentN]`: хранит путь к документу.
    Document(Option<String>),
    /// Секция `[ParameterN]`: хранит имя и значение параметра.
    Parameter {
        /// Поле `Name`.
        name: Option<String>,
        /// Поле `Value`.
        value: Option<String>,
    },
}

impl Section {
    /// Определяет тип секции по её заголовку без учёта регистра.
    fn from_header(header: &str) -> Self {
        let header = header.to_ascii_lowercase();
        // Нумерованная секция имеет ровно числовой суффикс после префикса.
        let numbered = |prefix| {
            header.strip_prefix(prefix).is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
        };
        if numbered("document") {
            Self::Document(None)
        } else if numbered("parameter") {
            Self::Parameter {
                name: None,
                value: None,
            }
        } else {
            Self::Other
        }
    }

    /// Запоминает известное свойство секции, остальные свойства игнорирует.
    fn set(&mut self, key: &str, text: &str) {
        let field = match self {
            Self::Document(path) if key.eq_ignore_ascii_case("DocumentPath") => path,
            Self::Parameter { name, .. } if key.eq_ignore_ascii_case("Name") => name,
            Self::Parameter { value, .. } if key.eq_ignore_ascii_case("Value") => value,
            _ => return,
        };
        *field = Some(text.to_owned());
    }

    /// Добавляет разобранную секцию в документ, если обязательные поля заданы.
    fn finish(self, project: &mut ProjectDocument) {
        match self {
            Self::Document(Some(path)) if !path.is_empty() => project.paths.push(path),
            Self::Parameter {
                name: Some(name),
                value: Some(value),
            } if !name.is_empty() && !value.is_empty() => {
                project.parameters.push((name, value));
            }
            _ => {}
        }
    }
}

/// Декодирует текст `.PrjPcb` из UTF-16 с BOM или UTF-8 (с BOM и без).
///
/// Для UTF-16 порядок байтов определяется по метке BOM. Непарный последний
/// байт или некорректная последовательность UTF-8 считаются ошибкой.
fn decode_text(bytes: &[u8]) -> Option<Cow<'_, str>> {
    // UTF-16 little-endian и big-endian различаются порядком байтов в BOM.
    for (bom, read_unit) in [
        ([0xff, 0xfe], u16::from_le_bytes as fn([u8; 2]) -> u16),
        ([0xfe, 0xff], u16::from_be_bytes),
    ] {
        if let Some(bytes) = bytes.strip_prefix(&bom) {
            let (pairs, remainder) = bytes.as_chunks();
            if !remainder.is_empty() {
                return None;
            }
            let units: Vec<_> = pairs.iter().copied().map(read_unit).collect();
            return String::from_utf16(&units).ok().map(Cow::Owned);
        }
    }
    // UTF-8 с BOM декодируется как обычная строка без метки.
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    std::str::from_utf8(bytes).ok().map(Cow::Borrowed)
}
