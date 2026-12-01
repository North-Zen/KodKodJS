//! Built-in npm-compatible package manager (`kod install` & `kod add`).
//!
//! Resolves packages and transitive dependencies from `https://registry.npmjs.org`,
//! downloads `.tgz` tarballs via `crate::http::execute_client_request_bytes`,
//! extracts `package/*` into `node_modules/<pkg>/`, and writes `kod.lock`.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Cursor;
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use tar::Archive;

const NPM_REGISTRY: &str = "https://registry.npmjs.org";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KodLock {
    #[serde(rename = "lockfileVersion")]
    pub lockfile_version: u32,
    pub packages: BTreeMap<String, LockedPackage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockedPackage {
    pub version: String,
    pub resolved: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
struct ResolvedVersion {
    version: Version,
    tarball_url: String,
    dependencies: BTreeMap<String, String>,
}

/// Parse a package spec like `ms`, `ms@^2.1.0`, `@scope/pkg`, or `@scope/pkg@^1.0.0`.
pub fn parse_pkg_spec(spec: &str) -> (String, Option<String>) {
    if let Some(rest) = spec.strip_prefix('@') {
        if let Some(at_idx) = rest.find('@') {
            let name = format!("@{}", &rest[..at_idx]);
            let range = rest[at_idx + 1..].to_string();
            return (name, if range.is_empty() { None } else { Some(range) });
        }
        return (spec.to_string(), None);
    }
    if let Some(at_idx) = spec.find('@') {
        let name = spec[..at_idx].to_string();
        let range = spec[at_idx + 1..].to_string();
        (name, if range.is_empty() { None } else { Some(range) })
    } else {
        (spec.to_string(), None)
    }
}

/// Check whether `version` satisfies an npm-style semver range string.
pub fn matches_npm_range(version: &Version, range: &str) -> bool {
    let trimmed = range.trim();
    if trimmed.is_empty() || trimmed == "*" || trimmed == "latest" || trimmed == "x" {
        return version.pre.is_empty();
    }

    for or_branch in trimmed.split("||") {
        let branch = or_branch.trim();
        if branch.is_empty() {
            continue;
        }
        if branch_matches(version, branch) {
            return true;
        }
    }
    false
}

fn branch_matches(version: &Version, branch: &str) -> bool {
    // Handle `1.x` or `1.2.x` or `1.*`
    let normalized = normalize_npm_branch(branch);
    if let Ok(req) = VersionReq::parse(&normalized) {
        return req.matches(version);
    }
    false
}

fn normalize_npm_branch(branch: &str) -> String {
    let tokens: Vec<&str> = branch.split_whitespace().collect();
    let mut parts = Vec::with_capacity(tokens.len());
    for tok in tokens {
        // If bare version like `1.2.3`, `semver::VersionReq` treats it as `^1.2.3`,
        // whereas npm treats bare `1.2.3` as exact `=1.2.3`.
        let is_bare_exact = tok
            .chars()
            .next()
            .map(|c| c.is_ascii_digit())
            .unwrap_or(false)
            && !tok.contains('x')
            && !tok.contains('X')
            && !tok.contains('*')
            && tok.split('.').count() == 3;
        if is_bare_exact {
            parts.push(format!("={}", tok));
        } else {
            parts.push(tok.to_string());
        }
    }
    parts.join(", ")
}

fn fetch_bytes_blocking(url: &str) -> Result<Vec<u8>, String> {
    let resp = crate::http::get_runtime().block_on(crate::http::execute_client_request_bytes(
        "GET",
        url,
        HashMap::new(),
        None,
        true,
    ))?;
    if resp.status < 200 || resp.status >= 300 {
        return Err(format!("HTTP {} fetching {}", resp.status, url));
    }
    Ok(resp.body)
}

fn fetch_registry_metadata(pkg_name: &str) -> Result<serde_json::Value, String> {
    let encoded_name = pkg_name.replace('/', "%2f");
    let url = format!("{}/{}", NPM_REGISTRY, encoded_name);
    let bytes = fetch_bytes_blocking(&url)?;
    serde_json::from_slice(&bytes)
        .map_err(|e| format!("Invalid registry JSON for '{}': {}", pkg_name, e))
}

fn select_best_version(
    metadata: &serde_json::Value,
    pkg_name: &str,
    range: Option<&str>,
) -> Result<ResolvedVersion, String> {
    let versions_obj = metadata
        .get("versions")
        .and_then(|v| v.as_object())
        .ok_or_else(|| format!("No versions found in registry metadata for '{}'", pkg_name))?;

    let dist_tags = metadata.get("dist-tags").and_then(|v| v.as_object());
    let latest_tag = dist_tags
        .and_then(|dt| dt.get("latest"))
        .and_then(|v| v.as_str());

    let range_str = range.unwrap_or("latest").trim();

    // Fast path: if requesting "latest" or "*" and dist-tags.latest exists, prefer it.
    if range_str.is_empty() || range_str == "latest" {
        if let Some(tag_ver) = latest_tag {
            if let Some(entry) = versions_obj.get(tag_ver) {
                if let Ok(ver) = Version::parse(tag_ver) {
                    return extract_resolved_version(ver, entry, pkg_name);
                }
            }
        }
    }

    let mut best: Option<(Version, &serde_json::Value)> = None;
    for (ver_str, entry) in versions_obj {
        let Ok(ver) = Version::parse(ver_str) else {
            continue;
        };
        if !matches_npm_range(&ver, range_str) {
            continue;
        }
        let replace = match &best {
            None => true,
            Some((cur_best, _)) => ver > *cur_best,
        };
        if replace {
            best = Some((ver, entry));
        }
    }

    let (ver, entry) = best.ok_or_else(|| {
        format!(
            "No matching version found for '{}@{}'",
            pkg_name, range_str
        )
    })?;

    extract_resolved_version(ver, entry, pkg_name)
}

fn extract_resolved_version(
    version: Version,
    entry: &serde_json::Value,
    pkg_name: &str,
) -> Result<ResolvedVersion, String> {
    let tarball_url = entry
        .get("dist")
        .and_then(|d| d.get("tarball"))
        .and_then(|t| t.as_str())
        .ok_or_else(|| format!("Missing dist.tarball for '{}@{}'", pkg_name, version))?
        .to_string();

    let mut dependencies = BTreeMap::new();
    if let Some(deps) = entry.get("dependencies").and_then(|d| d.as_object()) {
        for (k, v) in deps {
            if let Some(r) = v.as_str() {
                dependencies.insert(k.clone(), r.to_string());
            }
        }
    }

    Ok(ResolvedVersion {
        version,
        tarball_url,
        dependencies,
    })
}

/// Extract an npm `.tgz` archive (stripping the leading `package/` component) into `dest_dir`.
pub fn extract_tgz_to_dir(tgz_bytes: &[u8], dest_dir: &Path) -> Result<(), String> {
    if dest_dir.exists() {
        fs::remove_dir_all(dest_dir)
            .map_err(|e| format!("Failed to clean '{}': {}", dest_dir.display(), e))?;
    }
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed to create '{}': {}", dest_dir.display(), e))?;

    let gz = GzDecoder::new(Cursor::new(tgz_bytes));
    let mut archive = Archive::new(gz);

    let entries = archive
        .entries()
        .map_err(|e| format!("Failed to read tar entries: {}", e))?;

    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| format!("Corrupt tar entry: {}", e))?;
        let rel_path = entry
            .path()
            .map_err(|e| format!("Invalid tar entry path: {}", e))?
            .into_owned();

        // Strip leading `package/` (or top-level directory) component.
        let mut components = rel_path.components();
        let _first = components.next();
        let stripped: PathBuf = components
            .filter(|c| matches!(c, Component::Normal(_)))
            .collect();

        if stripped.as_os_str().is_empty() {
            continue;
        }

        let target = dest_dir.join(&stripped);
        if entry.header().entry_type().is_dir() {
            fs::create_dir_all(&target)
                .map_err(|e| format!("Failed to create dir '{}': {}", target.display(), e))?;
        } else if entry.header().entry_type().is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("Failed to create parent dir '{}': {}", parent.display(), e)
                })?;
            }
            entry
                .unpack(&target)
                .map_err(|e| format!("Failed to extract '{}': {}", target.display(), e))?;
        }
    }

    Ok(())
}

