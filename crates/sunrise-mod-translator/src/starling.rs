//! The Starling target: a translated bundle ([`crate::bundle::write_group`]) made into the source
//! of a native Starling mod, which the launcher (or `cargo`) builds like any other `.smod`.
//!
//! The bundle's crates (the runtime, its API mapping, the mods' code, the engine) are carried as
//! they are, under `crates/`, and the mods' assets under `assets/`. What a bundle has for Sunrise
//! alone (its `sunrise-mixins` helpers and manifests) stays behind: `src/lib.rs` takes its place,
//! which listens to Starling's mod API and answers the runtime's `Host` from it
//! (`starling_host.rs`).
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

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

/// Folders of a mod project that Starling 0.9.3 never packages (`NOT_PACKAGED` in
/// `sunrise-mod-source`). Only the root `target` is skipped, as Cargo only skips that one.
const NOT_PACKAGED: [&str; 4] = [".git", "target", ".sunrise", ".cargo"];

/// Whether a `/`-separated entry is in one of [`NOT_PACKAGED`]'s folders.
fn not_packaged(name: &str) -> bool {
    let mut parts = name.split('/');
    let first = parts.next().unwrap_or_default();
    NOT_PACKAGED.contains(&first)
        || parts.any(|part| part != "target" && NOT_PACKAGED.contains(&part))
}

/// Whether any path component starts with `.` (what Cargo leaves out unless `include` is set).
fn hidden(name: &str) -> bool {
    name.split('/').any(|part| part.starts_with('.'))
}

/// A resolved output path, comparing against the canonical source folder even when the output
/// does not exist yet.
fn absolute(path: &Path) -> Result<PathBuf, String> {
    let base = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_err(|e| e.to_string())?.join(path)
    };
    let mut out = PathBuf::new();
    for component in base.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    Ok(out)
}

fn output_path(path: &Path) -> Result<PathBuf, String> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    match fs::canonicalize(parent) {
        Ok(parent) => {
            let name = path.file_name().ok_or_else(|| format!("{}: destino inválido", path.display()))?;
            Ok(parent.join(name))
        }
        Err(_) => absolute(path),
    }
}

/// The `path = "..."` values in a Cargo manifest's dependency tables, as written.
fn dependency_paths(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(offset) = text[from..].find("path") {
        let at = from + offset;
        from = at + 4;
        let boundary = at == 0 || {
            let c = bytes[at - 1];
            !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
        };
        if !boundary {
            continue;
        }
        let mut rest = text[from..].chars().peekable();
        while rest.peek().is_some_and(|c| c.is_whitespace()) {
            rest.next();
        }
        if rest.next() != Some('=') {
            continue;
        }
        while rest.peek().is_some_and(|c| c.is_whitespace()) {
            rest.next();
        }
        let Some(quote) = rest.next().filter(|q| *q == '"' || *q == '\'') else {
            continue;
        };
        let mut value = String::new();
        for c in rest {
            if c == quote {
                break;
            }
            value.push(c);
        }
        found.push(value);
    }
    found
}

/// A dependency path from the manifest of `base` as a package-relative `/` path. `None` for the
/// SDK under `.sunrise/`, which the native build replaces.
fn dependency_folder(base: &str, path: &str) -> Result<Option<String>, String> {
    if path.starts_with('/') || path.starts_with('\\') || path.as_bytes().get(1) == Some(&b':') {
        return Err(format!("{}: dependency path {path:?} leaves the package", if base.is_empty() { "Cargo.toml".to_owned() } else { format!("{base}/Cargo.toml") }));
    }
    let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    let label = if base.is_empty() { "Cargo.toml".to_owned() } else { format!("{base}/Cargo.toml") };
                    return Err(format!("{label}: dependency path {path:?} leaves the package"));
                }
            }
            part => parts.push(part),
        }
    }
    if path.starts_with(".sunrise/") || parts.first() == Some(&".sunrise") {
        return Ok(None);
    }
    if parts.is_empty() {
        return Ok(None);
    }
    Ok(Some(parts.join("/")))
}

