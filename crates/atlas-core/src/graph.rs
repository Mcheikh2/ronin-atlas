//! Directed graphs over dense node ids, with the algorithms Atlas needs: Tarjan's strongly connected
//! components (cycles), a shortest representative cycle per component, and breadth-first closures
//! (change impact). Every algorithm is iterative so large graphs cannot overflow the stack.

use std::collections::VecDeque;

/// A directed graph whose nodes are `0..len`.
#[derive(Debug, Clone, Default)]
pub struct DiGraph {
    adj: Vec<Vec<u32>>,
}

/// Strongly connected components: `comp[v]` is the component of node `v`; `members[c]` lists the
/// nodes of component `c`, sorted. Components come out in reverse topological order.
#[derive(Debug, Clone)]
pub struct Sccs {
    pub comp: Vec<u32>,
    pub members: Vec<Vec<u32>>,
}

impl Sccs {
    /// Components with more than one node: the dependency cycles.
    pub fn cycles(&self) -> impl Iterator<Item = (u32, &Vec<u32>)> {
        self.members.iter().enumerate().filter(|(_, m)| m.len() > 1).map(|(i, m)| (i as u32, m))
    }

    pub fn size_of(&self, node: u32) -> usize {
        self.members[self.comp[node as usize] as usize].len()
    }
}

impl DiGraph {
    pub fn new(len: usize) -> DiGraph {
        DiGraph { adj: vec![Vec::new(); len] }
    }

    pub fn len(&self) -> usize {
        self.adj.len()
    }

    pub fn is_empty(&self) -> bool {
        self.adj.is_empty()
    }

    /// Adds `a → b`. Self-loops are ignored; duplicates are removed by [`DiGraph::finish`].
    pub fn add_edge(&mut self, a: u32, b: u32) {
        if a != b {
            self.adj[a as usize].push(b);
        }
    }

    /// Sorts and deduplicates adjacency lists. Call once after adding edges.
    pub fn finish(&mut self) {
        for list in &mut self.adj {
            list.sort_unstable();
            list.dedup();
        }
    }

    pub fn successors(&self, v: u32) -> &[u32] {
        &self.adj[v as usize]
    }

    pub fn edge_count(&self) -> usize {
        self.adj.iter().map(Vec::len).sum()
    }

    /// The same graph with every edge reversed.
    pub fn reversed(&self) -> DiGraph {
        let mut r = DiGraph::new(self.len());
        for (a, list) in self.adj.iter().enumerate() {
            for &b in list {
                r.adj[b as usize].push(a as u32);
            }
        }
        r.finish();
        r
    }

    /// Tarjan's algorithm, iterative.
    pub fn tarjan_scc(&self) -> Sccs {
        const UNSEEN: u32 = u32::MAX;
        let n = self.len();
        let mut index = vec![UNSEEN; n];
        let mut low = vec![0u32; n];
        let mut on_stack = vec![false; n];
        let mut stack: Vec<u32> = Vec::new();
        let mut comp = vec![UNSEEN; n];
        let mut members: Vec<Vec<u32>> = Vec::new();
        let mut next = 0u32;
        // (node, position of the next successor to visit)
        let mut call: Vec<(u32, usize)> = Vec::new();

        for root in 0..n as u32 {
            if index[root as usize] != UNSEEN {
                continue;
            }
            index[root as usize] = next;
            low[root as usize] = next;
            next += 1;
            stack.push(root);
            on_stack[root as usize] = true;
            call.push((root, 0));

            while let Some(&(v, pos)) = call.last() {
                let succ = &self.adj[v as usize];
                if pos < succ.len() {
                    call.last_mut().expect("frame").1 += 1;
                    let w = succ[pos];
                    if index[w as usize] == UNSEEN {
                        index[w as usize] = next;
                        low[w as usize] = next;
                        next += 1;
                        stack.push(w);
                        on_stack[w as usize] = true;
                        call.push((w, 0));
                    } else if on_stack[w as usize] {
                        low[v as usize] = low[v as usize].min(index[w as usize]);
                    }
                    continue;
                }
                call.pop();
                if let Some(&(u, _)) = call.last() {
                    low[u as usize] = low[u as usize].min(low[v as usize]);
                }
                if low[v as usize] == index[v as usize] {
                    let id = members.len() as u32;
                    let mut c = Vec::new();
                    loop {
                        let w = stack.pop().expect("tarjan stack");
                        on_stack[w as usize] = false;
                        comp[w as usize] = id;
                        c.push(w);
                        if w == v {
                            break;
                        }
                    }
                    c.sort_unstable();
                    members.push(c);
                }
            }
        }
        Sccs { comp, members }
    }

