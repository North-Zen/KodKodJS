//! Built-in recursive module graph bundler (`kod build`).
//!
//! Bundles `.js`, `.ts`, `.tsx`, `.mjs`, `.cjs`, and `.json` modules into a
//! single self-contained CommonJS/IIFE JavaScript file runnable by `kod` or `node`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, BindingPattern, Declaration, ExportDefaultDeclarationKind, Expression,
    ImportDeclarationSpecifier, ModuleExportName, Statement,
};
use oxc_ast_visit::{walk, Visit};
use oxc_codegen::{Codegen, CodegenOptions};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType, Span};

const BUILTIN_MODULES: &[&str] = &[
    "assert",
    "async_hooks",
    "buffer",
    "child_process",
    "console",
    "crypto",
    "diagnostics_channel",
    "dns",
    "events",
    "fs",
    "fs/promises",
    "http",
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

#[derive(Debug, Clone)]
pub struct BundleOptions {
    pub entry: PathBuf,
    pub outfile: Option<PathBuf>,
    pub outdir: Option<PathBuf>,
    pub minify: bool,
}

#[derive(Debug, Clone)]
enum ResolvedTarget {
    External(String),
    File(PathBuf),
}

#[derive(Debug, Clone)]
struct BundledModule {
    id: usize,
    code: String,
    is_async: bool,
}

#[derive(Debug, Clone)]
struct TextEdit {
    start: usize,
    end: usize,
    replacement: String,
}

struct RequireAndAwaitVisitor<'a> {
    requires: Vec<(Span, String)>,
    has_top_level_await: bool,
    fn_depth: usize,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl<'a> RequireAndAwaitVisitor<'a> {
    fn new() -> Self {
        Self {
            requires: Vec::new(),
            has_top_level_await: false,
            fn_depth: 0,
            _marker: std::marker::PhantomData,
        }
    }
}

impl<'a> Visit<'a> for RequireAndAwaitVisitor<'a> {
    fn visit_function(&mut self, it: &oxc_ast::ast::Function<'a>, flags: oxc_semantic::ScopeFlags) {
        self.fn_depth += 1;
        walk::walk_function(self, it, flags);
        self.fn_depth -= 1;
    }

    fn visit_arrow_function_expression(
        &mut self,
        it: &oxc_ast::ast::ArrowFunctionExpression<'a>,
    ) {
        self.fn_depth += 1;
        walk::walk_arrow_function_expression(self, it);
        self.fn_depth -= 1;
    }

    fn visit_await_expression(&mut self, it: &oxc_ast::ast::AwaitExpression<'a>) {
        if self.fn_depth == 0 {
            self.has_top_level_await = true;
        }
        walk::walk_await_expression(self, it);
    }

    fn visit_call_expression(&mut self, it: &oxc_ast::ast::CallExpression<'a>) {
        if let Expression::Identifier(ident) = &it.callee {
            if ident.name == "require" && it.arguments.len() == 1 {
                if let Argument::StringLiteral(lit) = &it.arguments[0] {
                    self.requires
                        .push((it.span, lit.value.as_str().unwrap_or_default().to_string()));
                }
            }
        }
        walk::walk_call_expression(self, it);
    }
}

fn is_builtin_specifier(spec: &str) -> bool {
    if spec.starts_with("node:") || spec.starts_with("kod:") || spec.starts_with("bun:") {
        return true;
    }
    BUILTIN_MODULES.contains(&spec)
}

fn normalize_path(path: &Path) -> PathBuf {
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

fn canonical_or_normalized(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| normalize_path(path))
}

