//! ES Modules (ESM) support for KodKodJS via SpiderMonkey module hooks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};

use mozjs::context::JSContext;
use mozjs::conversions::{jsstr_to_string, ToJSValConvertible};
use mozjs::jsapi::{self, CurrentGlobalOrNull, JS_GetProperty, ModuleErrorBehaviour, ModuleType};
use mozjs::jsval::{ObjectValue, UndefinedValue};
use mozjs::realm::AutoRealm;
use mozjs::rooted;
use mozjs::rust::wrappers2::{
    CompileJsonModule1, CompileModule1, FinishLoadingImportedModule,
    FinishLoadingImportedModuleFailedWithPendingException, GetModuleRequestSpecifier,
    GetModuleRequestType, JS_DefineProperty, JS_GetModulePrivate, JS_GetScriptPrivate,
    LoadRequestedModules1, ModuleEvaluate, ModuleLink, ThrowOnModuleEvaluationFailure,
};
use mozjs::rust::{transform_str_to_source_text, CompileOptionsWrapper, HandleObject};

use crate::CoreError;

const BUILTIN_MODULES: &[&str] = &[
    "process",
    "path",
    "events",
    "fs",
    "fs/promises",
    "buffer",
    "util",
    "os",
    "stream",
    "stream/web",
    "http",
    "crypto",
    "zlib",
    "dns",
    "net",
    "dgram",
    "tls",
    "https",
    "url",
    "string_decoder",
    "querystring",
    "tty",
    "assert",
    "assert/strict",
    "diagnostics_channel",
    "child_process",
    "async_hooks",
    "timers",
    "timers/promises",
    "test",
    "ws",
    "websocket",
    "web",
    "worker_threads",
    "sqlite",
    "perf_hooks",
    "readline",
    "readline/promises",
    "vm",
    "cluster",
    "http2",
];

thread_local! {
    static ESM_CACHE: RefCell<HashMap<String, *mut jsapi::JSObject>> = RefCell::new(HashMap::new());
}

/// RAII guard that clears the thread-local ESM module pointer cache on entry and exit.
pub struct EsmCacheGuard;

impl EsmCacheGuard {
    pub fn new() -> Self {
        ESM_CACHE.with(|c| c.borrow_mut().clear());
        Self
    }
}

impl Default for EsmCacheGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for EsmCacheGuard {
    fn drop(&mut self) {
        ESM_CACHE.with(|c| c.borrow_mut().clear());
    }
}

/// Strip an optional `esm:` prefix from an entry filename.
pub fn strip_esm_prefix(filename: &str) -> &str {
    filename.strip_prefix("esm:").unwrap_or(filename)
}

/// Detect whether `filename` should be executed as an ES Module.
pub fn is_esm_entry(filename: &str) -> bool {
    if filename.starts_with("esm:") {
        return true;
    }
    if filename.ends_with(".mjs") || filename.ends_with(".mts") {
        return true;
    }
    if filename.ends_with(".cjs") || filename.ends_with(".cts") {
        return false;
    }
    if filename.ends_with(".js") || filename.ends_with(".ts") || filename.ends_with(".tsx") {
        return is_nearest_package_type_module(Path::new(filename));
    }
    false
}

/// Detect whether `filename` (with already-transpiled JS source) should be
/// executed as an ES Module.
pub fn is_esm_entry_with_source(filename: &str, js_source: &str) -> bool {
    if is_esm_entry(filename) {
        return true;
    }
    let clean = strip_esm_prefix(filename);
    if crate::ts::is_typescript_file(clean) && !clean.ends_with(".cts") {
        return crate::ts::has_esm_syntax(js_source);
    }
    false
}

/// Walk up ancestor directories to find the nearest `package.json` and check `"type": "module"`.
fn is_nearest_package_type_module(path: &Path) -> bool {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut cur = abs.parent();
    while let Some(dir) = cur {
        let pkg_path = dir.join("package.json");
        if pkg_path.is_file() {
            if let Ok(content) = std::fs::read_to_string(&pkg_path) {
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
                    return json.get("type").and_then(|v| v.as_str()) == Some("module");
                }
            }
            return false;
        }
        cur = dir.parent();
    }
    false
}

