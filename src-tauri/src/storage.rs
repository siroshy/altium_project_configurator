use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{fmt, fs, io, io::Read as _, io::Write as _, path::Path};

pub fn sha256_hex(value: &[u8]) -> String {
    hex_digest(Sha256::digest(value).as_ref())
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let length = file.read(&mut buffer)?;
        if length == 0 {
            return Ok(hex_digest(hasher.finalize().as_ref()));
        }
        hasher.update(&buffer[..length]);
    }
}

fn hex_digest(digest: &[u8]) -> String {
    use fmt::Write as _;

    let mut key = String::with_capacity(64);
    for byte in digest {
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