fn resolve_file_with_extensions(base: &Path) -> Option<PathBuf> {
    if base.is_file() {
        return Some(canonical_or_normalized(base));
    }

    const EXTS: &[&str] = &["ts", "tsx", "mts", "cts", "js", "mjs", "cjs", "json"];
    let base_str = base.to_string_lossy();
    for ext in EXTS {
        let candidate = PathBuf::from(format!("{}.{}", base_str, ext));
        if candidate.is_file() {
            return Some(canonical_or_normalized(&candidate));
        }
    }

    // Check directory package.json
    if base.is_dir() {
        let pkg_path = base.join("package.json");
        if pkg_path.is_file() {
            if let Ok(content) = fs::read_to_string(&pkg_path) {
                if let Ok(pkg) = serde_json::from_str::<serde_json::Value>(&content) {
                    let target = extract_pkg_entry(&pkg).unwrap_or_else(|| "index.js".to_string());
                    let joined = base.join(target.trim_start_matches("./"));
                    if let Some(resolved) = resolve_file_with_extensions(&joined) {
                        return Some(resolved);
                    }
                }
            }
        }

        for ext in EXTS {
            let idx = base.join(format!("index.{}", ext));
            if idx.is_file() {
                return Some(canonical_or_normalized(&idx));
            }
        }
    }

    None
}