fn installed_matching_version(
    node_modules_dir: &Path,
    pkg_name: &str,
    range: Option<&str>,
) -> Option<(Version, BTreeMap<String, String>)> {
    let pkg_json_path = node_modules_dir.join(pkg_name).join("package.json");
    if !pkg_json_path.is_file() {
        return None;
    }
    let content = fs::read_to_string(&pkg_json_path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&content).ok()?;
    let ver_str = json.get("version")?.as_str()?;
    let ver = Version::parse(ver_str).ok()?;

    if let Some(r) = range {
        let r_trimmed = r.trim();
        if !r_trimmed.is_empty() && r_trimmed != "latest" && !matches_npm_range(&ver, r_trimmed) {
            return None;
        }
    }

    let mut deps = BTreeMap::new();
    if let Some(obj) = json.get("dependencies").and_then(|d| d.as_object()) {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                deps.insert(k.clone(), s.to_string());
            }
        }
    }
    Some((ver, deps))
}

fn install_graph(
    project_dir: &Path,
    roots: Vec<(String, Option<String>)>,
) -> Result<Vec<(String, String)>, String> {
    let node_modules = project_dir.join("node_modules");
    fs::create_dir_all(&node_modules)
        .map_err(|e| format!("Failed to create node_modules: {}", e))?;

    let mut lock = load_lockfile(project_dir).unwrap_or_else(|| KodLock {
        lockfile_version: 1,
        packages: BTreeMap::new(),
    });

    let mut queue: VecDeque<(String, Option<String>)> = roots.into_iter().collect();
    let mut visited: HashSet<String> = HashSet::new();
    let mut installed_summary: Vec<(String, String)> = Vec::new();

    while let Some((name, range)) = queue.pop_front() {
        if !visited.insert(name.clone()) {
            continue;
        }

        if let Some((ver, deps)) =
            installed_matching_version(&node_modules, &name, range.as_deref())
        {
            for (dep_name, dep_range) in &deps {
                if !visited.contains(dep_name) {
                    queue.push_back((dep_name.clone(), Some(dep_range.clone())));
                }
            }
            lock.packages
                .entry(name.clone())
                .or_insert_with(|| LockedPackage {
                    version: ver.to_string(),
                    resolved: String::new(),
                    dependencies: deps,
                });
            installed_summary.push((name, ver.to_string()));
            continue;
        }

        let meta = fetch_registry_metadata(&name)?;
        let resolved = select_best_version(&meta, &name, range.as_deref())?;
        let tgz_bytes = fetch_bytes_blocking(&resolved.tarball_url)?;
        let dest = node_modules.join(&name);
        extract_tgz_to_dir(&tgz_bytes, &dest)?;

        for (dep_name, dep_range) in &resolved.dependencies {
            if !visited.contains(dep_name) {
                queue.push_back((dep_name.clone(), Some(dep_range.clone())));
            }
        }

        let ver_str = resolved.version.to_string();
        lock.packages.insert(
            name.clone(),
            LockedPackage {
                version: ver_str.clone(),
                resolved: resolved.tarball_url,
                dependencies: resolved.dependencies,
            },
        );
        installed_summary.push((name, ver_str));
    }

    save_lockfile(project_dir, &lock)?;
    Ok(installed_summary)
}

