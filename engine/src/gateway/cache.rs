use super::*;
use std::{
    fs::OpenOptions,
    hash::{DefaultHasher, Hash, Hasher},
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
fn read(path: &Path) -> Option<(bool, Value)> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let m = file.metadata().ok()?;
    if !secret::private(&m) {
        return None;
    }
    let age = m.modified().ok()?.elapsed().ok()?;
    let mut data = vec![];
    file.take(8388608).read_to_end(&mut data).ok()?;
    let models: BTreeMap<String, Model> = serde_json::from_slice(&data).ok()?;
    models
        .keys()
        .all(|id| identifier(id))
        .then(|| (age.as_secs() < 900, json!(models)))
}
impl Route {
    pub fn catalog(&self, name: &str, dir: &Path) -> Result<Value> {
        self.validate(name)?;
        ensure!(dir.is_absolute(), "absolute cache path required");
        let mut hash = DefaultHasher::new();
        (
            name,
            &self.base,
            &self.list_path,
            &self.key,
            self.summary().to_string(),
        )
            .hash(&mut hash);
        let file = format!("{:016x}.catalog", hash.finish());
        let cached = read(&dir.join(&file));
        if let Some((true, models)) = cached {
            let mut v = self.summary();
            v["models"] = models;
            v["cache"] = json!("fresh");
            return Ok(v);
        }
        let mut v = self.probe(name, false)?;
        if v["catalog"]["status"] == "ok" {
            let saved =
                secret::write_private(dir, &file, &serde_json::to_vec(&v["models"])?).is_ok();
            v["cache"] = json!(if saved { "updated" } else { "unavailable" });
        } else if let Some((false, models)) = cached
            && matches!(
                v["catalog"]["status"].as_str(),
                Some("timeout" | "transport" | "http-error")
            )
        {
            v["models"] = models;
            v["cache"] = json!("stale");
        }
        Ok(v)
    }
}
