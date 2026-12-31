use super::AppId;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Resolve only observed app IDs. Keep successful lookups in memory.
#[derive(Default)]
pub struct GameNames {
    roots: Vec<PathBuf>,
    cache: BTreeMap<AppId, String>,
    saved: BTreeMap<AppId, String>,
}

impl GameNames {
    pub fn discover() -> Self {
        let mut roots = Vec::new();
        if let Some(data) = env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        {
            roots.push(data.join("Steam"));
        }
        if let Some(home) = env::home_dir() {
            roots.push(home.join(".steam/steam"));
            roots.push(home.join(".local/share/Steam"));
        }
        Self {
            roots,
            ..Self::default()
        }
    }

    /// Prefer a current manifest, but keep the last known name after uninstall.
    pub(crate) fn remember(&mut self, id: AppId, name: String) {
        if !name.is_empty() && !name.contains(char::is_control) {
            self.saved.insert(id, name);
        }
    }

    pub fn name(&mut self, id: AppId) -> String {
        if let Some(name) = self.cache.get(&id) {
            return name.clone();
        }
        for root in &self.roots {
            if let Some(name) = lookup(root, id) {
                self.cache.insert(id, name.clone());
                return name;
            }
        }
        self.saved
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("Steam app {id}"))
    }
}

fn lookup(root: &Path, id: AppId) -> Option<String> {
    let directory = root.join("steamapps");
    let file = format!("appmanifest_{id}.acf");
    if let Some(name) = manifest_name(&directory.join(&file), id) {
        return Some(name);
    }

    let text = fs::read_to_string(directory.join("libraryfolders.vdf")).ok()?;
    let folders = keyvalues_parser::parse(&text).ok()?;
    if !folders.key.eq_ignore_ascii_case("libraryfolders") {
        return None;
    }
    folders.value.get_obj()?.iter().find_map(|(index, values)| {
        index.parse::<u32>().ok()?;
        let library = values.first()?;
        let path = library
            .get_str()
            .or_else(|| library.get_obj()?.get("path")?.first()?.get_str())?;
        let path = Path::new(path);
        if !path.is_absolute() {
            return None;
        }
        manifest_name(&path.join("steamapps").join(&file), id)
    })
}

fn manifest_name(path: &Path, id: AppId) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let manifest = keyvalues_parser::parse(&text).ok()?;
    if !manifest.key.eq_ignore_ascii_case("AppState") {
        return None;
    }
    let fields = manifest.value.get_obj()?;
    let field = |key: &str| fields.get(key)?.first()?.get_str();
    if field("appid")?.parse::<AppId>().ok()? != id {
        return None;
    }
    let name = field("name")?.trim();
    // Only print a single line of plain text from a local manifest.
    if name.is_empty() || name.contains(char::is_control) {
        return None;
    }
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_and_caches_names_from_secondary_libraries() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("steamapps");
        let extra = dir.path().join("Second library");
        fs::create_dir(&steam).unwrap();
        fs::create_dir_all(extra.join("steamapps")).unwrap();
        fs::write(
            steam.join("libraryfolders.vdf"),
            format!(
                r#""libraryfolders" {{ "1" {{ "path" "{}" "apps" {{ "440" "123" }} }} }}"#,
                extra.display()
            ),
        )
        .unwrap();
        let file = extra.join("steamapps/appmanifest_440.acf");
        let mut names = GameNames {
            roots: vec![dir.path().to_owned()],
            ..Default::default()
        };
        let id = AppId::new(440).unwrap();
        assert_eq!(names.name(id), "Steam app 440");
        fs::write(&file, r#""AppState" { "appid" "440" "name" "Game Δ" }"#).unwrap();
        assert_eq!(names.name(id), "Game Δ");
        fs::remove_file(file).unwrap();
        assert_eq!(names.name(id), "Game Δ");
    }

    #[test]
    fn invalid_manifests_do_not_prevent_later_resolution() {
        let dir = tempfile::tempdir().unwrap();
        let steam = dir.path().join("steamapps");
        fs::create_dir(&steam).unwrap();
        let file = steam.join("appmanifest_440.acf");
        let mut names = GameNames {
            roots: vec![dir.path().to_owned()],
            ..Default::default()
        };
        let id = AppId::new(440).unwrap();
        for invalid in [
            "broken",
            r#""AppState" { "appid" "4400" "name" "Other" }"#,
            r#""AppState" { "appid" "440" "name" " " }"#,
            r#""AppState" { "appid" "440" "name" "bad\nname" }"#,
        ] {
            fs::write(&file, invalid).unwrap();
            assert_eq!(names.name(id), "Steam app 440");
        }
        fs::write(file, r#""AppState" { "appid" "440" "name" "Local" }"#).unwrap();
        assert_eq!(names.name(id), "Local");
    }
}