fn load_lockfile(project_dir: &Path) -> Option<KodLock> {
    let path = project_dir.join("kod.lock");
    let content = fs::read_to_string(path).ok()?;
    serde_json::from_str(&content).ok()
}

fn save_lockfile(project_dir: &Path, lock: &KodLock) -> Result<(), String> {
    let path = project_dir.join("kod.lock");
    let json = serde_json::to_string_pretty(lock)
        .map_err(|e| format!("Failed to serialize kod.lock: {}", e))?;
    fs::write(&path, format!("{}\n", json))
        .map_err(|e| format!("Failed to write kod.lock: {}", e))
}

/// Install all `dependencies` and `devDependencies` from `package.json` in `project_dir`.
pub fn install_from_package_json(project_dir: &Path) -> Result<Vec<(String, String)>, String> {
    let pkg_path = project_dir.join("package.json");
    if !pkg_path.is_file() {
        return Err(format!(
            "No package.json found in '{}'",
            project_dir.display()
        ));
    }
    let content = fs::read_to_string(&pkg_path)
        .map_err(|e| format!("Failed to read package.json: {}", e))?;
    let pkg: serde_json::Value = serde_json::from_str(&content)
        .map_err(|e| format!("Invalid package.json: {}", e))?;

    let mut roots = Vec::new();
    for section in ["dependencies", "devDependencies"] {
        if let Some(obj) = pkg.get(section).and_then(|v| v.as_object()) {
            for (name, range_val) in obj {
                let range = range_val.as_str().map(|s| s.to_string());
                roots.push((name.clone(), range));
            }
        }
    }

    if roots.is_empty() {
        return Ok(Vec::new());
    }

    install_graph(project_dir, roots)
}

