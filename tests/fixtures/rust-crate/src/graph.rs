use crate::parse::Token;

pub struct Graph {
    pub nodes: Vec<Token>,
}

impl Graph {
    pub fn new() -> Self {
        Graph { nodes: Vec::new() }
    }

    pub fn unused_api(&self) -> usize {
        self.nodes.len()
    }

    fn private_dead(&self) -> bool {
        self.nodes.is_empty()
    }
}

impl Default for Graph {
    fn default() -> Self {
        Self::new()
    }
}
