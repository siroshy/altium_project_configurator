use serde::Serialize;

const SCHEMA_VERSION: u32 = 1;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockedModule {
    pub repository: String,
    pub tag: String,
    pub name: String,
    pub custom_name: Option<String>,
    pub original_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectLock<'a> {
    schema_version: u32,
    modules: &'a [LockedModule],
}

pub fn serialize(modules: &[LockedModule]) -> Result<Vec<u8>, serde_json::Error> {
    let mut json = serde_json::to_vec_pretty(&ProjectLock {
        schema_version: SCHEMA_VERSION,
        modules,
    })?;
    json.push(b'\n');
    Ok(json)
}
