//! Shared module specifier & package resolution across ESM, CommonJS, and Bundler.

use std::path::{Component, Path, PathBuf};

/// Canonical list of built-in Node/Kod module names supported across loaders.
pub const BUILTIN_MODULES: &[&str] = &[
    "assert",
    "assert/strict",
    "async_hooks",
    "buffer",
    "child_process",
    "cluster",
    "console",
    "crypto",
    "dgram",
    "diagnostics_channel",
    "dns",
    "events",
    "fs",
    "fs/promises",
    "http",
    "http2",
    "https",
    "module",
    "net",
    "os",
    "path",
    "path/posix",
    "path/win32",
    "perf_hooks",
    "process",
    "querystring",
    "readline",
    "readline/promises",
    "sqlite",
    "stream",
    "stream/promises",
    "stream/web",
    "string_decoder",
    "test",
    "timers",
    "timers/promises",
    "tls",
    "tty",
    "url",
    "util",
    "vm",
    "web",
    "websocket",
    "worker_threads",
    "ws",
    "zlib",
];

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum ResolveMode {
    Esm,
    Cjs,
    Bundler,
}

impl ResolveMode {
    fn conditions(self) -> &'static [&'static str] {
        match self {
            ResolveMode::Esm => &["node", "import", "module", "default"],
            ResolveMode::Cjs => &["node", "require", "default"],
            ResolveMode::Bundler => &["node", "import", "require", "default"],
        }
    }

    fn extensions(self) -> &'static [&'static str] {
        match self {
            ResolveMode::Esm => &["mjs", "js", "mts", "ts", "tsx", "cjs", "cts", "json"],
            ResolveMode::Cjs => &["js", "ts", "tsx", "cts", "json", "node"],
            ResolveMode::Bundler => &["ts", "tsx", "mts", "cts", "js", "mjs", "cjs", "json"],
        }
    }
}

/// Normalize built-in module specifiers into `(canonical_url, require_id)`.
pub fn builtin_specifier(specifier: &str) -> Option<(String, String)> {
    if matches!(
        specifier,
        "kod:test" | "bun:test" | "kod:ws" | "kod:sqlite" | "bun:sqlite"
    ) {
        return Some((specifier.to_string(), specifier.to_string()));
    }
    if specifier.starts_with("node:") {
        return Some((specifier.to_string(), specifier.to_string()));
    }
    if BUILTIN_MODULES.contains(&specifier) {
        return Some((format!("node:{}", specifier), specifier.to_string()));
    }
    None
}

/// Check whether a specifier refers to a built-in module for bundler/loader checks.
pub fn is_builtin_specifier(spec: &str) -> bool {
    if spec.starts_with("node:") || spec.starts_with("kod:") || spec.starts_with("bun:") {
        return true;
    }
    BUILTIN_MODULES.contains(&spec)
}

pub fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn canonical_or_normalized(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| normalize_path(path))
}

fn finish_path(path: &Path, canonicalize: bool) -> PathBuf {
    if canonicalize {
        canonical_or_normalized(path)
    } else {
        normalize_path(path)
    }
}

pub fn is_windows_drive_absolute(spec: &str) -> bool {
    let b = spec.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\')
}

pub fn is_path_like_specifier(spec: &str) -> bool {
    spec == "."
        || spec == ".."
        || spec.starts_with("./")
        || spec.starts_with("../")
        || spec.starts_with(".\\")
        || spec.starts_with("..\\")
        || spec.starts_with('/')
        || spec.starts_with('\\')
        || is_windows_drive_absolute(spec)
}

