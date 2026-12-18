use std::collections::BTreeMap;

pub struct Graph {
    pub edges: Vec<Vec<usize>>,
}

impl Graph {
    pub fn new() -> Graph {
        Graph { edges: vec![] }
    }

    pub fn connect(&mut self, a: usize, b: usize) {
        self.edges[a].push(b);
    }
}

pub fn count(m: &BTreeMap<String, i64>) -> usize {
    m.len()
}
