//! The Starling target: a translated bundle ([`crate::bundle::write_group`]) made into the source
//! of a native Starling mod, which the launcher (or `cargo`) builds like any other `.smod`.
//!
//! The bundle's crates (the runtime, its API mapping, the mods' code, the engine) are carried as
//! they are, under `crates/`, and the mods' assets under `assets/`. What a bundle has for Sunrise
//! alone (its `sunrise-mixins` helpers and manifests) stays behind: `src/lib.rs` takes its place,
//! which listens to Starling's mod API and answers the runtime's `Host` from it
//! (`starling_host.rs`).
use std::fs;
use std::path::Path;

/// Starling's game version, and the Sunrise commit of its build, which a native mod names.
pub const GAME: &str = "26.3";
/// Starling 0.9.3's build commit.
pub const SUNRISE: &str = "e8f7d1528fd3384287110e52b62f770e0bae0df6";
/// The horizon-mixins revision Starling 0.9.3's SDK builds with.
pub const MIXINS: &str = "e59da9094f0c2fdda6c627fe9eff22dec6a906f0";

/// The link between the runtime and Starling's mod API, the same for every mod.
const HOST: &str = include_str!("starling_host.rs.txt");

/// The runtime's licence, which goes with every copy of it: the mod's own is another matter.
const LICENSE: &str = include_str!("../../../LICENSE");

/// What a mod says of itself in its manifest.
pub struct About {
    pub id: String,
    pub name: String,
    pub version: String,
    pub license: String,
    pub authors: String,
}

/// The id a Starling mod may have: lower-case letters, digits and `_`.
pub fn starling_id(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect()
}

