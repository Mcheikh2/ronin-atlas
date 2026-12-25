//! Print the tree-sitter syntax tree of a file, with field names, to see what the extractors walk.
//!
//! ```text
//! cargo run -p atlas-core --example dump_tree -- path/to/file.ts
//! ```
fn main() {
    let path = std::env::args().nth(1).expect("usage: dump_tree <file>");
    let src = std::fs::read_to_string(&path).expect("read file");
    let lang = atlas_core::lang::Lang::from_path(&path).expect("unsupported extension");
    let mut parser = tree_sitter::Parser::new();
    parser.set_language(&lang.grammar()).expect("grammar");
    let tree = parser.parse(&src, None).expect("parse");
    let mut cursor = tree.walk();
    let mut depth = 0usize;
    loop {
        let node = cursor.node();
        if node.is_named() {
            let field = cursor.field_name().map(|f| format!("{f}: ")).unwrap_or_default();
            let text = if node.child_count() == 0 {
                format!(" {:?}", &src[node.byte_range()])
            } else {
                String::new()
            };
            println!("{}{}{} [{}]{}", "  ".repeat(depth), field, node.kind(), node.start_position().row + 1, text);
        }
        if cursor.goto_first_child() {
            depth += 1;
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
            depth -= 1;
        }
    }
}
