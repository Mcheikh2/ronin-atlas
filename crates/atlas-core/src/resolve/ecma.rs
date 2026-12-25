//! ECMAScript module resolution (TypeScript, TSX, JavaScript).

use std::collections::HashMap;

use serde_json::Value;

use super::{Layout, Resolution, dirname, join, jsonc};

/// Extensions probed for an extensionless specifier, in TypeScript's order of preference.
const EXTENSIONS: &[&str] = &[".ts", ".tsx", ".d.ts", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts"];

/// Extensions of files imported for their content rather than their code.
const ASSET_EXTENSIONS: &[&str] = &[
    "css", "scss", "sass", "less", "styl", "svg", "png", "jpg", "jpeg", "gif", "webp", "avif", "ico", "bmp", "json",
    "json5", "wasm", "html", "md", "mdx", "txt", "woff", "woff2", "ttf", "otf", "eot", "mp3", "mp4", "webm", "wav",
    "ogg", "glsl", "vert", "frag", "yaml", "yml", "graphql", "gql", "csv", "xml", "toml", "worker",
];

/// The effective `paths`/`baseUrl` of one tsconfig or jsconfig.
#[derive(Debug, Clone, Default)]
pub(super) struct TsConfig {
    /// `verbatimModuleSyntax` (or the older `preserveValueImports` / `importsNotUsedAsValues`):
    /// imports are emitted as written, so unused or type-only-used imports stay.
    keeps_imports: bool,
    base_url: Option<String>,
    paths: Vec<(String, Vec<String>)>,
    paths_base: String,
}

#[derive(Debug, Default)]
pub(super) struct TsConfigs {
    by_dir: HashMap<String, TsConfig>,
}

/// `paths` patterns with their targets, and the folder they are relative to.
type PathMap = (Vec<(String, Vec<String>)>, String);

#[derive(Default)]
struct Effective {
    keeps_imports: Option<bool>,
    base_url: Option<String>,
    paths: Option<PathMap>,
}

fn load_effective(rel: &str, read: &dyn Fn(&str) -> Option<String>, depth: u32) -> Effective {
    let mut eff = Effective::default();
    if depth > 5 {
        return eff;
    }
    let Some(json) = read(rel).and_then(|s| jsonc::parse(&s)) else { return eff };
    let dir = dirname(rel);
    // A relative `extends` is loaded first; this file's own options override it.
    let extends: Vec<String> = match &json["extends"] {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    };
    for ext in extends.iter().filter(|e| e.starts_with('.')) {
        let target = if ext.ends_with(".json") { ext.clone() } else { format!("{ext}.json") };
        if let Some(p) = join(dir, &target) {
            let parent = load_effective(&p, read, depth + 1);
            if parent.base_url.is_some() {
                eff.base_url = parent.base_url;
            }
            if parent.paths.is_some() {
                eff.paths = parent.paths;
            }
            if parent.keeps_imports.is_some() {
                eff.keeps_imports = parent.keeps_imports;
            }
        }
    }
    let opts = &json["compilerOptions"];
    let keeps = [
        opts["verbatimModuleSyntax"].as_bool(),
        opts["preserveValueImports"].as_bool(),
        opts["importsNotUsedAsValues"].as_str().map(|v| v != "remove"),
    ];
    if keeps.iter().any(|k| k.is_some()) {
        eff.keeps_imports = Some(keeps.contains(&Some(true)));
    }
    if let Some(b) = opts["baseUrl"].as_str() {
        eff.base_url = join(dir, b);
    }
    if let Some(map) = opts["paths"].as_object() {
        let list = map
            .iter()
            .map(|(k, v)| {
                let targets = v.as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect());
                (k.clone(), targets.unwrap_or_default())
            })
            .collect();
        eff.paths = Some((list, dir.to_string()));
    }
    eff
}

impl TsConfigs {
    pub(super) fn load(configs: &[String], read: &dyn Fn(&str) -> Option<String>) -> TsConfigs {
        let mut by_dir = HashMap::new();
        // When a folder has both, tsconfig.json wins over jsconfig.json.
        let mut ordered: Vec<&String> =
            configs.iter().filter(|c| c.ends_with("jsconfig.json") || c.ends_with("tsconfig.json")).collect();
        ordered.sort_by_key(|c| c.ends_with("tsconfig.json"));
        for rel in ordered {
            let eff = load_effective(rel, read, 0);
            let (paths, paths_dir) = eff.paths.unwrap_or_default();
            let paths_base = eff.base_url.clone().unwrap_or(paths_dir);
            let keeps_imports = eff.keeps_imports.unwrap_or(false);
            by_dir.insert(
                dirname(rel).to_string(),
                TsConfig { keeps_imports, base_url: eff.base_url, paths, paths_base },
            );
        }
        TsConfigs { by_dir }
    }

