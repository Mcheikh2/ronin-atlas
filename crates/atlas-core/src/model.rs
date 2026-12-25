//! Facts extracted from one source file. These are syntactic: what the file declares, imports and calls.
//! Everything that needs other files (resolution, graphs, analyses) is built from these later.

use serde::{Deserialize, Serialize};

use crate::lang::Lang;

/// What kind of declaration a [`Symbol`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    Function,
    Method,
    Class,
    Struct,
    Enum,
    Interface,
    Trait,
    TypeAlias,
    Module,
    Macro,
    Variable,
}

impl SymbolKind {
    pub const ALL: [SymbolKind; 11] = [
        SymbolKind::Function,
        SymbolKind::Method,
        SymbolKind::Class,
        SymbolKind::Struct,
        SymbolKind::Enum,
        SymbolKind::Interface,
        SymbolKind::Trait,
        SymbolKind::TypeAlias,
        SymbolKind::Module,
        SymbolKind::Macro,
        SymbolKind::Variable,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SymbolKind::Function => "function",
            SymbolKind::Method => "method",
            SymbolKind::Class => "class",
            SymbolKind::Struct => "struct",
            SymbolKind::Enum => "enum",
            SymbolKind::Interface => "interface",
            SymbolKind::Trait => "trait",
            SymbolKind::TypeAlias => "type_alias",
            SymbolKind::Module => "module",
            SymbolKind::Macro => "macro",
            SymbolKind::Variable => "variable",
        }
    }

    pub fn parse(s: &str) -> Option<SymbolKind> {
        SymbolKind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Functions and methods carry a body whose branches are counted.
    pub fn is_callable(self) -> bool {
        matches!(self, SymbolKind::Function | SymbolKind::Method)
    }

    /// Types that methods can hang off (`Foo::new`, `Foo.create`).
    pub fn is_type(self) -> bool {
        matches!(
            self,
            SymbolKind::Class | SymbolKind::Struct | SymbolKind::Enum | SymbolKind::Interface | SymbolKind::Trait
        )
    }
}

/// Bit flags on a [`Symbol`].
pub mod flags {
    /// A test function (`#[test]`, `test_*`, `TestXxx`, anything in a test file).
    pub const TEST: u32 = 1;
    /// Carries a decorator or a non-trivial attribute, so a framework may call it.
    pub const DECORATED: u32 = 2;
    /// A method of `impl Trait for Type`: called through the trait.
    pub const TRAIT_IMPL: u32 = 4;
    /// An entry point by convention (`main`, `init`, constructors, dunder methods).
    pub const ENTRY: u32 = 8;
    /// The default export of an ECMAScript module.
    pub const DEFAULT_EXPORT: u32 = 16;
    /// Declared for the compiler: inside `declare global` or `declare module`, where it merges with
    /// a declaration elsewhere (or in a `.d.ts` file).
    pub const AMBIENT: u32 = 32;
    /// A method of an object literal: whoever receives the object calls it by property name.
    pub const OBJECT_MEMBER: u32 = 64;
}

/// A declaration found in a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    /// Class, impl type, trait or receiver type the symbol belongs to.
    pub container: Option<String>,
    /// Index of the enclosing symbol in [`FileFacts::symbols`].
    pub parent: Option<u32>,
    /// Visible outside its file or module (`export`, `pub`, capitalised Go name, no leading `_`).
    pub exported: bool,
    pub start_line: u32,
    pub end_line: u32,
    /// Cyclomatic complexity: 1 + decision points, for functions and methods; 0 for other kinds.
    pub complexity: u32,
    /// Deepest nesting of control structures inside the body.
    pub max_nesting: u32,
    pub flags: u32,
}

impl Symbol {
    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    pub fn lines(&self) -> u32 {
        self.end_line.saturating_sub(self.start_line) + 1
    }
}

/// The syntactic form of an import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportKind {
    /// `import ... from "x"` and `export ... from "x"`.
    Static,
    /// `import("x")`.
    Dynamic,
    /// `require("x")`.
    Require,
    /// `import a.b.c`.
    Python,
    /// `from a.b import c`.
    PythonFrom,
    /// `use a::b::c;`
    RustUse,
    /// `mod a;`
    RustMod,
    /// A `crate::`, `super::` or `self::` path written inline in code.
    RustPath,
    /// `import "path"` in Go.
    Go,
}

