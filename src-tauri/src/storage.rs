//! Общие файловые операции: SHA-256, атомарная запись и JSON.
//!
//! Запись идёт через временный файл в той же папке с последующей заменой,
//! поэтому при сбое на диске не остаётся частично записанный документ.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{fmt, fs, io, io::Read as _, io::Write as _, path::Path};

/// Возвращает SHA-256 переданных байтов в виде hex-строки.
pub fn sha256_hex(value: &[u8]) -> String {
    hex_encode(Sha256::digest(value).as_ref())
}

/// Вычисляет SHA-256 содержимого файла.
///
/// Файл читается блоками по 64 КиБ, чтобы не загружать в память большие
/// документы Altium и снимки каталогов.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let length = file.read(&mut buffer)?;
        if length == 0 {
            return Ok(hex_encode(hasher.finalize().as_ref()));
        }
        hasher.update(&buffer[..length]);
    }
}

/// Кодирует байты в нижний шестнадцатеричный регистр.
fn hex_encode(digest: &[u8]) -> String {
    use fmt::Write as _;

    let mut key = String::with_capacity(64);
    for byte in digest {
        write!(key, "{byte:02x}").expect("writing to a String cannot fail");
    }
    key
}

/// Сериализует значение в JSON и атомарно записывает его в файл.
pub fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    write_file(path, &serde_json::to_vec(value)?)
}

/// Атомарно записывает байты в файл, создавая родительские папки.
///
/// Сначала содержимое записывается и синхронизируется во временный файл
/// в целевой папке, затем он переименовывается в итоговый путь.
pub fn write_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    // Временный файл должен находиться на том же носителе, иначе замена
    // переименованием не будет атомарной.
    let directory = path.parent().expect("storage file path must have a parent");
    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(contents)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}