    /// The shortest cycle through `start` that stays inside its component, as the node sequence
    /// `start, …, last` (the last node has an edge back to `start`).
    pub fn shortest_cycle(&self, start: u32, sccs: &Sccs) -> Option<Vec<u32>> {
        let c = sccs.comp[start as usize];
        let mut prev = vec![u32::MAX; self.len()];
        let mut queue = VecDeque::new();
        queue.push_back(start);
        prev[start as usize] = start;
        while let Some(v) = queue.pop_front() {
            for &w in self.successors(v) {
                if sccs.comp[w as usize] != c {
                    continue;
                }
                if w == start {
                    let mut path = vec![v];
                    let mut cur = v;
                    while cur != start {
                        cur = prev[cur as usize];
                        path.push(cur);
                    }
                    path.reverse();
                    return Some(path);
                }
                if prev[w as usize] == u32::MAX {
                    prev[w as usize] = v;
                    queue.push_back(w);
                }
            }
        }
        None
    }

    /// Breadth-first closure from `starts`: every reachable node with its distance (starts at 0).
    pub fn closure(&self, starts: &[u32], max_depth: Option<u32>) -> Vec<(u32, u32)> {
        let mut dist = vec![u32::MAX; self.len()];
        let mut queue = VecDeque::new();
        let mut out = Vec::new();
        for &s in starts {
            if dist[s as usize] == u32::MAX {
                dist[s as usize] = 0;
                queue.push_back(s);
                out.push((s, 0));
            }
        }
        while let Some(v) = queue.pop_front() {
            let d = dist[v as usize];
            if max_depth.is_some_and(|m| d >= m) {
                continue;
            }
            for &w in self.successors(v) {
                if dist[w as usize] == u32::MAX {
                    dist[w as usize] = d + 1;
                    queue.push_back(w);
                    out.push((w, d + 1));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::DiGraph;

    fn graph(n: usize, edges: &[(u32, u32)]) -> DiGraph {
        let mut g = DiGraph::new(n);
        for &(a, b) in edges {
            g.add_edge(a, b);
        }
        g.finish();
        g
    }

    #[test]
    fn finds_components() {
        // 0→1→2→0 is a cycle, 3→4→3 another, 5 alone, 2→3 links them.
        let g = graph(6, &[(0, 1), (1, 2), (2, 0), (2, 3), (3, 4), (4, 3), (4, 5)]);
        let s = g.tarjan_scc();
        let mut cycles: Vec<Vec<u32>> = s.cycles().map(|(_, m)| m.clone()).collect();
        cycles.sort();
        assert_eq!(cycles, vec![vec![0, 1, 2], vec![3, 4]]);
        assert_eq!(s.size_of(5), 1);
        // Reverse topological order: {5} closes before {3,4}, which closes before {0,1,2}.
        assert!(s.comp[5] < s.comp[3] && s.comp[3] < s.comp[0]);
    }

    #[test]
    fn acyclic_graph_has_no_cycles() {
        let g = graph(4, &[(0, 1), (1, 2), (0, 2), (2, 3)]);
        assert_eq!(g.tarjan_scc().cycles().count(), 0);
    }

    #[test]
    fn self_loops_are_ignored() {
        let g = graph(2, &[(0, 0), (0, 1)]);
        assert_eq!(g.edge_count(), 1);
        assert_eq!(g.tarjan_scc().cycles().count(), 0);
    }

    #[test]
    fn shortest_cycle_prefers_short_loop() {
        // Long loop 0→1→2→3→0 and short loop 0→4→0.
        let g = graph(5, &[(0, 1), (1, 2), (2, 3), (3, 0), (0, 4), (4, 0)]);
        let s = g.tarjan_scc();
        assert_eq!(g.shortest_cycle(0, &s), Some(vec![0, 4]));
        assert_eq!(g.shortest_cycle(2, &s), Some(vec![2, 3, 0, 1]));
    }

    #[test]
    fn closure_reports_distances() {
        let g = graph(5, &[(0, 1), (1, 2), (0, 2), (2, 3)]);
        let mut c = g.closure(&[0], None);
        c.sort();
        assert_eq!(c, vec![(0, 0), (1, 1), (2, 1), (3, 2)]);
        assert_eq!(g.closure(&[0], Some(1)).len(), 3);
        let r = g.reversed();
        let mut up = r.closure(&[3], None);
        up.sort();
        assert_eq!(up, vec![(0, 2), (1, 2), (2, 1), (3, 0)]);
    }

    #[test]
    fn deep_chain_does_not_overflow() {
        let n = 200_000u32;
        let mut g = DiGraph::new(n as usize);
        for i in 0..n - 1 {
            g.add_edge(i, i + 1);
        }
        g.add_edge(n - 1, 0);
        g.finish();
        let s = g.tarjan_scc();
        assert_eq!(s.cycles().count(), 1);
        assert_eq!(s.members[s.comp[0] as usize].len(), n as usize);
    }
}