impl ImportKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ImportKind::Static => "static",
            ImportKind::Dynamic => "dynamic",
            ImportKind::Require => "require",
            ImportKind::Python => "python",
            ImportKind::PythonFrom => "python_from",
            ImportKind::RustUse => "rust_use",
            ImportKind::RustMod => "rust_mod",
            ImportKind::RustPath => "rust_path",
            ImportKind::Go => "go",
        }
    }
}

/// One imported name: `imported` in the target module, bound as `local` here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub imported: String,
    pub local: String,
}

/// An import statement (or one leaf of a Rust use tree).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Import {
    /// The module as written: `./x`, `react`, `a.b`, `crate::a::b`, `example.com/m/pkg`.
    pub spec: String,
    pub kind: ImportKind,
    pub line: u32,
    /// `import type` / `export type`: erased at runtime.
    pub type_only: bool,
    /// Re-exports the names (`export ... from`, `pub use`).
    pub reexport: bool,
    /// Python relative level (number of leading dots).
    pub level: u32,
    pub bindings: Vec<Binding>,
    /// Local name bound to the whole module (`* as ns`, `import a.b`, a Go package alias).
    pub namespace: Option<String>,
    /// `export *`, `from x import *`, `use x::*`, Go dot import.
    pub wildcard: bool,
    /// Rust: inline modules (`mod a { mod b; }`) enclosing a `mod` declaration.
    pub scope: Vec<String>,
    /// TypeScript: no binding of this import is used as a value, so the compiler drops it from the
    /// output (unless `verbatimModuleSyntax` keeps it). Set only for plain `import` statements.
    #[serde(default)]
    pub elided: bool,
    /// Python: inside a function, so it runs when the function is first called rather than when the
    /// module loads. This is the usual way to break an import cycle: the import still counts for
    /// change impact, but not for runtime cycles.
    #[serde(default)]
    pub deferred: bool,
}

impl Import {
    pub fn new(spec: impl Into<String>, kind: ImportKind, line: u32) -> Import {
        Import {
            spec: spec.into(),
            kind,
            line,
            type_only: false,
            reexport: false,
            level: 0,
            bindings: Vec::new(),
            elided: false,
            deferred: false,
            namespace: None,
            wildcard: false,
            scope: Vec::new(),
        }
    }
}

/// How a call site refers to its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallKind {
    Call,
    New,
    Jsx,
    Macro,
    TypeRef,
}

/// A call site (or constructor, JSX element, macro, qualified type use).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub name: String,
    /// What precedes the name: `this`, `self`, `ns`, `Foo`, `crate::store`, a Go package.
    pub qualifier: Option<String>,
    /// Index of the enclosing symbol, `None` at module level.
    pub caller: Option<u32>,
    pub line: u32,
    pub kind: CallKind,
}

/// `export { local as exported }` without a source, or a Python `__all__` entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportAlias {
    pub local: String,
    pub exported: String,
}

/// Everything extracted from one file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileFacts {
    pub lang: Lang,
    pub lines: u32,
    /// Lines holding at least one token that is not a comment.
    pub code_lines: u32,
    /// Sum of the complexity of every function plus module-level decision points.
    pub complexity: u32,
    pub max_nesting: u32,
    /// Syntax errors tree-sitter recovered from.
    pub parse_errors: u32,
    /// Go package name.
    pub package: Option<String>,
    pub symbols: Vec<Symbol>,
    pub imports: Vec<Import>,
    pub calls: Vec<Call>,
    /// Identifiers used outside their own declaration, deduplicated per enclosing symbol.
    pub refs: Vec<(Option<u32>, String)>,
    pub exports: Vec<ExportAlias>,
    /// Python module defines `__all__`: only those names are public.
    pub has_all: bool,
}

impl FileFacts {
    pub fn empty(lang: Lang) -> FileFacts {
        FileFacts {
            lang,
            lines: 0,
            code_lines: 0,
            complexity: 0,
            max_nesting: 0,
            parse_errors: 0,
            package: None,
            symbols: Vec::new(),
            imports: Vec::new(),
            calls: Vec::new(),
            refs: Vec::new(),
            exports: Vec::new(),
            has_all: false,
        }
    }

    /// Number of functions and methods.
    pub fn callables(&self) -> usize {
        self.symbols.iter().filter(|s| s.kind.is_callable()).count()
    }
}