/// Add and install one or more packages (`pkg` or `pkg@range`) into `project_dir`,
/// updating `package.json` and `kod.lock`.
pub fn add_packages(
    project_dir: &Path,
    specs: &[String],
    dev: bool,
) -> Result<Vec<(String, String)>, String> {
    if specs.is_empty() {
        return Err("No package names specified".to_string());
    }

    let mut roots = Vec::with_capacity(specs.len());
    let mut requested_names = Vec::with_capacity(specs.len());
    for spec in specs {
        let (name, range) = parse_pkg_spec(spec);
        requested_names.push((name.clone(), range.clone()));
        roots.push((name, range));
    }

    let installed = install_graph(project_dir, roots)?;
    let installed_map: HashMap<&str, &str> = installed
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    // Load or initialize package.json
    let pkg_path = project_dir.join("package.json");
    let mut pkg_json: serde_json::Value = if pkg_path.is_file() {
        let content = fs::read_to_string(&pkg_path)
            .map_err(|e| format!("Failed to read package.json: {}", e))?;
        serde_json::from_str(&content).map_err(|e| format!("Invalid package.json: {}", e))?
    } else {
        let dir_name = project_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("kod-app");
        serde_json::json!({
            "name": dir_name,
            "version": "1.0.0",
            "dependencies": {}
        })
    };

    let section = if dev {
        "devDependencies"
    } else {
        "dependencies"
    };
    let root_obj = pkg_json
        .as_object_mut()
        .ok_or_else(|| "package.json must be a JSON object".to_string())?;
    let deps_entry = root_obj
        .entry(section)
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    let deps_obj = deps_entry
        .as_object_mut()
        .ok_or_else(|| format!("package.json '{}' must be an object", section))?;

    for (name, requested_range) in requested_names {
        let range_val = match requested_range {
            Some(r) => r,
            None => {
                if let Some(ver) = installed_map.get(name.as_str()) {
                    format!("^{}", ver)
                } else {
                    "*".to_string()
                }
            }
        };
        deps_obj.insert(name, serde_json::Value::String(range_val));
    }

    let formatted = serde_json::to_string_pretty(&pkg_json)
        .map_err(|e| format!("Failed to serialize package.json: {}", e))?;
    fs::write(&pkg_path, format!("{}\n", formatted))
        .map_err(|e| format!("Failed to write package.json: {}", e))?;

    Ok(installed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use tar::Builder;

    #[test]
    fn parses_package_specs() {
        assert_eq!(parse_pkg_spec("ms"), ("ms".to_string(), None));
        assert_eq!(
            parse_pkg_spec("ms@^2.1.0"),
            ("ms".to_string(), Some("^2.1.0".to_string()))
        );
        assert_eq!(
            parse_pkg_spec("@types/node"),
            ("@types/node".to_string(), None)
        );
        assert_eq!(
            parse_pkg_spec("@types/node@^20.0.0"),
            ("@types/node".to_string(), Some("^20.0.0".to_string()))
        );
    }

    #[test]
    fn matches_npm_semver_ranges() {
        let v213 = Version::parse("2.1.3").unwrap();
        let v300 = Version::parse("3.0.0").unwrap();
        let v200_pre = Version::parse("2.0.0-alpha.1").unwrap();

        assert!(matches_npm_range(&v213, "^2.1.0"));
        assert!(!matches_npm_range(&v300, "^2.1.0"));
        assert!(matches_npm_range(&v213, ">=2.0.0 <3.0.0"));
        assert!(matches_npm_range(&v213, "1.0.0 || ^2.1.0"));
        assert!(matches_npm_range(&v213, "2.1.3"));
        assert!(!matches_npm_range(&v213, "2.1.4"));
        assert!(!matches_npm_range(&v200_pre, "*"));
    }

    #[test]
    fn extracts_tgz_archive_stripping_package_prefix() {
        let mut tar_buf = Vec::new();
        {
            let gz = GzEncoder::new(&mut tar_buf, Compression::default());
            let mut builder = Builder::new(gz);

            let pkg_data = br#"{"name":"demo","version":"1.0.0"}"#;
            let mut header = tar::Header::new_gnu();
            header.set_size(pkg_data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, "package/package.json", &pkg_data[..])
                .unwrap();

            let idx_data = b"module.exports = 42;\n";
            let mut header2 = tar::Header::new_gnu();
            header2.set_size(idx_data.len() as u64);
            header2.set_mode(0o644);
            header2.set_cksum();
            builder
                .append_data(&mut header2, "package/index.js", &idx_data[..])
                .unwrap();

            builder.finish().unwrap();
        }

        let dest = std::env::temp_dir().join(format!("kod_pkg_tgz_test_{}", std::process::id()));
        extract_tgz_to_dir(&tar_buf, &dest).unwrap();

        assert!(dest.join("package.json").is_file());
        assert_eq!(
            fs::read_to_string(dest.join("index.js")).unwrap(),
            "module.exports = 42;\n"
        );
        let _ = fs::remove_dir_all(&dest);
    }
}
