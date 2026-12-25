pub mod graph;
pub mod parse;
mod util;

pub use graph::Graph;

/// Public API of the crate: exempt from dead-code candidates even though nothing here calls it.
pub fn run(input: &str) -> usize {
    parse::parse(input).len() + util::helper()
}
