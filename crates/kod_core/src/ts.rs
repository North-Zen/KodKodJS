//! Native TypeScript & JSX transpiler powered by `oxc`.

use std::path::Path;

use oxc_allocator::Allocator;
use oxc_codegen::Codegen;
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use oxc_transformer::{JsxOptions, JsxRuntime, TransformOptions, Transformer};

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

/// Transpile TypeScript / TSX source code into plain JavaScript.
///
/// Strips TypeScript types, interfaces, enums, namespaces, and parameter
/// properties, and compiles JSX using the classic `React.createElement` runtime.
pub fn transpile_ts(source: &str, filename: &str) -> Result<String, String> {
    let allocator = Allocator::default();
    let path = Path::new(filename);
    let source_type = SourceType::from_path(path).unwrap_or_else(|_| SourceType::ts());

    let parsed = Parser::new(&allocator, source, source_type).parse();
    if !parsed.diagnostics.is_empty() {
        let msgs: Vec<String> = parsed
            .diagnostics
            .iter()
            .map(|d| d.to_string())
            .collect();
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

    let mut transform_options = TransformOptions::default();
    transform_options.jsx = JsxOptions {
        runtime: JsxRuntime::Classic,
        ..JsxOptions::enable()
    };

    let tr_ret = Transformer::new(&allocator, path, &transform_options)
        .build_with_scoping(scoping, &mut program);
    if !tr_ret.diagnostics.is_empty() {
        let msgs: Vec<String> = tr_ret
            .diagnostics
            .iter()
            .map(|d| d.to_string())
            .collect();
        return Err(format!(
            "TypeScript transform error in '{}': {}",
            filename,
            msgs.join("; ")
        ));
    }

    let printed = Codegen::new().build(&program);
    Ok(printed.code)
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
        assert!(!has_esm_syntax("const a = require('y'); module.exports = a;"));
    }
}
