//! Built-in npm-compatible package manager (`kod install` & `kod add`).
//!
//! Resolves packages and transitive dependencies from `https://registry.npmjs.org`,
//! downloads `.tgz` tarballs via `crate::http::execute_client_request_bytes`,
//! extracts `package/*` into `node_modules/<pkg>/`, and writes `kod.lock`.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Cursor;
use std::path::{Component, Path, PathBuf};

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use flate2::read::GzDecoder;
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrity: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
struct ResolvedVersion {
    version: Version,
    tarball_url: String,
    integrity: Option<String>,
    shasum: Option<String>,
    dependencies: BTreeMap<String, String>,
}

fn is_valid_npm_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg != "."
        && seg != ".."
        && !seg.starts_with('.')
        && !seg.starts_with('_')
        && seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Validate an npm package name (unscoped or `@scope/name`), rejecting path traversal.
pub fn validate_package_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 214 || name.contains('\\') || name.contains("..") {
        return Err(format!("Invalid package name '{}'", name));
    }
    if let Some(rest) = name.strip_prefix('@') {
        let Some((scope, pkg)) = rest.split_once('/') else {
            return Err(format!("Invalid scoped package name '{}'", name));
        };
        if pkg.contains('/') || !is_valid_npm_segment(scope) || !is_valid_npm_segment(pkg) {
            return Err(format!("Invalid scoped package name '{}'", name));
        }
        return Ok(());
    }
    if name.contains('/') || !is_valid_npm_segment(name) {
        return Err(format!("Invalid package name '{}'", name));
    }
    Ok(())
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
        Vec::new(),
        None,
        true,
    ))?;
    if resp.status < 200 || resp.status >= 300 {
        return Err(format!("HTTP {} fetching {}", resp.status, url));
    }
    Ok(resp.body)
}

fn fetch_registry_metadata(pkg_name: &str) -> Result<serde_json::Value, String> {
    validate_package_name(pkg_name)?;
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

    let (ver, entry) =
        best.ok_or_else(|| format!("No matching version found for '{}@{}'", pkg_name, range_str))?;

    extract_resolved_version(ver, entry, pkg_name)
}

fn extract_resolved_version(
    version: Version,
    entry: &serde_json::Value,
    pkg_name: &str,
) -> Result<ResolvedVersion, String> {
    let dist = entry
        .get("dist")
        .ok_or_else(|| format!("Missing dist metadata for '{}@{}'", pkg_name, version))?;
    let tarball_url = dist
        .get("tarball")
        .and_then(|t| t.as_str())
        .ok_or_else(|| format!("Missing dist.tarball for '{}@{}'", pkg_name, version))?
        .to_string();
    if !tarball_url.starts_with("https://") {
        return Err(format!(
            "Refusing non-HTTPS tarball URL '{}' for '{}@{}'",
            tarball_url, pkg_name, version
        ));
    }

    let integrity = dist
        .get("integrity")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let shasum = dist
        .get("shasum")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if integrity.is_none() && shasum.is_none() {
        return Err(format!(
            "Missing dist.integrity and dist.shasum for '{}@{}'",
            pkg_name, version
        ));
    }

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
        integrity,
        shasum,
        dependencies,
    })
}

