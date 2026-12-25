use crate::graph::Graph;

pub struct Token;

pub fn parse(input: &str) -> Vec<Token> {
    let _graph = Graph::new();
    if input.is_empty() {
        return Vec::new();
    }
    input.split(' ').map(|_| Token).collect()
}

fn never_called() -> u8 {
    7
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nothing() {
        assert!(parse("").is_empty());
    }
}