/// Convert a filesystem path to a canonical `file:///...` URL.
pub fn path_to_file_url(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    #[allow(unused_mut)]
    let mut s = canonical.to_string_lossy().to_string();
    #[cfg(windows)]
    {
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            s = stripped.to_string();
        }
        s = s.replace('\\', "/");
    }
    if s.starts_with('/') {
        format!("file://{}", s)
    } else {
        format!("file:///{}", s)
    }
}

/// Convert a `file:///...` URL back to a `PathBuf`.
pub fn file_url_to_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    #[allow(unused_mut)]
    let mut decoded = percent_decode(rest);
    #[cfg(windows)]
    {
        if decoded.starts_with('/')
            && decoded.as_bytes().get(2) == Some(&b':')
            && decoded
                .as_bytes()
                .get(1)
                .map(|b| b.is_ascii_alphabetic())
                .unwrap_or(false)
        {
            decoded = decoded[1..].to_string();
        }
        decoded = decoded.replace('/', "\\");
    }
    Some(PathBuf::from(decoded))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

enum ResolvedModule {
    Builtin {
        canonical_url: String,
        require_id: String,
    },
    File {
        canonical_url: String,
        path: PathBuf,
        kind: FileModuleKind,
    },
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum FileModuleKind {
    Esm,
    Json,
    Cjs,
}

fn is_builtin_specifier(specifier: &str) -> Option<(String, String)> {
    if specifier == "kod:test"
        || specifier == "bun:test"
        || specifier == "kod:ws"
        || specifier == "kod:sqlite"
        || specifier == "bun:sqlite"
    {
        return Some((specifier.to_string(), specifier.to_string()));
    }
    if let Some(name) = specifier.strip_prefix("node:") {
        if BUILTIN_MODULES.contains(&name) {
            return Some((specifier.to_string(), specifier.to_string()));
        }
        return Some((specifier.to_string(), specifier.to_string()));
    }
    if BUILTIN_MODULES.contains(&specifier) {
        return Some((format!("node:{}", specifier), specifier.to_string()));
    }
    None
}

fn probe_file_with_extensions(base: &Path) -> Option<PathBuf> {
    if base.is_file() {
        return Some(base.to_path_buf());
    }
    for ext in ["mjs", "js", "mts", "ts", "tsx", "cjs", "cts", "json"] {
        let candidate = PathBuf::from(format!("{}.{}", base.display(), ext));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if base.is_dir() {
        let pkg_path = base.join("package.json");
        if pkg_path.is_file() {
            if let Some(resolved) = resolve_package_json_entry(base, &pkg_path, ".") {
                return Some(resolved);
            }
        }
        for idx in [
            "index.mjs",
            "index.js",
            "index.mts",
            "index.ts",
            "index.tsx",
            "index.cjs",
            "index.cts",
            "index.json",
        ] {
            let candidate = base.join(idx);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn pick_conditional_export(val: &serde_json::Value) -> Option<String> {
    match val {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Object(map) => {
            for key in ["import", "module", "node", "default", "require"] {
                if let Some(sub) = map.get(key) {
                    if let Some(res) = pick_conditional_export(sub) {
                        return Some(res);
                    }
                }
            }
            None
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                if let Some(res) = pick_conditional_export(item) {
                    return Some(res);
                }
            }
            None
        }
        _ => None,
    }
}

fn resolve_package_json_entry(pkg_dir: &Path, pkg_path: &Path, subpath: &str) -> Option<PathBuf> {
    let content = std::fs::read_to_string(pkg_path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&content).ok()?;

    if let Some(exports) = json.get("exports") {
        let target = if subpath == "." {
            if let Some(obj) = exports.as_object() {
                if let Some(dot) = obj.get(".") {
                    pick_conditional_export(dot)
                } else {
                    pick_conditional_export(exports)
                }
            } else {
                pick_conditional_export(exports)
            }
        } else if let Some(obj) = exports.as_object() {
            let key = format!("./{}", subpath.trim_start_matches("./"));
            obj.get(&key).and_then(pick_conditional_export)
        } else {
            None
        };

        if let Some(t) = target {
            let joined = pkg_dir.join(t.trim_start_matches("./"));
            if let Some(found) = probe_file_with_extensions(&joined) {
                return Some(found);
            }
        }
    }

    if subpath == "." {
        for field in ["module", "main"] {
            if let Some(entry) = json.get(field).and_then(|v| v.as_str()) {
                let joined = pkg_dir.join(entry.trim_start_matches("./"));
                if let Some(found) = probe_file_with_extensions(&joined) {
                    return Some(found);
                }
            }
        }
        for idx in ["index.mjs", "index.js", "index.cjs"] {
            let candidate = pkg_dir.join(idx);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    } else {
        let joined = pkg_dir.join(subpath.trim_start_matches("./"));
        if let Some(found) = probe_file_with_extensions(&joined) {
            return Some(found);
        }
    }

    None
}

fn split_bare_specifier(specifier: &str) -> (&str, &str) {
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

fn resolve_bare_node_modules(base_dir: &Path, specifier: &str) -> Option<PathBuf> {
    let (pkg_name, subpath) = split_bare_specifier(specifier);
    let sub_key = if subpath.is_empty() { "." } else { subpath };

    let mut cur = Some(base_dir);
    while let Some(dir) = cur {
        let pkg_dir = dir.join("node_modules").join(pkg_name);
        if pkg_dir.is_dir() {
            let pkg_json = pkg_dir.join("package.json");
            if pkg_json.is_file() {
                if let Some(found) = resolve_package_json_entry(&pkg_dir, &pkg_json, sub_key) {
                    return Some(found);
                }
            } else if subpath.is_empty() {
                if let Some(found) = probe_file_with_extensions(&pkg_dir) {
                    return Some(found);
                }
            } else {
                let candidate = pkg_dir.join(subpath);
                if let Some(found) = probe_file_with_extensions(&candidate) {
                    return Some(found);
                }
            }
        }
        cur = dir.parent();
    }
    None
}

fn classify_file_module(path: &Path, req_type: ModuleType) -> FileModuleKind {
    if req_type == ModuleType::JSON || path.extension().and_then(|e| e.to_str()) == Some("json") {
        return FileModuleKind::Json;
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some("mjs" | "mts") => FileModuleKind::Esm,
        Some("cjs" | "cts") => FileModuleKind::Cjs,
        Some("js") => {
            if is_nearest_package_type_module(path) {
                FileModuleKind::Esm
            } else {
                FileModuleKind::Cjs
            }
        }
        Some("ts" | "tsx") => {
            if is_nearest_package_type_module(path) {
                FileModuleKind::Esm
            } else if let Ok(src) = std::fs::read_to_string(path) {
                let path_str = path.to_string_lossy();
                match crate::ts::transpile_ts(&src, &path_str) {
                    Ok(js) if crate::ts::has_esm_syntax(&js) => FileModuleKind::Esm,
                    _ => FileModuleKind::Cjs,
                }
            } else {
                FileModuleKind::Esm
            }
        }
        _ => FileModuleKind::Esm,
    }
}

fn resolve_module(
    referencing_url: Option<&str>,
    specifier: &str,
    req_type: ModuleType,
) -> Result<ResolvedModule, String> {
    if let Some((canonical_url, require_id)) = is_builtin_specifier(specifier) {
        return Ok(ResolvedModule::Builtin {
            canonical_url,
            require_id,
        });
    }

    let base_dir = referencing_url
        .and_then(file_url_to_path)
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let resolved_path = if specifier.starts_with("file://") {
        let p = file_url_to_path(specifier)
            .ok_or_else(|| format!("Invalid file URL '{}'", specifier))?;
        probe_file_with_extensions(&p)
            .ok_or_else(|| format!("Cannot find module '{}'", specifier))?
    } else if specifier.starts_with("./")
        || specifier.starts_with("../")
        || specifier.starts_with('/')
    {
        let candidate = if specifier.starts_with('/') {
            PathBuf::from(specifier)
        } else {
            base_dir.join(specifier)
        };
        probe_file_with_extensions(&candidate).ok_or_else(|| {
            format!(
                "Cannot find module '{}' imported from '{}'",
                specifier,
                base_dir.display()
            )
        })?
    } else {
        resolve_bare_node_modules(&base_dir, specifier).ok_or_else(|| {
            format!(
                "Cannot find package '{}' imported from '{}'",
                specifier,
                base_dir.display()
            )
        })?
    };

    let canonical_path = std::fs::canonicalize(&resolved_path).unwrap_or(resolved_path);
    let canonical_url = path_to_file_url(&canonical_path);
    let kind = classify_file_module(&canonical_path, req_type);

    Ok(ResolvedModule::File {
        canonical_url,
        path: canonical_path,
        kind,
    })
}

unsafe fn store_in_cache(
    cx: &mut JSContext,
    canonical_url: &str,
    module_obj: *mut jsapi::JSObject,
) {
    ESM_CACHE.with(|c| {
        c.borrow_mut().insert(canonical_url.to_string(), module_obj);
    });

    let raw_cx = cx.raw_cx();
    let global_ptr = CurrentGlobalOrNull(raw_cx);
    if global_ptr.is_null() {
        return;
    }
    rooted!(in(raw_cx) let global = global_ptr);
    rooted!(in(raw_cx) let mut cache_val = UndefinedValue());
    let cache_prop = CString::new("__kod_esm_cache").unwrap();
    if JS_GetProperty(
        raw_cx,
        global.handle().into(),
        cache_prop.as_ptr(),
        cache_val.handle_mut().into(),
    ) && cache_val.get().is_object()
    {
        rooted!(in(raw_cx) let cache_obj = cache_val.get().to_object());
        rooted!(in(raw_cx) let mod_val = ObjectValue(module_obj));
        if let Ok(c_url) = CString::new(canonical_url) {
            let _ = JS_DefineProperty(
                cx,
                cache_obj.handle(),
                c_url.as_ptr(),
                mod_val.handle(),
                jsapi::JSPROP_ENUMERATE as u32,
            );
        }
    }
}

unsafe fn set_module_private_url(cx: &mut JSContext, module_obj: *mut jsapi::JSObject, url: &str) {
    let raw_cx = cx.raw_cx();
    rooted!(in(raw_cx) let mut priv_val = UndefinedValue());
    url.to_jsval(cx, priv_val.handle_mut());
    let val = priv_val.get();
    jsapi::SetModulePrivate(module_obj, &val as *const jsapi::Value);
}

unsafe fn synthesize_cjs_wrapper_source(
    cx: &mut JSContext,
    require_id: &str,
) -> Result<String, ()> {
    let raw_cx = cx.raw_cx();
    let global_ptr = CurrentGlobalOrNull(raw_cx);
    if global_ptr.is_null() {
        return Err(());
    }
    rooted!(in(raw_cx) let global = global_ptr);
    rooted!(in(raw_cx) let mut rval = UndefinedValue());
    let script = format!("globalThis.__kod_get_cjs_export_keys({:?});", require_id);
    let cname = CString::new("<esm-cjs-interop>").unwrap();
    let opts = CompileOptionsWrapper::new(cx, cname, 1);
    mozjs::rust::evaluate_script(cx, global.handle(), &script, rval.handle_mut(), opts)?;

    let mut keys: Vec<String> = Vec::new();
    if rval.get().is_string() {
        if let Some(jsstr) = NonNull::new(rval.get().to_string()) {
            let json_str = jsstr_to_string(cx, jsstr);
            if let Ok(parsed) = serde_json::from_str::<Vec<String>>(&json_str) {
                keys = parsed;
            }
        }
    }

    let mut out = format!(
        "const __m = globalThis.require({:?});\nexport default __m;\n",
        require_id
    );
    for k in keys {
        out.push_str(&format!("export const {} = __m.{};\n", k, k));
    }
    Ok(out)
}

unsafe fn compile_and_cache_module(
    cx: &mut JSContext,
    canonical_url: &str,
    source: &str,
    is_json: bool,
) -> Option<*mut jsapi::JSObject> {
    let c_url = CString::new(canonical_url).ok()?;
    let mut opts = CompileOptionsWrapper::new(cx, c_url, 1);
    opts.set_is_run_once(true);

    let mut src_buf = transform_str_to_source_text(source);
    let module = if is_json {
        CompileJsonModule1(cx, opts.ptr, &mut src_buf)
    } else {
        CompileModule1(cx, opts.ptr, &mut src_buf)
    };
    if module.is_null() {
        return None;
    }

    let raw_cx = cx.raw_cx();
    rooted!(in(raw_cx) let module_root = module);
    set_module_private_url(cx, module_root.get(), canonical_url);
    store_in_cache(cx, canonical_url, module_root.get());
    Some(module_root.get())
}

unsafe fn report_js_error(cx: *mut jsapi::JSContext, msg: &str) {
    if let Ok(cmsg) = CString::new(msg) {
        let fmt = CString::new("%s").unwrap();
        jsapi::JS_ReportErrorUTF8(cx, fmt.as_ptr(), cmsg.as_ptr());
    }
}

/// SpiderMonkey `HostLoadImportedModule` hook (handles both static `import` and dynamic `import()`).
///
/// # Safety
/// Caller (`mozjs` runtime) must pass valid, non-dangling SpiderMonkey `JSContext` and handle pointers.
pub unsafe extern "C" fn module_load_hook(
    raw_cx: *mut jsapi::JSContext,
    referrer: jsapi::Handle<*mut jsapi::JSScript>,
    module_request: jsapi::Handle<*mut jsapi::JSObject>,
    _host_defined: jsapi::Handle<jsapi::Value>,
    payload: jsapi::Handle<jsapi::Value>,
    _line_number: u32,
    _column_number: jsapi::ColumnNumberOneOrigin,
) -> bool {
    let Some(cx_ptr) = NonNull::new(raw_cx) else {
        return false;
    };
    let mut cx = JSContext::from_ptr(cx_ptr);

    let referrer_handle = mozjs::rust::Handle::from_raw(referrer);
    let request_handle = mozjs::rust::Handle::from_raw(module_request);
    let payload_handle = mozjs::rust::Handle::from_raw(payload);

    let spec_jsstr = GetModuleRequestSpecifier(&cx, request_handle);
    let Some(spec_non_null) = NonNull::new(spec_jsstr) else {
        return false;
    };
    let specifier = jsstr_to_string(&cx, spec_non_null);
    let req_type = GetModuleRequestType(&cx, request_handle);

    let mut referencing_url: Option<String> = None;
    if !referrer_handle.get().is_null() {
        rooted!(in(raw_cx) let mut script_priv = UndefinedValue());
        JS_GetScriptPrivate(referrer_handle.get(), script_priv.handle_mut());
        if script_priv.get().is_string() {
            if let Some(s) = NonNull::new(script_priv.get().to_string()) {
                referencing_url = Some(jsstr_to_string(&cx, s));
            }
        }
    }

    let resolved = match resolve_module(referencing_url.as_deref(), &specifier, req_type) {
        Ok(r) => r,
        Err(err_msg) => {
            report_js_error(raw_cx, &err_msg);
            let _ = FinishLoadingImportedModuleFailedWithPendingException(&mut cx, payload_handle);
            return true;
        }
    };

    let canonical_url = match &resolved {
        ResolvedModule::Builtin { canonical_url, .. } => canonical_url.clone(),
        ResolvedModule::File { canonical_url, .. } => canonical_url.clone(),
    };

    if let Some(cached) = ESM_CACHE.with(|c| c.borrow().get(&canonical_url).copied()) {
        rooted!(in(raw_cx) let module_root = cached);
        return FinishLoadingImportedModule(
            &mut cx,
            referrer_handle,
            request_handle,
            payload_handle,
            module_root.handle(),
            true,
        );
    }

    let compiled: Option<*mut jsapi::JSObject> = match resolved {
        ResolvedModule::Builtin {
            canonical_url,
            require_id,
        } => match synthesize_cjs_wrapper_source(&mut cx, &require_id) {
            Ok(src) => compile_and_cache_module(&mut cx, &canonical_url, &src, false),
            Err(()) => {
                let _ =
                    FinishLoadingImportedModuleFailedWithPendingException(&mut cx, payload_handle);
                return true;
            }
        },
        ResolvedModule::File {
            canonical_url,
            path,
            kind,
        } => match kind {
            FileModuleKind::Cjs => {
                let path_str = path.to_string_lossy().into_owned();
                match synthesize_cjs_wrapper_source(&mut cx, &path_str) {
                    Ok(src) => compile_and_cache_module(&mut cx, &canonical_url, &src, false),
                    Err(()) => {
                        let _ = FinishLoadingImportedModuleFailedWithPendingException(
                            &mut cx,
                            payload_handle,
                        );
                        return true;
                    }
                }
            }
            FileModuleKind::Json => match std::fs::read_to_string(&path) {
                Ok(src) => compile_and_cache_module(&mut cx, &canonical_url, &src, true),
                Err(e) => {
                    report_js_error(
                        raw_cx,
                        &format!("Failed to read JSON module '{}': {}", path.display(), e),
                    );
                    let _ = FinishLoadingImportedModuleFailedWithPendingException(
                        &mut cx,
                        payload_handle,
                    );
                    return true;
                }
            },
            FileModuleKind::Esm => match std::fs::read_to_string(&path) {
                Ok(src) => {
                    let path_str = path.to_string_lossy();
                    let final_src = if crate::ts::is_typescript_file(&path_str) {
                        match crate::ts::transpile_ts_with_map(&src, &path_str) {
                            Ok((js, map_opt)) => {
                                if let Some(map_json) = map_opt {
                                    crate::ts::register_source_map(&canonical_url, &map_json);
                                }
                                js
                            }
                            Err(e) => {
                                report_js_error(raw_cx, &e);
                                let _ = FinishLoadingImportedModuleFailedWithPendingException(
                                    &mut cx,
                                    payload_handle,
                                );
                                return true;
                            }
                        }
                    } else {
                        src
                    };
                    compile_and_cache_module(&mut cx, &canonical_url, &final_src, false)
                }
                Err(e) => {
                    report_js_error(
                        raw_cx,
                        &format!("Failed to read module '{}': {}", path.display(), e),
                    );
                    let _ = FinishLoadingImportedModuleFailedWithPendingException(
                        &mut cx,
                        payload_handle,
                    );
                    return true;
                }
            },
        },
    };

    let Some(module_obj) = compiled else {
        let _ = FinishLoadingImportedModuleFailedWithPendingException(&mut cx, payload_handle);
        return true;
    };

    rooted!(in(raw_cx) let module_root = module_obj);

    let is_dynamic_import = if payload_handle.get().is_object() {
        rooted!(in(raw_cx) let payload_obj = payload_handle.get().to_object());
        jsapi::IsPromiseObject(payload_obj.handle().into())
    } else {
        false
    };

    if is_dynamic_import {
        rooted!(in(raw_cx) let host_defined = UndefinedValue());
        rooted!(in(raw_cx) let mut load_promise = ptr::null_mut::<jsapi::JSObject>());
        if !LoadRequestedModules1(
            &mut cx,
            module_root.handle(),
            host_defined.handle(),
            load_promise.handle_mut(),
        ) {
            let _ = FinishLoadingImportedModuleFailedWithPendingException(&mut cx, payload_handle);
            return true;
        }
        crate::run_jobs_current_global(&mut cx);
        if !load_promise.get().is_null()
            && !ThrowOnModuleEvaluationFailure(
                &mut cx,
                load_promise.handle(),
                ModuleErrorBehaviour::ThrowModuleErrorsSync,
            )
        {
            let _ = FinishLoadingImportedModuleFailedWithPendingException(&mut cx, payload_handle);
            return true;
        }
    }

    FinishLoadingImportedModule(
        &mut cx,
        referrer_handle,
        request_handle,
        payload_handle,
        module_root.handle(),
        true,
    )
}

/// SpiderMonkey `HostGetImportMetaProperties` hook (populates `import.meta.url`).
///
/// # Safety
/// Caller (`mozjs` runtime) must pass valid SpiderMonkey `JSContext`, module, and metadata handles.
pub unsafe extern "C" fn module_metadata_hook(
    raw_cx: *mut jsapi::JSContext,
    module_record: jsapi::Handle<*mut jsapi::JSObject>,
    meta_object: jsapi::Handle<*mut jsapi::JSObject>,
) -> bool {
    let Some(cx_ptr) = NonNull::new(raw_cx) else {
        return false;
    };
    let mut cx = JSContext::from_ptr(cx_ptr);

    let mod_handle = mozjs::rust::Handle::from_raw(module_record);
    let meta_handle = mozjs::rust::Handle::from_raw(meta_object);

    rooted!(in(raw_cx) let mut priv_val = UndefinedValue());
    JS_GetModulePrivate(mod_handle.get(), priv_val.handle_mut());

    if priv_val.get().is_string() {
        let url_cname = CString::new("url").unwrap();
        if !JS_DefineProperty(
            &mut cx,
            meta_handle,
            url_cname.as_ptr(),
            priv_val.handle(),
            jsapi::JSPROP_ENUMERATE as u32,
        ) {
            return false;
        }
    }
    true
}

/// Compile, link, and start evaluating an entry ES Module.
/// Returns the module evaluation promise object (if any) so the caller can drive
/// the event loop and then call `finish_esm_evaluation`.
///
/// # Safety
/// `cx` must be a valid active SpiderMonkey `JSContext` and `global` must be a rooted global object in `cx`.
pub unsafe fn start_esm_entry(
    cx: &mut JSContext,
    global: HandleObject,
    source: &str,
    filename: &str,
) -> Result<Option<*mut jsapi::JSObject>, CoreError> {
    let mut realm = AutoRealm::new_from_handle(cx, global);
    let cx = &mut *realm;

    let actual_path = Path::new(strip_esm_prefix(filename));
    let canonical_url = path_to_file_url(actual_path);

    let module_obj =
        compile_and_cache_module(cx, &canonical_url, source, false).ok_or_else(|| {
            CoreError::ExecutionFailed(format!("Failed to compile ES module '{}'", filename))
        })?;

    let raw_cx = cx.raw_cx();
    rooted!(in(raw_cx) let module_root = module_obj);
    rooted!(in(raw_cx) let host_defined = UndefinedValue());
    rooted!(in(raw_cx) let mut load_promise = ptr::null_mut::<jsapi::JSObject>());

    if !LoadRequestedModules1(
        cx,
        module_root.handle(),
        host_defined.handle(),
        load_promise.handle_mut(),
    ) {
        return Err(CoreError::ExecutionFailed(format!(
            "Failed to load requested modules for '{}'",
            filename
        )));
    }
    crate::run_jobs_current_global(cx);

    if !load_promise.get().is_null()
        && !ThrowOnModuleEvaluationFailure(
            cx,
            load_promise.handle(),
            ModuleErrorBehaviour::ThrowModuleErrorsSync,
        )
    {
        return Err(CoreError::ExecutionFailed(format!(
            "Module loading failed for '{}'",
            filename
        )));
    }

    if !ModuleLink(cx, module_root.handle()) {
        return Err(CoreError::ExecutionFailed(format!(
            "Module linking failed for '{}'",
            filename
        )));
    }

    rooted!(in(raw_cx) let mut eval_rval = UndefinedValue());
    if !ModuleEvaluate(cx, module_root.handle(), eval_rval.handle_mut()) {
        return Err(CoreError::ExecutionFailed(format!(
            "Module evaluation failed for '{}'",
            filename
        )));
    }
    crate::run_jobs_current_global(cx);

    if eval_rval.get().is_object() {
        Ok(Some(eval_rval.get().to_object()))
    } else {
        Ok(None)
    }
}

/// Verify the module evaluation promise did not reject after the event loop completes.
///
/// # Safety
/// `cx` must be a valid active SpiderMonkey `JSContext`, `global` a rooted global, and `eval_promise_ptr` (if `Some`) a valid `JSObject` pointer.
pub unsafe fn finish_esm_evaluation(
    cx: &mut JSContext,
    global: HandleObject,
    eval_promise_ptr: Option<*mut jsapi::JSObject>,
    filename: &str,
) -> Result<(), CoreError> {
    if let Some(ptr) = eval_promise_ptr {
        if !ptr.is_null() {
            let mut realm = AutoRealm::new_from_handle(cx, global);
            let cx = &mut *realm;
            let raw_cx = cx.raw_cx();
            rooted!(in(raw_cx) let eval_promise = ptr);
            if !ThrowOnModuleEvaluationFailure(
                cx,
                eval_promise.handle(),
                ModuleErrorBehaviour::ThrowModuleErrorsSync,
            ) {
                return Err(CoreError::ExecutionFailed(format!(
                    "ES module evaluation rejected in '{}'",
                    filename
                )));
            }
        }
    }
    Ok(())
}
