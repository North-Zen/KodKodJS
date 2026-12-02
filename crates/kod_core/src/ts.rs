//! Native TypeScript & JSX transpiler powered by `oxc`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use oxc_allocator::Allocator;
use oxc_codegen::{Codegen, CodegenOptions};
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use oxc_transformer::{
    DecoratorOptions, HelperLoaderMode, HelperLoaderOptions, JsxOptions, JsxRuntime,
    TransformOptions, Transformer,
};

/// Returns `true` if `path` has a TypeScript or TSX file extension
/// (`.ts`, `.tsx`, `.mts`, `.cts`).
pub fn is_typescript_file(path: &str) -> bool {
    let clean = path.split(['?', '#']).next().unwrap_or(path);
    matches!(
        Path::new(clean)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("ts" | "tsx" | "mts" | "cts")
    )
}

/// Transpile TypeScript / TSX source code into plain JavaScript and generate
/// a V3 source map JSON string when available.
pub fn transpile_ts_with_map(
    source: &str,
    filename: &str,
) -> Result<(String, Option<String>), String> {
    let allocator = Allocator::default();
    let path = Path::new(filename);
    let source_type = SourceType::from_path(path).unwrap_or_else(|_| SourceType::ts());

    let parsed = Parser::new(&allocator, source, source_type).parse();
    if !parsed.diagnostics.is_empty() {
        let msgs: Vec<String> = parsed.diagnostics.iter().map(|d| d.to_string()).collect();
        return Err(format!(
            "TypeScript parse error in '{}': {}",
            filename,
            msgs.join("; ")
        ));
    }

    let mut program = parsed.program;

    let sem_ret = SemanticBuilder::new()
        .with_excess_capacity(2.0)
        .with_enum_eval(true)
        .build(&program);
    let scoping = sem_ret.semantic.into_scoping();

    let transform_options = TransformOptions {
        jsx: JsxOptions {
            runtime: JsxRuntime::Classic,
            ..JsxOptions::enable()
        },
        // `experimentalDecorators` + `emitDecoratorMetadata` semantics, as used by
        // decorator-based frameworks. Without this `@decorator` is a syntax error.
        decorator: DecoratorOptions {
            legacy: true,
            emit_decorator_metadata: true,
            ..DecoratorOptions::default()
        },
        // Helpers are read from the global `babelHelpers` object, defined in `js/prelude.js`
        // (there is no `@oxc-project/runtime` package, and inline helpers are not implemented).
        helper_loader: HelperLoaderOptions {
            mode: HelperLoaderMode::External,
            ..HelperLoaderOptions::default()
        },
        ..Default::default()
    };

    let tr_ret = Transformer::new(&allocator, path, &transform_options)
        .build_with_scoping(scoping, &mut program);
    if !tr_ret.diagnostics.is_empty() {
        let msgs: Vec<String> = tr_ret.diagnostics.iter().map(|d| d.to_string()).collect();
        return Err(format!(
            "TypeScript transform error in '{}': {}",
            filename,
            msgs.join("; ")
        ));
    }

    let codegen_opts = CodegenOptions {
        source_map_path: Some(PathBuf::from(filename)),
        ..CodegenOptions::default()
    };
    let printed = Codegen::new().with_options(codegen_opts).build(&program);
    let map_json = printed.map.map(|m| m.to_json_string());
    Ok((printed.code, map_json))
}

/// Transpile TypeScript / TSX source code into plain JavaScript.
///
/// Strips TypeScript types, interfaces, enums, namespaces, and parameter
/// properties, and compiles JSX using the classic `React.createElement` runtime.
pub fn transpile_ts(source: &str, filename: &str) -> Result<String, String> {
    transpile_ts_with_map(source, filename).map(|(code, _)| code)
}

#[derive(Debug, Clone, Copy)]
struct MappingSegment {
    gen_col: u32,
    orig_line: u32,
    orig_col: u32,
}

#[derive(Debug, Clone)]
struct SourceMapData {
    /// Indexed by 0-based generated line number.
    lines: Vec<Vec<MappingSegment>>,
}