/// A string as TOML writes one (a JSON string is a TOML basic string).
fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Copies folder `from` into `to`, whole.
fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for e in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?.flatten() {
        let (path, at) = (e.path(), to.join(e.file_name()));
        if path.is_dir() {
            copy_dir(&path, &at)?;
        } else {
            fs::copy(&path, &at).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// The bundle's folders that are crates of the engine.
fn is_crate(name: &str) -> bool {
    matches!(name, "runtime" | "mapping" | "engine") || name.starts_with("code-")
}

/// The file that marks a folder as a mod made here.
const MARK: &str = "LICENSE-JavaS";

/// Makes the bundle in `bundle` into a Starling mod's source in `out`: a new or empty folder, or
/// one an earlier run made. Any other is refused, for what is in it would be deleted.
pub fn write(bundle: &Path, out: &Path, about: &About) -> Result<(), String> {
    let id = starling_id(&about.id);
    let engine = format!("{}_translated_engine", about.id.replace('-', "_"));
    let holds = fs::read_dir(out).is_ok_and(|mut d| d.next().is_some());
    if holds && !out.join(MARK).is_file() {
        return Err(format!("{}: a pasta não está vazia e não foi gerada pelo JavaS; escolha outra", out.display()));
    }
    // What an earlier run made goes: a crate or asset this one doesn't have would stay.
    for made in ["crates", "assets", "src", "vendor"] {
        let dir = out.join(made);
        if dir.is_dir() {
            fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
    }
    let mut entries: Vec<_> = fs::read_dir(bundle)
        .map_err(|e| format!("{}: {e}", bundle.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();
    for dir in &entries {
        let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if is_crate(&name) {
            copy_dir(dir, &out.join("crates").join(&name))?;
        } else if (name == "content" || name.starts_with("content-")) && dir.join("assets").is_dir() {
            copy_dir(&dir.join("assets"), &out.join("assets"))?;
        }
    }
    let link = HOST.replace("__ENGINE__", &engine).replace("__ID__", &id);
    slim_down(&out.join("crates"))?;
    crate::bundle::write_vendor(out)?;
    rebase_vendor_paths(&out.join("crates"))?;
    let write = |path: &str, text: String| {
        let path = out.join(path);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
    };
    write(
        "Cargo.toml",
        format!(
            "[package]\nname = \"mod-{id}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[dependencies]\n\
             sunrise-mod-api = {{ path = \".sunrise/sdk/api/crates/sunrise-mod-api\" }}\n\
             {} = {{ path = \"crates/engine\" }}\n",
            engine.replace('_', "-")
        ),
    )?;
    write("sunrise-mod.toml", manifest(&id, about))?;
    write(MARK, LICENSE.to_owned())?;
    write("src/lib.rs", link)
}

/// The engine and mapping manifests of a bundle name the vendored crates one folder up
/// (`../vendor/...`); under a Starling mod's `crates/` they are one folder deeper.
fn rebase_vendor_paths(crates: &Path) -> Result<(), String> {
    for name in ["engine", "mapping"] {
        let manifest = crates.join(name).join("Cargo.toml");
        let Ok(text) = fs::read_to_string(&manifest) else { continue };
        if text.contains("\"../vendor/") {
            fs::write(&manifest, text.replace("\"../vendor/", "\"../../vendor/")).map_err(|e| format!("{}: {e}", manifest.display()))?;
        }
    }
    Ok(())
}

/// Leaves the runtime's tests out of the crates in `crates` ([`crate::slim`]).
fn slim_down(crates: &Path) -> Result<(), String> {
    for name in ["runtime", "mapping"] {
        let Ok(files) = fs::read_dir(crates.join(name).join("src")) else { continue };
        for path in files.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "rs")) {
            let failed = |e: std::io::Error| format!("{}: {e}", path.display());
            let text = fs::read_to_string(&path).map_err(failed)?;
            fs::write(&path, crate::slim::without_tests(&text)).map_err(failed)?;
        }
    }
    Ok(())
}

fn manifest(id: &str, about: &About) -> String {
    let mut s = format!(
        "# Generated by JavaS from the mod's NeoForge jar.\nid = \"{id}\"\nname = {}\nversion = {}\n\
         description = {}\n",
        quoted(&about.name),
        quoted(&about.version),
        quoted(&format!("{}, translated from its NeoForge jar by JavaS.", about.name)),
    );
    if !about.authors.is_empty() {
        s.push_str(&format!("authors = [{}]\n", quoted(&about.authors)));
    }
    if !about.license.is_empty() {
        s.push_str(&format!("license = {}\n", quoted(&about.license)));
    }
    s.push_str(&format!(
        "api = \"0.2\"\nside = \"client\"\n\n[native]\ngame = \"{GAME}\"\nsunrise = \"{SUNRISE}\"\nmixins = \"{MIXINS}\"\n"
    ));
    s
}

/// What the jar at `jar` says of itself (`META-INF/neoforge.mods.toml`), `id` being its mod's.
pub fn about(jar: &Path, id: &str) -> About {
    let metadata = crate::mod_metadata(jar).into_iter().find(|m| m.0 == id);
    let (version, name) = metadata.map(|m| (m.1, m.2)).unwrap_or_default();
    let toml = crate::mods_toml(jar).unwrap_or_default();
    let field = |key: &str| {
        toml.lines()
            .filter_map(|l| l.trim().split_once('='))
            .find(|(k, _)| k.trim() == key)
            .map(|(_, v)| v.split('#').next().unwrap_or("").trim().trim_matches('"').to_owned())
            .unwrap_or_default()
    };
    About {
        id: id.to_owned(),
        name: if name.is_empty() { id.to_owned() } else { name },
        version: if version.is_empty() { "0.1.0".to_owned() } else { version },
        license: field("license"),
        authors: field("authors"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bundle becomes a mod: its crates and assets are carried, what is Sunrise's alone is not,
    /// and a crate an earlier translation made is gone.
    #[test]
    fn a_bundle_becomes_a_starling_mod() {
        let dir = std::env::temp_dir().join(format!("javas-starling-{}", std::process::id()));
        let (bundle, out) = (dir.join("bundle"), dir.join("mod"));
        let put = |path: std::path::PathBuf, text: &str| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        put(bundle.join("engine/src/lib.rs"), "engine");
        put(bundle.join("code-a/src/lib.rs"), "code");
        put(bundle.join("content/assets/my-mod/lang/en_us.json"), "{}");
        put(bundle.join("sunrise-mixin.toml"), "sunrise");
        put(bundle.join("frame.rs"), "sunrise");
        put(out.join("crates/code-old/src/lib.rs"), "old");
        put(out.join(MARK), "");
        let about = About {
            id: "my-mod".into(),
            name: "My \"Mod\"".into(),
            version: "1.2.3".into(),
            license: "MIT".into(),
            authors: String::new(),
        };
        write(&bundle, &out, &about).unwrap();
        assert!(out.join("crates/engine/src/lib.rs").is_file());
        assert!(out.join("crates/code-a/src/lib.rs").is_file());
        assert!(out.join("assets/my-mod/lang/en_us.json").is_file());
        assert!(out.join("LICENSE-JavaS").is_file());
        assert!(!out.join("crates/code-old").exists());
        assert!(!out.join("sunrise-mixin.toml").exists() && !out.join("frame.rs").exists());
        let manifest = fs::read_to_string(out.join("sunrise-mod.toml")).unwrap();
        assert!(manifest.contains("id = \"my_mod\"\nname = \"My \\\"Mod\\\"\"\nversion = \"1.2.3\"\n"));
        let lib = fs::read_to_string(out.join("src/lib.rs")).unwrap();
        assert!(lib.contains("my_mod_translated_engine") && !lib.contains("__"));
        // Somebody's own project is left as it is.
        let own = dir.join("own");
        put(own.join("src/lib.rs"), "mine");
        assert!(write(&bundle, &own, &about).is_err());
        assert_eq!(fs::read_to_string(own.join("src/lib.rs")).unwrap(), "mine");
        assert_eq!(fs::read_dir(&own).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The crates Starling 0.9.3's lock lacks (`fancy-regex` and its bit-set/bit-vec closure) travel
    /// in both outputs under `vendor/`, and the engine and mapping manifests name them by an
    /// in-package path rather than a registry version, with only keys the validator accepts.
    #[test]
    fn a_bundle_and_its_starling_mod_vendor_the_missing_crates() {
        let dir = std::env::temp_dir().join(format!("javas-starling-vendor-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (bundle, out) = (dir.join("bundle"), dir.join("mod"));
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file("META-INF/neoforge.mods.toml", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut zip, b"modLoader=\"javafml\"\n[[mods]]\nmodId=\"my-mod\"\n").unwrap();
        let jar = dir.join("my-mod.jar");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&jar, zip.finish().unwrap().into_inner()).unwrap();
        crate::bundle::write_group(&[jar.as_path()], &[], &bundle, None).unwrap();
        let about = About {
            id: "my-mod".into(),
            name: "My Mod".into(),
            version: "1.2.3".into(),
            license: "MIT".into(),
            authors: String::new(),
        };
        write(&bundle, &out, &about).unwrap();
        let allowed = ["default-features", "features", "optional", "package", "path", "version"];
        let check_dependencies = |manifest: &toml::Table, text: &str| {
            assert!(!manifest.contains_key("build-dependencies"), "{text}");
            if let Some(deps) = manifest.get("dependencies").and_then(toml::Value::as_table) {
                for (name, dep) in deps {
                    let Some(dep) = dep.as_table() else { continue };
                    assert!(!dep.contains_key("git"), "{name} in {text}");
                    for key in dep.keys() {
                        assert!(allowed.contains(&key.as_str()), "forbidden dependency key {key:?} of {name} in {text}");
                    }
                }
            }
        };
        for root in [&bundle, &out] {
            let prefix = if root == &bundle { "../vendor/" } else { "../../vendor/" };
            let expected_path = format!("{prefix}fancy-regex");
            for name in ["engine", "mapping"] {
                let path = if root == &bundle { format!("{name}/Cargo.toml") } else { format!("crates/{name}/Cargo.toml") };
                let text = fs::read_to_string(root.join(&path)).unwrap();
                let manifest: toml::Table = text.parse().unwrap();
                check_dependencies(&manifest, &text);
                let fancy = manifest["dependencies"]["fancy-regex"].as_table().unwrap();
                assert_eq!(fancy["path"].as_str(), Some(expected_path.as_str()), "{text}");
                assert!(fancy.get("version").is_none(), "{text}");
                if root == &out {
                    let mut keys: Vec<&str> = fancy.keys().map(String::as_str).collect();
                    keys.sort();
                    assert_eq!(keys, ["default-features", "features", "path"], "{text}");
                }
            }
            for (krate, licenses) in [
                ("fancy-regex", &["LICENSE"][..]),
                ("bit-set", &["LICENSE-APACHE", "LICENSE-MIT"][..]),
                ("bit-vec", &["LICENSE-APACHE", "LICENSE-MIT"][..]),
            ] {
                let base = root.join("vendor").join(krate);
                assert!(base.join("Cargo.toml").is_file(), "{}", base.display());
                assert!(base.join("src/lib.rs").is_file(), "{}", base.display());
                if krate == "fancy-regex" {
                    // `src/lib.rs` includes these in its crate docs.
                    assert!(base.join("docs/main.md").is_file() && base.join("docs/subroutines/4_recursion.md").is_file());
                }
                assert!(!base.join("build.rs").exists(), "{}", base.display());
                for license in licenses {
                    let p = base.join(license);
                    assert!(p.is_file() && fs::metadata(&p).unwrap().len() > 0, "{}", p.display());
                }
                let text = fs::read_to_string(base.join("Cargo.toml")).unwrap();
                let manifest: toml::Table = text.parse().unwrap();
                check_dependencies(&manifest, &text);
            }
            let vendor_manifest = |krate: &str| -> toml::Table {
                fs::read_to_string(root.join("vendor").join(krate).join("Cargo.toml")).unwrap().parse().unwrap()
            };
            let fancy = vendor_manifest("fancy-regex");
            assert_eq!(fancy["dependencies"]["bit-set"]["path"].as_str(), Some("../bit-set"));
            assert!(fancy["dependencies"]["bit-set"].get("version").is_none());
            let bit_set = vendor_manifest("bit-set");
            assert_eq!(bit_set["dependencies"]["bit-vec"]["path"].as_str(), Some("../bit-vec"));
            assert!(bit_set["dependencies"]["bit-vec"].get("version").is_none());
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The manifest targets Starling 0.9.3: its build commit and the pinned horizon-mixins revision.
    #[test]
    fn the_manifest_targets_starling_0_9_3() {
        let about = About {
            id: "my-mod".into(),
            name: "My Mod".into(),
            version: "1.2.3".into(),
            license: "MIT".into(),
            authors: String::new(),
        };
        let manifest = manifest("my_mod", &about);
        assert!(manifest.contains("api = \"0.2\"\n"), "{manifest}");
        assert!(manifest.contains("side = \"client\"\n"), "{manifest}");
        assert!(
            manifest.contains(
                "[native]\ngame = \"26.3\"\n\
                 sunrise = \"e8f7d1528fd3384287110e52b62f770e0bae0df6\"\n\
                 mixins = \"e59da9094f0c2fdda6c627fe9eff22dec6a906f0\"\n"
            ),
            "{manifest}"
        );
    }
}
