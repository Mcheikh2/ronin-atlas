//! Ronin Atlas core: indexing a repository with tree-sitter, resolving imports and calls into file and
//! symbol graphs, analysing them (cycles, dead-code candidates, complexity, git hotspots, change
//! impact) and storing everything in one SQLite file.
pub mod analysis;
pub mod discover;
pub mod extract;
pub mod git;
pub mod graph;
pub mod index;
pub mod lang;
pub mod link;
pub mod model;
pub mod query;
pub mod resolve;
pub mod store;