static SOURCE_MAPS: OnceLock<RwLock<HashMap<String, SourceMapData>>> = OnceLock::new();

fn source_map_store() -> &'static RwLock<HashMap<String, SourceMapData>> {
    SOURCE_MAPS.get_or_init(|| RwLock::new(HashMap::new()))
}

fn decode_vlq_char(b: u8) -> Option<i32> {
    match b {
        b'A'..=b'Z' => Some((b - b'A') as i32),
        b'a'..=b'z' => Some((b - b'a' + 26) as i32),
        b'0'..=b'9' => Some((b - b'0' + 52) as i32),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_vlq(bytes: &[u8], idx: &mut usize) -> Option<i32> {
    let mut result: i32 = 0;
    let mut shift: u32 = 0;
    loop {
        let b = *bytes.get(*idx)?;
        *idx += 1;
        let digit = decode_vlq_char(b)?;
        let continuation = (digit & 32) != 0;
        result |= (digit & 31) << shift;
        shift += 5;
        if !continuation {
            break;
        }
        if shift > 30 {
            return None;
        }
    }
    let is_neg = (result & 1) != 0;
    let val = result >> 1;
    Some(if is_neg { -val } else { val })
}

fn parse_mappings(mappings: &str) -> SourceMapData {
    let mut lines: Vec<Vec<MappingSegment>> = Vec::new();
    let mut current_line: Vec<MappingSegment> = Vec::new();

    let mut gen_col: i32 = 0;
    let mut _source_idx: i32 = 0;
    let mut orig_line: i32 = 0;
    let mut orig_col: i32 = 0;
    let mut _name_idx: i32 = 0;

    let bytes = mappings.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        match bytes[i] {
            b';' => {
                lines.push(std::mem::take(&mut current_line));
                gen_col = 0;
                i += 1;
            }
            b',' => {
                i += 1;
            }
            _ => {
                let Some(d_col) = decode_vlq(bytes, &mut i) else {
                    break;
                };
                gen_col += d_col;

                if i < bytes.len() && bytes[i] != b',' && bytes[i] != b';' {
                    let Some(d_src) = decode_vlq(bytes, &mut i) else {
                        break;
                    };
                    let Some(d_orig_line) = decode_vlq(bytes, &mut i) else {
                        break;
                    };
                    let Some(d_orig_col) = decode_vlq(bytes, &mut i) else {
                        break;
                    };
                    _source_idx += d_src;
                    orig_line += d_orig_line;
                    orig_col += d_orig_col;

                    if i < bytes.len() && bytes[i] != b',' && bytes[i] != b';' {
                        if let Some(d_name) = decode_vlq(bytes, &mut i) {
                            _name_idx += d_name;
                        }
                    }

                    if gen_col >= 0 && orig_line >= 0 && orig_col >= 0 {
                        current_line.push(MappingSegment {
                            gen_col: gen_col as u32,
                            orig_line: orig_line as u32,
                            orig_col: orig_col as u32,
                        });
                    }
                }
            }
        }
    }
    lines.push(current_line);

    SourceMapData { lines }
}

fn parse_source_map_json(map_json: &str) -> Option<SourceMapData> {
    let val: serde_json::Value = serde_json::from_str(map_json).ok()?;
    let mappings = val.get("mappings")?.as_str()?;
    Some(parse_mappings(mappings))
}

/// Register a V3 source map JSON string for `filename` so runtime stack frames
/// can be mapped back to original TypeScript line and column numbers.
pub fn register_source_map(filename: &str, map_json: &str) {
    let Some(data) = parse_source_map_json(map_json) else {
        return;
    };
    let Ok(mut store) = source_map_store().write() else {
        return;
    };

    let clean = filename.strip_prefix("file://").unwrap_or(filename);
    store.insert(filename.to_string(), data.clone());
    if clean != filename {
        store.insert(clean.to_string(), data.clone());
    } else {
        store.insert(format!("file://{}", clean), data.clone());
    }
    if let Ok(canon) = std::fs::canonicalize(clean) {
        let canon_str = canon.to_string_lossy().into_owned();
        store.insert(format!("file://{}", canon_str), data.clone());
        store.insert(canon_str, data);
    }
}

/// Resolve a 1-based generated `(gen_line, gen_col)` in `filename` back to
/// 1-based original TypeScript `(orig_line, orig_col)`.
pub fn resolve_ts_location(filename: &str, gen_line: u32, gen_col: u32) -> Option<(u32, u32)> {
    let line_idx = gen_line.checked_sub(1)? as usize;
    let col_0 = gen_col.saturating_sub(1);

    let store = source_map_store().read().ok()?;
    let data = store
        .get(filename)
        .or_else(|| filename.strip_prefix("file://").and_then(|s| store.get(s)))?;

    let segments = data.lines.get(line_idx)?;
    if segments.is_empty() {
        return None;
    }

    let pos = segments.partition_point(|seg| seg.gen_col <= col_0);
    let seg = if pos > 0 {
        &segments[pos - 1]
    } else {
        &segments[0]
    };
    Some((seg.orig_line + 1, seg.orig_col + 1))
}

/// Returns `true` if the given JavaScript source contains top-level ESM
/// `import` or `export` declarations.
pub fn has_esm_syntax(js_source: &str) -> bool {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, js_source, SourceType::mjs()).parse();
    parsed.module_record.has_module_syntax
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_typescript_extensions() {
        assert!(is_typescript_file("app.ts"));
        assert!(is_typescript_file("/path/to/component.tsx?v=1"));
        assert!(is_typescript_file("mod.mts#hash"));
        assert!(is_typescript_file("mod.cts"));
        assert!(!is_typescript_file("app.js"));
        assert!(!is_typescript_file("app.mjs"));
    }

    #[test]
    fn transpiles_typescript_interfaces_and_types() {
        let src = r#"
            interface User { id: number; name: string; }
            const u: User = { id: 1, name: "Kod" };
            const greet = (user: User): string => `Hello ${user.name}`;
            greet(u);
        "#;
        let js = transpile_ts(src, "test.ts").expect("should transpile TS");
        assert!(!js.contains("interface User"));
        assert!(js.contains("const u ="));
        assert!(js.contains("greet(u)"));
    }

    #[test]
    fn transpiles_tsx_classic_jsx() {
        let src = r#"const el = <div className="hi">Hello</div>;"#;
        let js = transpile_ts(src, "comp.tsx").expect("should transpile TSX");
        assert!(js.contains("React.createElement"));
    }

    #[test]
    fn detects_esm_syntax() {
        assert!(has_esm_syntax("import x from 'y';"));
        assert!(has_esm_syntax("export const a = 1;"));
        assert!(!has_esm_syntax(
            "const a = require('y'); module.exports = a;"
        ));
    }

    #[test]
    fn generates_source_map_and_resolves_original_ts_lines() {
        let src = [
            "interface User {",        // line 1
            "  id: number;",           // line 2
            "  name: string;",         // line 3
            "}",                       // line 4
            "type Role = 'admin';",    // line 5
            "function boom(): void {", // line 6
            "  throw new Error('x');", // line 7
            "}",                       // line 8
            "boom();",                 // line 9
        ]
        .join("\n");

        let filename = "/virtual/sourcemap_unit_test.ts";
        let (js, map_opt) = transpile_ts_with_map(&src, filename).expect("should transpile");
        let map_json = map_opt.expect("should produce source map JSON");
        assert!(map_json.contains("\"mappings\""));

        register_source_map(filename, &map_json);

        // Find the line in generated JS containing `throw new Error`
        let gen_line = js
            .lines()
            .enumerate()
            .find_map(|(idx, line)| {
                line.find("throw")
                    .map(|col| (idx as u32 + 1, col as u32 + 1))
            })
            .expect("generated JS should contain throw");

        // In stripped JS, `throw` is near line 2 (much earlier than line 7).
        assert!(
            gen_line.0 < 7,
            "expected stripped JS line < 7, got {}",
            gen_line.0
        );

        let (orig_line, _orig_col) =
            resolve_ts_location(filename, gen_line.0, gen_line.1).expect("should resolve location");
        assert_eq!(orig_line, 7, "should map back to original TS line 7");
    }
}