fn match_export_conditions(val: &serde_json::Value, conditions: &[&str]) -> Option<String> {
    match val {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Array(arr) => {
            for item in arr {
                if let Some(found) = match_export_conditions(item, conditions) {
                    return Some(found);
                }
            }
            None
        }
        serde_json::Value::Object(map) => {
            for cond in conditions {
                if let Some(sub) = map.get(*cond) {
                    if let Some(found) = match_export_conditions(sub, conditions) {
                        return Some(found);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Resolve a package `exports` map for `subpath` (e.g. `"."`, `"./sub"`, `"./utils/a"`).
/// Returns `Some(relative_target)` on match, `None` when explicitly blocked or missing.
pub fn resolve_package_exports(
    exports: &serde_json::Value,
    subpath: &str,
    mode: ResolveMode,
) -> Option<String> {
    let conditions = mode.conditions();
    if exports.is_null() {
        return None;
    }
    if exports.is_string() || exports.is_array() {
        return if subpath == "." {
            match_export_conditions(exports, conditions)
        } else {
            None
        };
    }

    let obj = exports.as_object()?;
    let has_subpath_keys = obj.keys().any(|k| k.starts_with('.'));
    if !has_subpath_keys {
        return if subpath == "." {
            match_export_conditions(exports, conditions)
        } else {
            None
        };
    }

    if let Some(exact) = obj.get(subpath) {
        return if exact.is_null() {
            None
        } else {
            match_export_conditions(exact, conditions)
        };
    }

    // Wildcard subpath matching (`"./*"` or `"./prefix/*.ext"`), longest prefix first.
    let mut best: Option<(&str, &str, &str, String)> = None;
    for key in obj.keys() {
        let Some(star_idx) = key.find('*') else {
            continue;
        };
        let prefix = &key[..star_idx];
        let suffix = &key[star_idx + 1..];
        if subpath.len() >= prefix.len() + suffix.len()
            && subpath.starts_with(prefix)
            && subpath.ends_with(suffix)
        {
            let better = match best {
                None => true,
                Some((_, best_pre, best_suf, _)) => {
                    prefix.len() > best_pre.len()
                        || (prefix.len() == best_pre.len() && suffix.len() > best_suf.len())
                }
            };
            if better {
                let capture = &subpath[prefix.len()..subpath.len() - suffix.len()];
                best = Some((key.as_str(), prefix, suffix, capture.to_string()));
            }
        }
    }

    if let Some((pattern_key, _, _, capture)) = best {
        let val = obj.get(pattern_key)?;
        if val.is_null() {
            return None;
        }
        let target = match_export_conditions(val, conditions)?;
        return Some(target.replace('*', &capture));
    }

    None
}

fn resolve_package_json_entry(
    pkg_dir: &Path,
    pkg_path: &Path,
    subpath: &str,
    mode: ResolveMode,
    canonicalize: bool,
) -> Option<PathBuf> {
    let content = std::fs::read_to_string(pkg_path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&content).ok()?;

    if let Some(exports) = json.get("exports") {
        if !exports.is_null() {
            let target = resolve_package_exports(exports, subpath, mode)?;
            if !target.starts_with("./") {
                return None;
            }
            let joined = pkg_dir.join(target.trim_start_matches("./"));
            if joined.is_file() {
                return Some(finish_path(&joined, canonicalize));
            }
            return resolve_file_with_extensions(&joined, mode, canonicalize);
        }
    }

    if subpath == "." {
        let main_fields: &[&str] = match mode {
            ResolveMode::Esm => &["module", "main"],
            ResolveMode::Cjs | ResolveMode::Bundler => &["main"],
        };
        for field in main_fields {
            if let Some(entry) = json.get(*field).and_then(|v| v.as_str()) {
                if !entry.is_empty() {
                    let joined = pkg_dir.join(entry.trim_start_matches("./"));
                    if let Some(found) = resolve_file_with_extensions(&joined, mode, canonicalize) {
                        return Some(found);
                    }
                }
            }
        }
        let default_index = pkg_dir.join("index.js");
        if default_index.is_file() {
            return Some(finish_path(&default_index, canonicalize));
        }
    } else {
        let joined = pkg_dir.join(subpath.trim_start_matches("./"));
        if let Some(found) = resolve_file_with_extensions(&joined, mode, canonicalize) {
            return Some(found);
        }
    }

    None
}

pub fn resolve_file_with_extensions(
    base: &Path,
    mode: ResolveMode,
    canonicalize: bool,
) -> Option<PathBuf> {
    if base.is_file() {
        return Some(finish_path(base, canonicalize));
    }

    let base_str = base.to_string_lossy();
    for ext in mode.extensions() {
        let candidate = PathBuf::from(format!("{}.{}", base_str, ext));
        if candidate.is_file() {
            return Some(finish_path(&candidate, canonicalize));
        }
    }

    if base.is_dir() {
        let pkg_path = base.join("package.json");
        if pkg_path.is_file() {
            let content = std::fs::read_to_string(&pkg_path).ok()?;
            let pkg: serde_json::Value = serde_json::from_str(&content).ok()?;
            if let Some(exports) = pkg.get("exports") {
                if !exports.is_null() {
                    let target = resolve_package_exports(exports, ".", mode)?;
                    if !target.starts_with("./") {
                        return None;
                    }
                    let cand = base.join(target.trim_start_matches("./"));
                    if cand.is_file() {
                        return Some(finish_path(&cand, canonicalize));
                    }
                    return resolve_file_with_extensions(&cand, mode, canonicalize);
                }
            }
            if let Some(resolved) =
                resolve_package_json_entry(base, &pkg_path, ".", mode, canonicalize)
            {
                return Some(resolved);
            }
        }

        for ext in mode.extensions() {
            let idx = base.join(format!("index.{}", ext));
            if idx.is_file() {
                return Some(finish_path(&idx, canonicalize));
            }
        }
    }

    None
}

pub fn split_bare_specifier(specifier: &str) -> (&str, &str) {
    if let Some(rest) = specifier.strip_prefix('@') {
        let mut parts = rest.splitn(3, '/');
        if let (Some(scope), Some(name)) = (parts.next(), parts.next()) {
            let pkg_len = 1 + scope.len() + 1 + name.len();
            let pkg = &specifier[..pkg_len];
            let sub = parts.next().unwrap_or("");
            return (pkg, sub);
        }
    } else if let Some(idx) = specifier.find('/') {
        return (&specifier[..idx], &specifier[idx + 1..]);
    }
    (specifier, "")
}

fn find_in_node_modules_dir(
    nm_dir: &Path,
    specifier: &str,
    mode: ResolveMode,
    canonicalize: bool,
) -> (Option<PathBuf>, bool) {
    let (pkg_name, subpath) = split_bare_specifier(specifier);
    let sub_key = if subpath.is_empty() {
        ".".to_string()
    } else {
        format!("./{}", subpath.trim_start_matches("./"))
    };

    let pkg_dir = nm_dir.join(pkg_name);
    let pkg_json = pkg_dir.join("package.json");
    if pkg_json.is_file() {
        if let Some(resolved) =
            resolve_package_json_entry(&pkg_dir, &pkg_json, &sub_key, mode, canonicalize)
        {
            return (Some(resolved), true);
        }
        // Check if package.json had an explicit `exports` map that blocked this specifier.
        if let Ok(content) = std::fs::read_to_string(&pkg_json) {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(exports) = json.get("exports") {
                    if !exports.is_null() {
                        return (None, true);
                    }
                }
            }
        }
        if subpath.is_empty() {
            if let Some(resolved) = resolve_file_with_extensions(&pkg_dir, mode, canonicalize) {
                return (Some(resolved), true);
            }
        } else {
            let candidate = pkg_dir.join(subpath);
            if let Some(resolved) = resolve_file_with_extensions(&candidate, mode, canonicalize) {
                return (Some(resolved), true);
            }
        }
    }

    let fallback = resolve_file_with_extensions(&nm_dir.join(specifier), mode, canonicalize);
    let stop = fallback.is_some();
    (fallback, stop)
}

pub fn resolve_bare_node_modules(
    start_dir: &Path,
    specifier: &str,
    mode: ResolveMode,
    canonicalize: bool,
) -> Option<PathBuf> {
    let mut curr = Some(start_dir);
    while let Some(dir) = curr {
        let (found, stop) =
            find_in_node_modules_dir(&dir.join("node_modules"), specifier, mode, canonicalize);
        if found.is_some() {
            return found;
        }
        if stop {
            return None;
        }
        curr = dir.parent();
    }
    None
}

pub fn resolve_specifier(
    base_dir: &Path,
    specifier: &str,
    mode: ResolveMode,
    canonicalize: bool,
) -> Option<PathBuf> {
    if is_path_like_specifier(specifier) {
        let candidate = if specifier.starts_with('/')
            || specifier.starts_with('\\')
            || is_windows_drive_absolute(specifier)
        {
            PathBuf::from(specifier)
        } else {
            base_dir.join(specifier)
        };
        return resolve_file_with_extensions(&candidate, mode, canonicalize);
    }
    resolve_bare_node_modules(base_dir, specifier, mode, canonicalize)
}

pub fn resolve_with_search_paths(
    base_dir: &Path,
    specifier: &str,
    search_paths: Option<&[String]>,
    mode: ResolveMode,
    canonicalize: bool,
) -> Option<PathBuf> {
    if let Some(paths) = search_paths {
        for raw_dir in paths {
            let search_dir = Path::new(raw_dir);
            if is_path_like_specifier(specifier) {
                if let Some(found) = resolve_specifier(search_dir, specifier, mode, canonicalize) {
                    return Some(found);
                }
            } else {
                let (direct, stop) =
                    find_in_node_modules_dir(search_dir, specifier, mode, canonicalize);
                if direct.is_some() {
                    return direct;
                }
                if stop {
                    return None;
                }
                if let Some(found) =
                    resolve_bare_node_modules(search_dir, specifier, mode, canonicalize)
                {
                    return Some(found);
                }
            }
        }
        return None;
    }

    resolve_specifier(base_dir, specifier, mode, canonicalize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_tmp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "kod-resolver-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn shared_resolver_distinguishes_cjs_and_esm_conditions_and_subpaths() {
        let root = unique_tmp_dir("conditions");
        let pkg = root.join("node_modules").join("@acme").join("lib");
        std::fs::create_dir_all(pkg.join("dist")).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{
                "name": "@acme/lib",
                "main": "./wrong-main.js",
                "exports": {
                    ".": {
                        "import": "./dist/index.mjs",
                        "require": "./dist/index.cjs"
                    },
                    "./sub/*": {
                        "import": "./dist/*.mjs",
                        "require": "./dist/*.cjs"
                    },
                    "./esm-only": {
                        "import": "./dist/only.mjs"
                    }
                }
            }"#,
        )
        .unwrap();
        std::fs::write(pkg.join("wrong-main.js"), "").unwrap();
        std::fs::write(pkg.join("dist").join("index.mjs"), "").unwrap();
        std::fs::write(pkg.join("dist").join("index.cjs"), "").unwrap();
        std::fs::write(pkg.join("dist").join("feat.mjs"), "").unwrap();
        std::fs::write(pkg.join("dist").join("feat.cjs"), "").unwrap();
        std::fs::write(pkg.join("dist").join("only.mjs"), "").unwrap();

        let esm_dot = resolve_specifier(&root, "@acme/lib", ResolveMode::Esm, false).unwrap();
        assert!(esm_dot.ends_with("dist/index.mjs"));

        let cjs_dot = resolve_specifier(&root, "@acme/lib", ResolveMode::Cjs, false).unwrap();
        assert!(cjs_dot.ends_with("dist/index.cjs"));

        let cjs_wild =
            resolve_specifier(&root, "@acme/lib/sub/feat", ResolveMode::Cjs, false).unwrap();
        assert!(cjs_wild.ends_with("dist/feat.cjs"));

        let esm_wild =
            resolve_specifier(&root, "@acme/lib/sub/feat", ResolveMode::Esm, false).unwrap();
        assert!(esm_wild.ends_with("dist/feat.mjs"));

        // CJS must NOT fall back to "import"
        assert!(resolve_specifier(&root, "@acme/lib/esm-only", ResolveMode::Cjs, false).is_none());
        assert!(resolve_specifier(&root, "@acme/lib/esm-only", ResolveMode::Esm, false).is_some());
        // Unexported subpath must be rejected by both CJS and ESM when exports exists
        assert!(
            resolve_specifier(&root, "@acme/lib/dist/index.cjs", ResolveMode::Cjs, false).is_none()
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