    /// Does the config that governs `dir` emit imports exactly as written?
    pub(super) fn keeps_imports(&self, dir: &str) -> bool {
        self.nearest(dir).is_some_and(|c| c.keeps_imports)
    }

    /// The closest config at or above `dir`.
    fn nearest(&self, mut dir: &str) -> Option<&TsConfig> {
        loop {
            if let Some(c) = self.by_dir.get(dir) {
                return Some(c);
            }
            if dir.is_empty() {
                return None;
            }
            dir = dirname(dir);
        }
    }
}

/// Workspace packages, by `package.json` name.
#[derive(Debug, Default)]
pub(super) struct Packages {
    by_name: HashMap<String, (String, Vec<String>)>,
}

impl Packages {
    pub(super) fn load(configs: &[String], read: &dyn Fn(&str) -> Option<String>) -> Packages {
        let mut by_name = HashMap::new();
        for rel in configs.iter().filter(|c| c.ends_with("package.json")) {
            let Some(json) = read(rel).and_then(|s| serde_json::from_str::<Value>(&s).ok()) else { continue };
            let Some(name) = json["name"].as_str() else { continue };
            let mut entries = Vec::new();
            for field in ["source", "types", "typings", "module", "main"] {
                if let Some(s) = json[field].as_str() {
                    entries.push(s.to_string());
                }
            }
            collect_exports(&json["exports"], &mut entries);
            by_name.insert(name.to_string(), (dirname(rel).to_string(), entries));
        }
        Packages { by_name }
    }
}

/// Pulls file paths out of the `"."` entry of an `exports` map (string, conditions or nested).
fn collect_exports(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Object(map) => {
            if let Some(dot) = map.get(".") {
                collect_exports(dot, out);
                return;
            }
            for key in ["source", "types", "import", "module", "default", "require", "node"] {
                if let Some(x) = map.get(key) {
                    collect_exports(x, out);
                }
            }
        }
        _ => {}
    }
}

/// Probes `base` as a module: exact file, `.js` written for a `.ts` source, extensions, index files.
fn find_module(layout: &Layout, base: &str) -> Option<u32> {
    if let Some(&id) = layout.by_path.get(base) {
        if layout.lang(id).is_ecmascript() {
            return Some(id);
        }
    }
    for (js, ts) in
        [(".js", [".ts", ".tsx"]), (".jsx", [".tsx", ".tsx"]), (".mjs", [".mts", ".mts"]), (".cjs", [".cts", ".cts"])]
    {
        if let Some(stem) = base.strip_suffix(js) {
            for t in ts {
                if let Some(&id) = layout.by_path.get(&format!("{stem}{t}")) {
                    return Some(id);
                }
            }
        }
    }
    for ext in EXTENSIONS {
        if let Some(&id) = layout.by_path.get(&format!("{base}{ext}")) {
            return Some(id);
        }
    }
    for ext in EXTENSIONS {
        let candidate = if base.is_empty() { format!("index{ext}") } else { format!("{base}/index{ext}") };
        if let Some(&id) = layout.by_path.get(&candidate) {
            return Some(id);
        }
    }
    None
}

/// Maps a published entry (`dist/index.js`) back to a source file when the build output is not indexed.
fn find_entry(layout: &Layout, dir: &str, entry: &str) -> Option<u32> {
    let path = join(dir, entry)?;
    if let Some(id) = find_module(layout, &path) {
        return Some(id);
    }
    let rel = entry.trim_start_matches("./");
    for out_dir in ["dist/", "lib/", "build/", "esm/", "cjs/", "es/", "out/"] {
        if let Some(rest) = rel.strip_prefix(out_dir) {
            let rest = rest
                .trim_end_matches(".d.ts")
                .trim_end_matches(".js")
                .trim_end_matches(".mjs")
                .trim_end_matches(".cjs");
            if let Some(src) = join(dir, &format!("src/{rest}")) {
                if let Some(id) = find_module(layout, &src) {
                    return Some(id);
                }
            }
        }
    }
    None
}

fn package_name(spec: &str) -> String {
    let mut parts = spec.split('/');
    let first = parts.next().unwrap_or(spec);
    if first.starts_with('@') {
        match parts.next() {
            Some(second) => format!("{first}/{second}"),
            None => first.to_string(),
        }
    } else {
        first.to_string()
    }
}

