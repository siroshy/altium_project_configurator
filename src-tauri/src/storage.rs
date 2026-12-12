use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{fmt, fs, io, io::Write as _, path::Path};

pub fn sha256_hex(value: &[u8]) -> String {
    use fmt::Write as _;

    let mut key = String::with_capacity(64);
    for byte in Sha256::digest(value) {
        write!(key, "{byte:02x}").expect("writing to a String cannot fail");
    }
    key
}

pub fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    write_file(path, &serde_json::to_vec(value)?)
}

pub fn write_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let directory = path.parent().expect("storage file path must have a parent");
    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(contents)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}