fn verify_tarball_integrity(
    tgz_bytes: &[u8],
    integrity: Option<&str>,
    shasum: Option<&str>,
) -> Result<String, String> {
    let mut verified_str: Option<String> = None;

    if let Some(sri) = integrity {
        let mut checked_any = false;
        for token in sri.split_whitespace() {
            if let Some(expected_b64) = token.strip_prefix("sha512-") {
                let actual = BASE64_STANDARD.encode(Sha512::digest(tgz_bytes));
                if actual != expected_b64 {
                    return Err(format!(
                        "Tarball integrity mismatch (sha512): expected {}, got {}",
                        expected_b64, actual
                    ));
                }
                checked_any = true;
                if verified_str.is_none() {
                    verified_str = Some(token.to_string());
                }
            } else if let Some(expected_b64) = token.strip_prefix("sha256-") {
                let actual = BASE64_STANDARD.encode(Sha256::digest(tgz_bytes));
                if actual != expected_b64 {
                    return Err(format!(
                        "Tarball integrity mismatch (sha256): expected {}, got {}",
                        expected_b64, actual
                    ));
                }
                checked_any = true;
                if verified_str.is_none() {
                    verified_str = Some(token.to_string());
                }
            }
        }
        if !checked_any {
            return Err(format!("Unsupported dist.integrity algorithm in '{}'", sri));
        }
    }

    if let Some(expected_sha1) = shasum {
        let expected_lower = expected_sha1.to_ascii_lowercase();
        let actual_lower = hex::encode(Sha1::digest(tgz_bytes));
        if actual_lower != expected_lower {
            return Err(format!(
                "Tarball shasum mismatch (sha1): expected {}, got {}",
                expected_lower, actual_lower
            ));
        }
        if verified_str.is_none() {
            verified_str = Some(format!("sha1-{}", expected_lower));
        }
    }

    verified_str.ok_or_else(|| "No integrity or shasum digest available to verify".to_string())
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
    validate_package_name(pkg_name).ok()?;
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

type InstalledPackageInfo = (Version, BTreeMap<String, String>);
type InstallTarget = (PathBuf, Option<InstalledPackageInfo>);

fn resolve_install_target(
    root_node_modules: &Path,
    parent_pkg_dir: Option<&Path>,
    name: &str,
    range: Option<&str>,
) -> Result<InstallTarget, String> {
    if let Some((ver, deps)) = installed_matching_version(root_node_modules, name, range) {
        return Ok((root_node_modules.join(name), Some((ver, deps))));
    }

    let root_dest = root_node_modules.join(name);
    if !root_dest.join("package.json").is_file() {
        return Ok((root_dest, None));
    }

    // Version conflict: root `node_modules/<name>` already exists with an incompatible version.
    // Nest inside `<parent_pkg_dir>/node_modules/<name>` when installing a transitive dependency,
    // or error explicitly if two incompatible direct root dependencies conflict.
    if let Some(parent_dir) = parent_pkg_dir {
        let nested_nm = parent_dir.join("node_modules");
        if let Some((ver, deps)) = installed_matching_version(&nested_nm, name, range) {
            return Ok((nested_nm.join(name), Some((ver, deps))));
        }
        return Ok((nested_nm.join(name), None));
    }

    Err(format!(
        "Version conflict for root dependency '{}' (satisfies '{}' conflicts with existing installation)",
        name,
        range.unwrap_or("*")
    ))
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

    // Queue entries: (parent_pkg_dir_for_nesting, name, range)
    let mut queue: VecDeque<(Option<PathBuf>, String, Option<String>)> =
        roots.into_iter().map(|(n, r)| (None, n, r)).collect();
    let mut visited: HashSet<(PathBuf, String)> = HashSet::new();
    let mut installed_summary: Vec<(String, String)> = Vec::new();

    while let Some((parent_pkg_dir, name, range)) = queue.pop_front() {
        validate_package_name(&name)?;
        let (dest, already_matching) = resolve_install_target(
            &node_modules,
            parent_pkg_dir.as_deref(),
            &name,
            range.as_deref(),
        )?;
        if !visited.insert((dest.clone(), name.clone())) {
            continue;
        }

        if let Some((ver, deps)) = already_matching {
            for (dep_name, dep_range) in &deps {
                validate_package_name(dep_name)?;
                queue.push_back((
                    Some(dest.clone()),
                    dep_name.clone(),
                    Some(dep_range.clone()),
                ));
            }
            if parent_pkg_dir.is_none() {
                lock.packages
                    .entry(name.clone())
                    .or_insert_with(|| LockedPackage {
                        version: ver.to_string(),
                        resolved: String::new(),
                        integrity: None,
                        dependencies: deps,
                    });
            }
            installed_summary.push((name, ver.to_string()));
            continue;
        }

        if let Some(parent_nm) = dest.parent() {
            fs::create_dir_all(parent_nm).map_err(|e| {
                format!(
                    "Failed to create nested node_modules '{}': {}",
                    parent_nm.display(),
                    e
                )
            })?;
        }

        let meta = fetch_registry_metadata(&name)?;
        let resolved = select_best_version(&meta, &name, range.as_deref())?;
        let tgz_bytes = fetch_bytes_blocking(&resolved.tarball_url)?;
        let verified_integrity = verify_tarball_integrity(
            &tgz_bytes,
            resolved.integrity.as_deref(),
            resolved.shasum.as_deref(),
        )?;
        extract_tgz_to_dir(&tgz_bytes, &dest)?;

        for (dep_name, dep_range) in &resolved.dependencies {
            validate_package_name(dep_name)?;
            queue.push_back((
                Some(dest.clone()),
                dep_name.clone(),
                Some(dep_range.clone()),
            ));
        }

        let ver_str = resolved.version.to_string();
        if dest.parent() == Some(node_modules.as_path()) {
            lock.packages.insert(
                name.clone(),
                LockedPackage {
                    version: ver_str.clone(),
                    resolved: resolved.tarball_url,
                    integrity: Some(verified_integrity),
                    dependencies: resolved.dependencies,
                },
            );
        }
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
    fs::write(&path, format!("{}\n", json)).map_err(|e| format!("Failed to write kod.lock: {}", e))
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
    let content =
        fs::read_to_string(&pkg_path).map_err(|e| format!("Failed to read package.json: {}", e))?;
    let pkg: serde_json::Value =
        serde_json::from_str(&content).map_err(|e| format!("Invalid package.json: {}", e))?;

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

    #[test]
    fn rejects_path_traversal_package_names_and_http_tarballs() {
        let tmp = std::env::temp_dir().join(format!("kod_pkg_sec_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        // Path traversal in package name must fail immediately with a validation error (not network/fs)
        let err = install_graph(&tmp, vec![("../evil".to_string(), None)]).unwrap_err();
        assert!(
            err.to_lowercase().contains("invalid package name"),
            "expected invalid package name error, got: {}",
            err
        );

        let entry = serde_json::json!({
            "dist": {
                "tarball": "http://registry.npmjs.org/ms/-/ms-2.1.3.tgz",
                "integrity": "sha512-abc"
            }
        });
        let ver = Version::parse("2.1.3").unwrap();
        let res = extract_resolved_version(ver, &entry, "ms");
        assert!(res.is_err(), "http:// tarball URL must be rejected");

        for bad in [
            "../evil",
            "a/b",
            "@scope/a/b",
            "@scope/../x",
            ".hidden",
            "_priv",
            "a\\b",
            "",
        ] {
            assert!(
                validate_package_name(bad).is_err(),
                "expected '{}' to be rejected",
                bad
            );
        }
        for good in ["ms", "@types/node", "lodash.get", "is-odd_1"] {
            assert!(
                validate_package_name(good).is_ok(),
                "expected '{}' to be accepted",
                good
            );
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn verifies_sha512_integrity_and_sha1_shasum() {
        let payload = b"fake-tarball-content";
        let sha512_sri = format!("sha512-{}", BASE64_STANDARD.encode(Sha512::digest(payload)));
        let sha1_hex = hex::encode(Sha1::digest(payload));

        assert_eq!(
            verify_tarball_integrity(payload, Some(&sha512_sri), Some(&sha1_hex)).unwrap(),
            sha512_sri
        );
        assert_eq!(
            verify_tarball_integrity(payload, None, Some(&sha1_hex)).unwrap(),
            format!("sha1-{}", sha1_hex)
        );
        assert!(verify_tarball_integrity(b"tampered", Some(&sha512_sri), None).is_err());
        assert!(verify_tarball_integrity(b"tampered", None, Some(&sha1_hex)).is_err());
        assert!(verify_tarball_integrity(payload, None, None).is_err());
    }

    #[test]
    fn version_conflict_nests_transitive_and_rejects_conflicting_root() {
        let tmp = std::env::temp_dir().join(format!("kod_pkg_conflict_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let nm = tmp.join("node_modules");
        let existing = nm.join("shared");
        let parent_pkg = nm.join("consumer-b");
        fs::create_dir_all(&existing).unwrap();
        fs::create_dir_all(&parent_pkg).unwrap();
        fs::write(
            existing.join("package.json"),
            r#"{"name":"shared","version":"2.0.0"}"#,
        )
        .unwrap();

        // Matching version reuses root
        let (reused_dest, reused) =
            resolve_install_target(&nm, Some(&parent_pkg), "shared", Some("^2.0.0")).unwrap();
        assert_eq!(reused_dest, existing);
        assert!(reused.is_some());

        // Incompatible transitive version nests inside parent's node_modules
        let (nested_dest, nested) =
            resolve_install_target(&nm, Some(&parent_pkg), "shared", Some("^1.0.0")).unwrap();
        assert_eq!(nested_dest, parent_pkg.join("node_modules").join("shared"));
        assert!(nested.is_none());

        // Incompatible root conflict returns explicit error
        let root_err = resolve_install_target(&nm, None, "shared", Some("^1.0.0")).unwrap_err();
        assert!(root_err.contains("Version conflict"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