fn extract_pkg_entry(pkg: &serde_json::Value) -> Option<String> {
    if let Some(main) = pkg.get("main").and_then(|v| v.as_str()) {
        return Some(main.to_string());
    }
    let exports = pkg.get("exports")?;
    if let Some(s) = exports.as_str() {
        return Some(s.to_string());
    }
    if let Some(obj) = exports.as_object() {
        if let Some(dot) = obj.get(".") {
            if let Some(s) = dot.as_str() {
                return Some(s.to_string());
            }
            if let Some(dot_obj) = dot.as_object() {
                for key in ["require", "default", "import"] {
                    if let Some(s) = dot_obj.get(key).and_then(|v| v.as_str()) {
                        return Some(s.to_string());
                    }
                }
            }
        }
        for key in ["require", "default", "import"] {
            if let Some(s) = obj.get(key).and_then(|v| v.as_str()) {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn find_node_modules_package(start_dir: &Path, spec: &str) -> Option<PathBuf> {
    let mut curr = Some(start_dir);
    while let Some(dir) = curr {
        let candidate = dir.join("node_modules").join(spec);
        if let Some(resolved) = resolve_file_with_extensions(&candidate) {
            return Some(resolved);
        }
        curr = dir.parent();
    }
    None
}

fn resolve_specifier(importer: &Path, spec: &str) -> Result<ResolvedTarget, String> {
    if is_builtin_specifier(spec) {
        return Ok(ResolvedTarget::External(spec.to_string()));
    }

    let base_dir = importer.parent().unwrap_or_else(|| Path::new("."));
    if spec.starts_with("./") || spec.starts_with("../") || spec.starts_with('/') {
        let candidate = if spec.starts_with('/') {
            PathBuf::from(spec)
        } else {
            base_dir.join(spec)
        };
        if let Some(resolved) = resolve_file_with_extensions(&candidate) {
            return Ok(ResolvedTarget::File(resolved));
        }
        return Err(format!(
            "Cannot resolve module '{}' from '{}'",
            spec,
            importer.display()
        ));
    }

    if let Some(resolved) = find_node_modules_package(base_dir, spec) {
        return Ok(ResolvedTarget::File(resolved));
    }

    Err(format!(
        "Cannot resolve package '{}' from '{}'",
        spec,
        importer.display()
    ))
}

fn module_export_name_str(name: &ModuleExportName<'_>) -> String {
    match name {
        ModuleExportName::IdentifierName(id) => id.name.to_string(),
        ModuleExportName::IdentifierReference(id) => id.name.to_string(),
        ModuleExportName::StringLiteral(lit) => {
            lit.value.as_str().unwrap_or_default().to_string()
        }
    }
}

fn collect_binding_names(pat: &BindingPattern<'_>, out: &mut Vec<String>) {
    match pat {
        BindingPattern::BindingIdentifier(id) => out.push(id.name.to_string()),
        BindingPattern::ObjectPattern(obj) => {
            for prop in &obj.properties {
                collect_binding_names(&prop.value, out);
            }
            if let Some(rest) = &obj.rest {
                collect_binding_names(&rest.argument, out);
            }
        }
        BindingPattern::ArrayPattern(arr) => {
            for elem in arr.elements.iter().flatten() {
                collect_binding_names(elem, out);
            }
            if let Some(rest) = &arr.rest {
                collect_binding_names(&rest.argument, out);
            }
        }
        BindingPattern::AssignmentPattern(assign) => {
            collect_binding_names(&assign.left, out);
        }
    }
}

fn enqueue_and_format_require(
    importer: &Path,
    spec: &str,
    path_to_id: &mut HashMap<PathBuf, usize>,
    queue: &mut VecDeque<PathBuf>,
) -> Result<String, String> {
    let target = resolve_specifier(importer, spec)?;
    if let ResolvedTarget::File(ref dep_path) = target {
        if !path_to_id.contains_key(dep_path) {
            let next_id = path_to_id.len();
            path_to_id.insert(dep_path.clone(), next_id);
            queue.push_back(dep_path.clone());
        }
    }
    match &target {
        ResolvedTarget::External(spec) => {
            let escaped = serde_json::to_string(spec).unwrap_or_else(|_| format!("\"{}\"", spec));
            Ok(format!("require({})", escaped))
        }
        ResolvedTarget::File(path) => {
            let id = path_to_id.get(path).copied().unwrap_or(0);
            Ok(format!("__kod_require({})", id))
        }
    }
}

fn apply_edits(source: &str, mut edits: Vec<TextEdit>) -> String {
    edits.sort_by_key(|e| (e.start, e.end));
    let mut out = String::with_capacity(source.len());
    let mut cursor = 0usize;
    for edit in edits {
        if edit.start < cursor || edit.end > source.len() || edit.start > edit.end {
            continue;
        }
        out.push_str(&source[cursor..edit.start]);
        out.push_str(&edit.replacement);
        cursor = edit.end;
    }
    out.push_str(&source[cursor..]);
    out
}

fn process_module(
    path: &Path,
    id: usize,
    path_to_id: &mut HashMap<PathBuf, usize>,
    queue: &mut VecDeque<PathBuf>,
) -> Result<BundledModule, String> {
    let path_str = path.to_string_lossy();
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read '{}': {}", path.display(), e))?;

    if path.extension().and_then(|e| e.to_str()) == Some("json") {
        let parsed: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid JSON in '{}': {}", path.display(), e))?;
        return Ok(BundledModule {
            id,
            code: format!("module.exports = {};", parsed),
            is_async: false,
        });
    }

    let js_source = if crate::ts::is_typescript_file(&path_str) {
        crate::ts::transpile_ts(&raw, &path_str)?
    } else {
        raw
    };

    let allocator = Allocator::default();
    let source_type = SourceType::mjs();
    let parsed = Parser::new(&allocator, &js_source, source_type).parse();
    if !parsed.diagnostics.is_empty() {
        let msgs: Vec<String> = parsed.diagnostics.iter().map(|d| d.to_string()).collect();
        return Err(format!(
            "JS parse error in '{}': {}",
            path.display(),
            msgs.join("; ")
        ));
    }

    let mut visitor = RequireAndAwaitVisitor::new();
    visitor.visit_program(&parsed.program);

    let mut edits: Vec<TextEdit> = Vec::new();
    let mut has_esm_exports = false;
    let mut temp_counter = 0usize;

    for stmt in &parsed.program.body {
        match stmt {
            Statement::ImportDeclaration(decl) => {
                let spec = decl.source.value.as_str().unwrap_or_default();
                let req_expr = enqueue_and_format_require(path, spec, path_to_id, queue)?;
                let mut replacement = String::new();

                if let Some(specifiers) = &decl.specifiers {
                    if specifiers.is_empty() {
                        replacement.push_str(&format!("{};", req_expr));
                    } else {
                        let tmp = format!("__kod_imp_{}", temp_counter);
                        temp_counter += 1;
                        replacement.push_str(&format!("const {} = {};", tmp, req_expr));
                        for s in specifiers {
                            match s {
                                ImportDeclarationSpecifier::ImportDefaultSpecifier(def) => {
                                    let local = def.local.name.as_str();
                                    replacement.push_str(&format!(
                                        " const {} = ({} && {}.__esModule) ? {}.default : {};",
                                        local, tmp, tmp, tmp, tmp
                                    ));
                                }
                                ImportDeclarationSpecifier::ImportNamespaceSpecifier(ns) => {
                                    let local = ns.local.name.as_str();
                                    replacement.push_str(&format!(" const {} = {};", local, tmp));
                                }
                                ImportDeclarationSpecifier::ImportSpecifier(named) => {
                                    let imported = module_export_name_str(&named.imported);
                                    let local = named.local.name.as_str();
                                    replacement.push_str(&format!(
                                        " const {} = {}[{}];",
                                        local,
                                        tmp,
                                        serde_json::to_string(&imported).unwrap()
                                    ));
                                }
                            }
                        }
                    }
                } else {
                    replacement.push_str(&format!("{};", req_expr));
                }

                edits.push(TextEdit {
                    start: decl.span.start as usize,
                    end: decl.span.end as usize,
                    replacement,
                });
            }
            Statement::ExportDeclaration(decl) => {
                has_esm_exports = true;
                let inner = &decl.declaration;
                let inner_span = inner.span();
                let inner_src = &js_source[inner_span.start as usize..inner_span.end as usize];
                let mut replacement = inner_src.to_string();
                let mut names = Vec::new();
                match inner {
                    Declaration::VariableDeclaration(var_decl) => {
                        for d in &var_decl.declarations {
                            collect_binding_names(&d.id, &mut names);
                        }
                    }
                    Declaration::FunctionDeclaration(func) => {
                        if let Some(id) = &func.id {
                            names.push(id.name.to_string());
                        }
                    }
                    Declaration::ClassDeclaration(cls) => {
                        if let Some(id) = &cls.id {
                            names.push(id.name.to_string());
                        }
                    }
                    _ => {}
                }
                for name in names {
                    replacement.push_str(&format!(" exports.{0} = {0};", name));
                }

                edits.push(TextEdit {
                    start: decl.span.start as usize,
                    end: decl.span.end as usize,
                    replacement,
                });
            }
            Statement::ExportNamedDeclaration(decl) => {
                has_esm_exports = true;
                let mut replacement = String::new();
                for spec in &decl.specifiers {
                    let local = module_export_name_str(&spec.local);
                    let exported = module_export_name_str(&spec.exported);
                    replacement.push_str(&format!(
                        "exports[{}] = {}; ",
                        serde_json::to_string(&exported).unwrap(),
                        local
                    ));
                }

                edits.push(TextEdit {
                    start: decl.span.start as usize,
                    end: decl.span.end as usize,
                    replacement,
                });
            }
            Statement::ExportFromDeclaration(decl) => {
                has_esm_exports = true;
                let spec_str = decl.source.value.as_str().unwrap_or_default();
                let req_expr = enqueue_and_format_require(path, spec_str, path_to_id, queue)?;
                let tmp = format!("__kod_re_{}", temp_counter);
                temp_counter += 1;
                let mut replacement = format!("const {} = {};", tmp, req_expr);
                for spec in &decl.specifiers {
                    let local = module_export_name_str(&spec.local);
                    let exported = module_export_name_str(&spec.exported);
                    replacement.push_str(&format!(
                        " exports[{}] = {}[{}];",
                        serde_json::to_string(&exported).unwrap(),
                        tmp,
                        serde_json::to_string(&local).unwrap()
                    ));
                }

                edits.push(TextEdit {
                    start: decl.span.start as usize,
                    end: decl.span.end as usize,
                    replacement,
                });
            }
            Statement::ExportDefaultDeclaration(decl) => {
                has_esm_exports = true;
                let replacement = match &decl.declaration {
                    ExportDefaultDeclarationKind::FunctionDeclaration(func) => {
                        let span = func.span;
                        let inner = &js_source[span.start as usize..span.end as usize];
                        if let Some(id) = &func.id {
                            format!("{} exports.default = {};", inner, id.name)
                        } else {
                            format!("exports.default = {};", inner)
                        }
                    }
                    ExportDefaultDeclarationKind::ClassDeclaration(cls) => {
                        let span = cls.span;
                        let inner = &js_source[span.start as usize..span.end as usize];
                        if let Some(id) = &cls.id {
                            format!("{} exports.default = {};", inner, id.name)
                        } else {
                            format!("exports.default = {};", inner)
                        }
                    }
                    other => {
                        let span = other.span();
                        let inner = &js_source[span.start as usize..span.end as usize];
                        format!("exports.default = {};", inner)
                    }
                };
                edits.push(TextEdit {
                    start: decl.span.start as usize,
                    end: decl.span.end as usize,
                    replacement,
                });
            }
            Statement::ExportAllDeclaration(decl) => {
                has_esm_exports = true;
                let spec_str = decl.source.value.as_str().unwrap_or_default();
                let req_expr = enqueue_and_format_require(path, spec_str, path_to_id, queue)?;
                let replacement = if let Some(exported) = &decl.exported {
                    format!(
                        "exports[{}] = {};",
                        serde_json::to_string(&module_export_name_str(exported)).unwrap(),
                        req_expr
                    )
                } else {
                    format!("Object.assign(exports, {});", req_expr)
                };
                edits.push(TextEdit {
                    start: decl.span.start as usize,
                    end: decl.span.end as usize,
                    replacement,
                });
            }
            _ => {}
        }
    }

    // Rewrite require('...') calls to __kod_require(id) for non-external dependencies.
    for (span, spec) in visitor.requires {
        let resolved = resolve_specifier(path, &spec)?;
        if let ResolvedTarget::File(ref dep_path) = resolved {
            if !path_to_id.contains_key(dep_path) {
                let next_id = path_to_id.len();
                path_to_id.insert(dep_path.clone(), next_id);
                queue.push_back(dep_path.clone());
            }
            let dep_id = path_to_id[dep_path];
            edits.push(TextEdit {
                start: span.start as usize,
                end: span.end as usize,
                replacement: format!("__kod_require({})", dep_id),
            });
        }
    }

    let mut transformed = apply_edits(&js_source, edits);
    if has_esm_exports {
        transformed = format!(
            "Object.defineProperty(exports, \"__esModule\", {{ value: true }});\n{}",
            transformed
        );
    }

    Ok(BundledModule {
        id,
        code: transformed,
        is_async: visitor.has_top_level_await,
    })
}

fn minify_js(source: &str) -> Result<String, String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::cjs()).parse();
    if !parsed.diagnostics.is_empty() {
        let msgs: Vec<String> = parsed.diagnostics.iter().map(|d| d.to_string()).collect();
        return Err(format!("Minify parse error: {}", msgs.join("; ")));
    }
    let printed = Codegen::new()
        .with_options(CodegenOptions::minify())
        .build(&parsed.program);
    Ok(printed.code)
}

/// Bundle `entry` and its transitive dependencies into a single self-contained JS string.
pub fn bundle_to_string(entry: &Path, minify: bool) -> Result<String, String> {
    if !entry.is_file() {
        return Err(format!("Entry file not found: '{}'", entry.display()));
    }
    let canonical_entry = canonical_or_normalized(entry);

    let mut path_to_id: HashMap<PathBuf, usize> = HashMap::new();
    let mut queue: VecDeque<PathBuf> = VecDeque::new();
    let mut visited: HashSet<usize> = HashSet::new();
    let mut modules: Vec<BundledModule> = Vec::new();

    path_to_id.insert(canonical_entry.clone(), 0);
    queue.push_back(canonical_entry);

    while let Some(mod_path) = queue.pop_front() {
        let id = path_to_id[&mod_path];
        if !visited.insert(id) {
            continue;
        }
        let bundled = process_module(&mod_path, id, &mut path_to_id, &mut queue)?;
        modules.push(bundled);
    }

    modules.sort_by_key(|m| m.id);

    let mut out = String::new();
    out.push_str("(function() {\n");
    out.push_str("  \"use strict\";\n");
    out.push_str("  var __kod_modules = {\n");

    for m in &modules {
        let fn_prefix = if m.is_async {
            "async function(module, exports, require) {\n"
        } else {
            "function(module, exports, require) {\n"
        };
        out.push_str(&format!("    {}: {}", m.id, fn_prefix));
        for line in m.code.lines() {
            out.push_str("      ");
            out.push_str(line);
            out.push('\n');
        }
        out.push_str("    },\n");
    }

    out.push_str("  };\n");
    out.push_str("  var __kod_cache = Object.create(null);\n");
    out.push_str("  function __kod_require(id) {\n");
    out.push_str("    if (__kod_cache[id]) return __kod_cache[id].exports;\n");
    out.push_str("    var factory = __kod_modules[id];\n");
    out.push_str("    if (!factory) throw new Error(\"Cannot find bundled module \" + id);\n");
    out.push_str("    var module = { exports: {}, id: id, loaded: false };\n");
    out.push_str("    __kod_cache[id] = module;\n");
    out.push_str(
        "    var hostRequire = typeof require === \"function\" ? require : function(name) { throw new Error(\"Cannot require external module: \" + name); };\n",
    );
    out.push_str("    var res = factory(module, module.exports, hostRequire);\n");
    out.push_str("    module.loaded = true;\n");
    out.push_str("    if (res && typeof res.then === \"function\") return res;\n");
    out.push_str("    return module.exports;\n");
    out.push_str("  }\n");
    out.push_str("  return __kod_require(0);\n");
    out.push_str("})();\n");

    if minify {
        minify_js(&out)
    } else {
        Ok(out)
    }
}

/// Resolve output path from `BundleOptions` and write the bundle if an output
/// path or directory is configured; otherwise returns `(code, None)`.
pub fn build(options: &BundleOptions) -> Result<(String, Option<PathBuf>), String> {
    let code = bundle_to_string(&options.entry, options.minify)?;

    let out_path = if let Some(ref outfile) = options.outfile {
        Some(outfile.clone())
    } else if let Some(ref outdir) = options.outdir {
        let stem = options
            .entry
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("bundle");
        Some(outdir.join(format!("{}.js", stem)))
    } else {
        None
    };

    if let Some(ref path) = out_path {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create output directory: {}", e))?;
            }
        }
        fs::write(path, &code)
            .map_err(|e| format!("Failed to write bundle '{}': {}", path.display(), e))?;
    }

    Ok((code, out_path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kod_bundler_test_{}_{}",
            name,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn bundles_ts_and_json_and_builtins() {
        let dir = temp_dir("ts_json");
        fs::write(dir.join("data.json"), r#"{"greeting":"hello"}"#).unwrap();
        fs::write(
            dir.join("helper.ts"),
            "export const add = (a: number, b: number): number => a + b;\n",
        )
        .unwrap();
        fs::write(
            dir.join("entry.ts"),
            r#"
            import path from 'node:path';
            import data from './data.json';
            import { add } from './helper.ts';
            const out: string = path.join(data.greeting, String(add(2, 3)));
            export default out;
            "#,
        )
        .unwrap();

        let bundled = bundle_to_string(&dir.join("entry.ts"), false).unwrap();
        assert!(bundled.contains("__kod_modules"));
        assert!(bundled.contains("__kod_require(0)"));
        assert!(bundled.contains("require(\"node:path\")"));
        assert!(bundled.contains("\"greeting\": \"hello\"") || bundled.contains("\"greeting\":\"hello\""));
        assert!(!bundled.contains(": number"));

        let minified = bundle_to_string(&dir.join("entry.ts"), true).unwrap();
        assert!(minified.len() < bundled.len());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundles_cjs_require_and_node_modules() {
        let dir = temp_dir("cjs_nm");
        let nm = dir.join("node_modules").join("tiny-pkg");
        fs::create_dir_all(&nm).unwrap();
        fs::write(
            nm.join("package.json"),
            r#"{"name":"tiny-pkg","version":"1.0.0","main":"index.js"}"#,
        )
        .unwrap();
        fs::write(nm.join("index.js"), "module.exports = (x) => x * 2;\n").unwrap();
        fs::write(
            dir.join("index.js"),
            "const dbl = require('tiny-pkg');\nmodule.exports = dbl(21);\n",
        )
        .unwrap();

        let bundled = bundle_to_string(&dir.join("index.js"), false).unwrap();
        assert!(bundled.contains("x * 2"));
        assert!(bundled.contains("__kod_require(1)"));

        let _ = fs::remove_dir_all(&dir);
    }
}