fn is_asset(spec: &str) -> bool {
    let last = spec.rsplit('/').next().unwrap_or(spec);
    last.rsplit_once('.').is_some_and(|(_, ext)| ASSET_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

fn match_pattern<'a>(pattern: &str, spec: &'a str) -> Option<&'a str> {
    match pattern.split_once('*') {
        None => (pattern == spec).then_some(""),
        Some((prefix, suffix)) => {
            if spec.len() >= prefix.len() + suffix.len() && spec.starts_with(prefix) && spec.ends_with(suffix) {
                Some(&spec[prefix.len()..spec.len() - suffix.len()])
            } else {
                None
            }
        }
    }
}

pub(super) fn resolve(layout: &Layout, from: u32, raw: &str) -> Resolution {
    let spec = raw.split(['?', '#']).next().unwrap_or(raw);
    if spec.is_empty() {
        return Resolution::Unresolved("empty specifier".into());
    }
    let from_dir = dirname(layout.path(from));

    if spec.starts_with("./") || spec.starts_with("../") || spec == "." || spec == ".." || spec.starts_with('/') {
        let Some(base) = (if spec.starts_with('/') { join("", spec) } else { join(from_dir, spec) }) else {
            return Resolution::Unresolved("path climbs above the repository root".into());
        };
        if let Some(id) = find_module(layout, &base) {
            return Resolution::Files(vec![id]);
        }
        if is_asset(spec) {
            return Resolution::Asset;
        }
        return Resolution::Unresolved(format!("no file for {base}"));
    }

    if spec.starts_with("node:") {
        return Resolution::External(spec.to_string());
    }

    if let Some(cfg) = layout.ts.nearest(from_dir) {
        // tsconfig `paths`: the pattern with the longest prefix wins.
        let mut best: Option<(&String, &Vec<String>, &str)> = None;
        for (pattern, targets) in &cfg.paths {
            if let Some(star) = match_pattern(pattern, spec) {
                let prefix_len = pattern.split('*').next().map(str::len).unwrap_or(0);
                if best.is_none_or(|(p, _, _)| p.split('*').next().map(str::len).unwrap_or(0) < prefix_len) {
                    best = Some((pattern, targets, star));
                }
            }
        }
        if let Some((_, targets, star)) = best {
            for t in targets {
                let substituted = t.replacen('*', star, 1);
                if let Some(path) = join(&cfg.paths_base, &substituted) {
                    if let Some(id) = find_module(layout, &path) {
                        return Resolution::Files(vec![id]);
                    }
                }
            }
        }
        if let Some(base_url) = &cfg.base_url {
            if let Some(path) = join(base_url, spec) {
                if let Some(id) = find_module(layout, &path) {
                    return Resolution::Files(vec![id]);
                }
            }
        }
    }

    // Workspace packages: the longest matching package name.
    let mut best: Option<(&String, &(String, Vec<String>))> = None;
    for (name, info) in &layout.packages.by_name {
        if (spec == name || spec.starts_with(&format!("{name}/"))) && best.is_none_or(|(b, _)| b.len() < name.len()) {
            best = Some((name, info));
        }
    }
    if let Some((name, (dir, entries))) = best {
        let sub = spec[name.len()..].trim_start_matches('/');
        if sub.is_empty() {
            for e in entries {
                if let Some(id) = find_entry(layout, dir, e) {
                    return Resolution::Files(vec![id]);
                }
            }
            for fallback in ["src/index", "index", "src/main", "main"] {
                if let Some(id) = join(dir, fallback).and_then(|p| find_module(layout, &p)) {
                    return Resolution::Files(vec![id]);
                }
            }
        } else {
            for prefix in ["", "src/"] {
                if let Some(id) = join(dir, &format!("{prefix}{sub}")).and_then(|p| find_module(layout, &p)) {
                    return Resolution::Files(vec![id]);
                }
            }
        }
        if is_asset(spec) {
            return Resolution::Asset;
        }
        return Resolution::Unresolved(format!("workspace package {name} has no indexed file for {spec}"));
    }

    if is_asset(spec) {
        return Resolution::Asset;
    }
    Resolution::External(package_name(spec))
}

#[cfg(test)]
mod tests {
    use super::{match_pattern, package_name};

    #[test]
    fn patterns_and_package_names() {
        assert_eq!(match_pattern("@/*", "@/lib/x"), Some("lib/x"));
        assert_eq!(match_pattern("@app/*/index", "@app/core/index"), Some("core"));
        assert_eq!(match_pattern("exact", "exact"), Some(""));
        assert_eq!(match_pattern("@/*", "react"), None);
        assert_eq!(package_name("@scope/pkg/deep/x"), "@scope/pkg");
        assert_eq!(package_name("lodash/fp"), "lodash");
    }
}