/// The dependency tables of a manifest (`[dependencies]`, `[build-dependencies]`,
/// `[dev-dependencies]`, `[dependencies.<name>]` and `[target.*.dependencies]`), so that a `path`
/// key of `[lib]` or another table is not mistaken for a path dependency.
fn dependency_tables(text: &str) -> String {
    const TABLES: [&str; 3] = ["dependencies", "build-dependencies", "dev-dependencies"];
    let mut in_dependencies = false;
    let mut out = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            let header = trimmed.trim_start_matches('[').trim_end_matches(']');
            in_dependencies = header
                .split('.')
                .any(|part| TABLES.contains(&part.trim().trim_matches(['"', '\''])));
            continue;
        }
        if in_dependencies {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn add_dependency_folders(manifest: &Path, base: &str, wanted: &mut Vec<String>, seen: &mut HashSet<String>) -> Result<(), String> {
    let text = fs::read_to_string(manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    for path in dependency_paths(&dependency_tables(&text)) {
        if let Some(folder) = dependency_folder(base, &path)? {
            if seen.insert(folder.clone()) {
                wanted.push(folder);
            }
        }
    }
    Ok(())
}

/// Prebuilt object code refused in a source entry, by its first bytes (Starling's `binary_kind`).
fn binary_kind(head: &[u8]) -> Option<&'static str> {
    let pe = head.starts_with(b"MZ")
        && head.get(0x3c..0x40).is_some_and(|at| {
            let at = u32::from_le_bytes([at[0], at[1], at[2], at[3]]) as usize;
            head.get(at..at.saturating_add(4)) == Some(&b"PE\0\0"[..])
        });
    match head {
        [0x7f, b'E', b'L', b'F', ..] => Some("ELF"),
        [0xfe, 0xed, 0xfa, 0xce | 0xcf, ..] | [0xce | 0xcf, 0xfa, 0xed, 0xfe, ..] => Some("Mach-O"),
        [0xca, 0xfe, 0xba, 0xbe, ..] | [0xbe, 0xba, 0xfe, 0xca, ..] => Some("Mach-O universal binary or Java class file"),
        [0xca, 0xfe, 0xba, 0xbf, ..] | [0xbf, 0xba, 0xfe, 0xca, ..] => Some("Mach-O 64-bit universal binary"),
        [0, b'a', b's', b'm', ..] => Some("WebAssembly"),
        _ if pe => Some("PE"),
        _ if head.starts_with(b"!<arch>\n") => Some("ar archive"),
        _ => None,
    }
}

/// What a folder walk found: package entries and nested Cargo packages not yet walked.
struct Found {
    files: Vec<(String, PathBuf, bool)>,
    nested: HashMap<String, PathBuf>,
}

fn walk_dir(dir: &Path, prefix: &str, content: bool, found: &mut Found) -> Result<(), String> {
    let read = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in read {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|name| !name.contains('\\')).map(str::to_owned) else {
            continue;
        };
        let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        if hidden(&rel) || not_packaged(&format!("{rel}/")) {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.is_dir() {
            if prefix.is_empty() && name == "page" {
                continue;
            }
            let content = content || (prefix.is_empty() && matches!(name.as_str(), "assets" | "data" | "runtime"));
            if !content && path.join("Cargo.toml").is_file() {
                found.nested.insert(rel, path);
            } else {
                walk_dir(&path, &rel, content, found).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            continue;
        }
        if !meta.is_file() {
            return Err(format!("{}: tipo de arquivo não suportado", path.display()));
        }
        if prefix.is_empty() && matches!(name.as_str(), "sunrise-mod.toml" | "uses.json" | "page.toml") {
            continue;
        }
        let source = !content && !(prefix.is_empty() && name == "icon.png");
        found.files.push((rel, path, source));
    }
    Ok(())
}

fn read_head(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut head = vec![0u8; 1024];
    let mut read = 0;
    while read < head.len() {
        let n = file.read(&mut head[read..]).map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        read += n;
    }
    head.truncate(read);
    Ok(head)
}

/// Packages the generated Starling mod source folder `from` into the `.smod` zip at `to`, matching
/// Starling 0.9.3's `Package::pack_directory`: the manifest first, then the selected files sorted
/// by `/`-separated name, deflated, with no directory entries and no files from [`NOT_PACKAGED`],
/// dot-paths, page files, `uses.json` or unnamed nested packages. Writes through a temporary file
/// in the output folder and replaces `to` only when complete. Returns the number of entries.
pub fn package(from: &Path, to: &Path) -> Result<usize, String> {
    let meta = fs::symlink_metadata(from).map_err(|e| format!("{}: {e}", from.display()))?;
    if !meta.is_dir() {
        return Err(format!("{}: não é uma pasta de mod do Starling", from.display()));
    }
    let manifest = from.join("sunrise-mod.toml");
    match fs::symlink_metadata(&manifest) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => return Err(format!("{}: sunrise-mod.toml precisa ser um arquivo comum", manifest.display())),
        Err(e) => return Err(format!("{}: não é uma pasta de mod do Starling: falta sunrise-mod.toml ({e})", from.display())),
    }
    match fs::symlink_metadata(from.join("Cargo.toml")) {
        Ok(meta) if !meta.is_file() => return Err(format!("{}: Cargo.toml precisa ser um arquivo comum", from.join("Cargo.toml").display())),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", from.join("Cargo.toml").display())),
    }
    match fs::symlink_metadata(from.join("src")) {
        Ok(meta) if !meta.is_dir() => return Err(format!("{}: src precisa ser uma pasta", from.join("src").display())),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", from.join("src").display())),
    }
    let source = fs::canonicalize(from).map_err(|e| format!("{}: {e}", from.display()))?;
    let out = output_path(to)?;
    if out == source || out.starts_with(&source) {
        return Err(format!("{}: o arquivo .smod não pode ficar dentro da pasta do mod", to.display()));
    }
    if fs::symlink_metadata(to).is_ok_and(|meta| meta.is_dir()) {
        return Err(format!("{}: o destino é uma pasta, não um arquivo .smod", to.display()));
    }

    let mut found = Found { files: Vec::new(), nested: HashMap::new() };
    walk_dir(from, "", false, &mut found)?;
    let mut wanted = Vec::new();
    let mut seen = HashSet::new();
    if from.join("Cargo.toml").is_file() {
        add_dependency_folders(&from.join("Cargo.toml"), "", &mut wanted, &mut seen)?;
    }
    let mut next = 0;
    while next < wanted.len() {
        let folder = wanted[next].clone();
        next += 1;
        let Some(dir) = found.nested.remove(&folder) else {
            return Err(format!("{folder}: a pasta da dependência de caminho não está no pacote"));
        };
        add_dependency_folders(&dir.join("Cargo.toml"), &folder, &mut wanted, &mut seen)?;
        walk_dir(&dir, &folder, false, &mut found)?;
    }
    for (name, path, source) in &found.files {
        if *source {
            let head = read_head(path)?;
            if let Some(kind) = binary_kind(&head) {
                return Err(format!("{name}: arquivo binário pré-compilado ({kind}) não pode ir no pacote"));
            }
        }
    }
    let mut files = found.files;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut lowercase = HashMap::from([("sunrise-mod.toml".to_owned(), "sunrise-mod.toml")]);
    for (name, _, _) in &files {
        if let Some(other) = lowercase.insert(name.to_lowercase(), name.as_str()) {
            return Err(format!("{other} and {name} differ only by case, which a Windows or macOS extraction cannot keep apart"));
        }
    }
    let manifest_bytes = fs::read(&manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;

    let parent = to.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let base = to.file_name().ok_or_else(|| format!("{}: destino inválido", to.display()))?.to_string_lossy().into_owned();
    let mut temp = parent.join(format!(".{base}.tmp-{}", std::process::id()));
    let mut suffix = 0usize;
    while temp.exists() {
        suffix += 1;
        temp = parent.join(format!(".{base}.tmp-{}-{suffix}", std::process::id()));
    }
    let write = (|| -> Result<(), String> {
        let file = fs::File::create(&temp).map_err(|e| format!("{}: {e}", temp.display()))?;
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        let zerr = |e: zip::result::ZipError| e.to_string();
        let mut put = |name: &str, bytes: &[u8]| -> Result<(), String> {
            zip.start_file(name, options).map_err(zerr)?;
            zip.write_all(bytes).map_err(|e| e.to_string())
        };
        put("sunrise-mod.toml", &manifest_bytes)?;
        for (name, path, _) in &files {
            let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            put(name, &bytes)?;
        }
        let file = zip.finish().map_err(zerr)?;
        file.sync_all().map_err(|e| format!("{}: {e}", temp.display()))
    })();
    if let Err(e) = write {
        let _ = fs::remove_file(&temp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&temp, to) {
        let _ = fs::remove_file(&temp);
        return Err(format!("{}: {e}", to.display()));
    }
    Ok(1 + files.len())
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
    write("src/lib.rs", link)?;
    // The mapping tables are generated for every mod; keep only the part this mod names.
    crate::tables::prune(out)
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
    use std::io::Read;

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
        assert!(lib.contains("fn register_gui_layers("), "the generated host registers HUD layers");
        assert!(lib.contains("RegisterGuiLayersEvent"), "with Starling's layer event");
        assert!(lib.contains("glue::register_gui_layers("), "through the compat layer bridge");
        assert!(lib.contains("glue::gui_layer_draw("), "drawing each native layer callback");
        assert!(lib.contains("fn register(&self, registrar:"), "the generated host registers keys and config screens");
        assert!(lib.contains("glue::key_declarations(") && lib.contains("register_key_mapping("), "forwarding RegisterKeyMappingsEvent to Starling");
        assert!(lib.contains("register_config_screen(") && lib.contains("glue::prepare_config_screen("), "forwarding IConfigScreenFactory to Starling");
        assert!(lib.contains("fn screen_init_post(") && lib.contains("glue::screen_init_post("), "screen init-post bridge");
        assert!(lib.contains("fn screen_render_post(") && lib.contains("glue::screen_render("), "screen render bridge");
        assert!(lib.contains("fn screen_mouse_button_pressed_pre(") && lib.contains("screens::Input::Press("), "screen mouse input bridge");
        assert!(lib.contains("fn screen_key_pressed_pre(") && lib.contains("screens::Input::Key("), "screen key input bridge");
        assert!(lib.contains("fn screen_closing(") && lib.contains("glue::screen_closing("), "screen closing bridge");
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

    fn put(path: std::path::PathBuf, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// A generated mod folder becomes a deterministic `.smod` zip: the manifest first, then every
    /// packaged file sorted by name, with no directory entries and none of Starling's excluded
    /// paths.
    #[test]
    fn a_mod_folder_becomes_a_smod_package() {
        let dir = std::env::temp_dir().join(format!("javas-starling-package-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let root = dir.join("mod");
        put(
            root.join("sunrise-mod.toml"),
            b"id = \"my_mod\"\nname = \"My Mod\"\nversion = \"1.2.3\"\napi = \"0.2\"\nside = \"client\"\n[native]\ngame = \"26.3\"\n",
        );
        put(
            root.join("Cargo.toml"),
            b"[package]\nname = \"mod-my_mod\"\nversion = \"0.1.0\"\n[lib]\npath = \"src/lib.rs\"\n[dependencies]\ncrates = { path = \"crates/engine\" }\nsdk = { path = \".sunrise/sdk/api/crates/sunrise-mod-api\" }\n",
        );
        put(root.join("LICENSE-JavaS"), b"license text\n");
        put(root.join("Cargo.lock"), b"# lock\n");
        put(root.join("src/lib.rs"), b"fn host() {}\n");
        put(root.join("assets/my-mod/lang/en_us.json"), b"{\"key\":\"value\"}\n");
        put(
            root.join("crates/engine/Cargo.toml"),
            b"[package]\nname = \"engine\"\n[dependencies]\nfoo = { path = \"../../vendor/foo\" }\n",
        );
        put(root.join("crates/engine/src/lib.rs"), b"pub fn engine() {}\n");
        put(root.join("vendor/foo/Cargo.toml"), b"[package]\nname = \"foo\"\n");
        put(root.join("vendor/foo/src/lib.rs"), b"pub fn foo() {}\n");
        // A nested package no packaged manifest names as a path dependency stays out.
        put(root.join("crates/unused/Cargo.toml"), b"[package]\nname = \"unused\"\n");
        put(root.join("crates/unused/src/lib.rs"), b"unused");
        // What Starling leaves out of a package, and folder-own files.
        put(root.join("uses.json"), b"{}\n");
        put(root.join("page.toml"), b"title = \"page\"\n");
        put(root.join("page/cover.png"), b"page");
        put(root.join("target/debug/junk.rs"), b"junk");
        put(root.join(".sunrise/sdk/api/crates/sunrise-mod-api/src/lib.rs"), b"junk");
        put(root.join(".git/config"), b"junk");
        put(root.join(".cargo/config.toml"), b"junk");
        put(root.join(".hidden"), b"junk");
        put(root.join(".DS_Store"), b"junk");
        put(root.join("src/.tmp.swp"), b"junk");

        let out = dir.join("out.smod");
        let count = package(&root, &out).unwrap();
        let expected = [
            "sunrise-mod.toml",
            "Cargo.lock",
            "Cargo.toml",
            "LICENSE-JavaS",
            "assets/my-mod/lang/en_us.json",
            "crates/engine/Cargo.toml",
            "crates/engine/src/lib.rs",
            "src/lib.rs",
            "vendor/foo/Cargo.toml",
            "vendor/foo/src/lib.rs",
        ];
        assert_eq!(count, expected.len());
        let mut zip = zip::ZipArchive::new(fs::File::open(&out).unwrap()).unwrap();
        let names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
        assert_eq!(names, expected);
        for index in 0..zip.len() {
            let entry = zip.by_index(index).unwrap();
            assert!(!entry.is_dir(), "{} is a directory entry", entry.name().unwrap());
            assert_eq!(entry.compression(), zip::CompressionMethod::Deflated);
        }
        let mut manifest = String::new();
        zip.by_name("sunrise-mod.toml").unwrap().read_to_string(&mut manifest).unwrap();
        assert!(manifest.starts_with("id = \"my_mod\"\n"));

        // The same folder makes the same bytes, and replaces an existing output only on success.
        let out2 = dir.join("out2.smod");
        assert_eq!(package(&root, &out2).unwrap(), expected.len());
        assert_eq!(fs::read(&out).unwrap(), fs::read(&out2).unwrap());
        fs::write(&out2, "old").unwrap();
        assert_eq!(package(&root, &out2).unwrap(), expected.len());
        assert_eq!(fs::read(&out).unwrap(), fs::read(&out2).unwrap());
        assert!(fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(".tmp")));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Missing folders and manifests, and an output inside the source folder, are refused
    /// without creating or damaging anything.
    #[test]
    fn packaging_refuses_bad_folders_and_unsafe_outputs() {
        let dir = std::env::temp_dir().join(format!("javas-starling-package-errors-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let out = dir.join("out.smod");
        let missing = dir.join("missing");
        let err = package(&missing, &out).unwrap_err();
        assert!(err.contains("missing"), "{err}");
        assert!(!out.exists());

        let bare = dir.join("bare");
        fs::create_dir_all(&bare).unwrap();
        fs::write(bare.join("src.rs"), "junk").unwrap();
        let err = package(&bare, &out).unwrap_err();
        assert!(err.contains("sunrise-mod.toml"), "{err}");
        assert!(!out.exists());

        // A file where the source folder should be is not a folder either.
        let file = dir.join("a-file");
        fs::write(&file, "not a folder").unwrap();
        assert!(package(&file, &out).is_err());

        let root = dir.join("mod");
        put(root.join("sunrise-mod.toml"), b"id = \"my_mod\"\n");
        put(root.join("Cargo.toml"), b"[package]\nname = \"my_mod\"\n");
        put(root.join("src/lib.rs"), b"fn host() {}\n");
        let before: Vec<_> = fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name()).collect();

        let inside = root.join("mod.smod");
        assert!(package(&root, &inside).is_err());
        assert!(!inside.exists());
        assert!(package(&root, &root).is_err());

        let existing_dir = dir.join("existing-dir");
        fs::create_dir_all(&existing_dir).unwrap();
        assert!(package(&root, &existing_dir).is_err());
        assert!(existing_dir.is_dir());

        // A failed pack leaves an existing output (and the source folder) as they were.
        fs::write(&out, "old").unwrap();
        assert!(package(&bare, &out).is_err());
        assert_eq!(fs::read_to_string(&out).unwrap(), "old");
        let after: Vec<_> = fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(before, after);
        assert!(fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(".tmp")));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A source entry carrying prebuilt object code, or two entries that differ only by case, are
    /// refused as Starling's packer refuses them.
    #[test]
    fn packaging_refuses_binary_sources_and_case_twins() {
        let dir = std::env::temp_dir().join(format!("javas-starling-package-refusals-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let root = dir.join("mod");
        put(root.join("sunrise-mod.toml"), b"id = \"my_mod\"\n");
        put(root.join("Cargo.toml"), b"[package]\nname = \"my_mod\"\n");
        put(root.join("src/lib.rs"), b"fn host() {}\n");
        put(root.join("src/prebuilt.c"), b"\x7fELF\x02\x01\x01\0");
        let out = dir.join("out.smod");
        let err = package(&root, &out).unwrap_err();
        assert!(err.contains("src/prebuilt.c") && err.contains("ELF"), "{err}");
        assert!(!out.exists());

        fs::remove_file(root.join("src/prebuilt.c")).unwrap();
        put(root.join("src/Upper.rs"), b"pub fn upper() {}\n");
        put(root.join("src/upper.rs"), b"pub fn lower() {}\n");
        let err = package(&root, &out).unwrap_err();
        assert!(err.contains("differ only by case"), "{err}");
        assert!(!out.exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
