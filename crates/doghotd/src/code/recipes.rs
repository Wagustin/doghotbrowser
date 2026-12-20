//! Persistent JSON store for named Code Mode JS recipes.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    code: String,
    desc: String,
    updated_ts: u64,
}

fn store_path() -> PathBuf {
    let dir = std::env::var("DOGHOT_PROFILE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "/tmp".to_owned());
    PathBuf::from(dir).join("recipes.json")
}

fn validate_name(name: &str) -> Result<(), String> {
    let ok = (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    ok.then_some(())
        .ok_or_else(|| "invalid recipe name: use 1..=64 ASCII [a-zA-Z0-9_-]".into())
}

fn now_ts() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn load_at(path: &Path) -> Result<BTreeMap<String, Entry>, String> {
    match fs::read_to_string(path) {
        Ok(raw) if raw.trim().is_empty() => Ok(BTreeMap::new()),
        Ok(raw) => serde_json::from_str(&raw).map_err(|e| format!("recipes read error: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("recipes io error: {e}")),
    }
}

fn write_at(path: &Path, map: &BTreeMap<String, Entry>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("recipes mkdir error: {e}"))?;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = path.with_extension(format!("json.tmp.{nanos}"));
    let body = serde_json::to_vec_pretty(map).map_err(|e| e.to_string())?;
    let res = fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(&body)?;
        f.sync_all()
    });
    if let Err(e) = res.and_then(|_| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("recipes write error: {e}"));
    }
    Ok(())
}

fn list_at(path: &Path) -> Result<Vec<Value>, String> {
    Ok(load_at(path)?
        .into_iter()
        .map(|(name, e)| json!({"name": name, "desc": e.desc, "updated_ts": e.updated_ts}))
        .collect())
}

fn get_at(path: &Path, name: &str) -> Result<String, String> {
    validate_name(name)?;
    load_at(path)?
        .get(name)
        .map(|e| e.code.clone())
        .ok_or_else(|| format!("recipe not found: {name}"))
}

fn save_at(path: &Path, name: &str, code: &str, desc: &str) -> Result<Value, String> {
    validate_name(name)?;
    let mut map = load_at(path)?;
    let updated_ts = now_ts();
    map.insert(
        name.to_owned(),
        Entry {
            code: code.to_owned(),
            desc: desc.to_owned(),
            updated_ts,
        },
    );
    write_at(path, &map)?;
    Ok(json!({"saved": name, "desc": desc, "updated_ts": updated_ts}))
}

fn delete_at(path: &Path, name: &str) -> Result<Value, String> {
    validate_name(name)?;
    let mut map = load_at(path)?;
    let deleted = map.remove(name).is_some();
    if deleted {
        write_at(path, &map)?;
    }
    Ok(json!({"deleted": deleted, "name": name}))
}

pub fn list() -> Result<Vec<Value>, String> {
    list_at(&store_path())
}
pub fn get(name: &str) -> Result<String, String> {
    get_at(&store_path(), name)
}
pub fn save(name: &str, code: &str, desc: &str) -> Result<Value, String> {
    save_at(&store_path(), name, code, desc)
}
pub fn delete(name: &str) -> Result<Value, String> {
    delete_at(&store_path(), name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crud_and_name_validation() {
        let p =
            std::env::temp_dir().join(format!("doghot_recipes_test_{}.json", std::process::id()));
        let _ = fs::remove_file(&p);
        assert!(save_at(&p, "", "1", "").is_err());
        assert!(save_at(&p, "../evil", "1", "").is_err());
        assert!(save_at(&p, &"a".repeat(65), "1", "").is_err());
        assert!(save_at(&p, "good-name_1", "return 42;", "test").is_ok());
        assert_eq!(get_at(&p, "good-name_1").unwrap(), "return 42;");
        let items = list_at(&p).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["name"], "good-name_1");
        assert_eq!(items[0]["desc"], "test");
        assert_eq!(delete_at(&p, "good-name_1").unwrap()["deleted"], true);
        assert!(get_at(&p, "good-name_1").is_err());
        let _ = fs::remove_file(&p);
    }
}
