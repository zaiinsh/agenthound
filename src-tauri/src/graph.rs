//! Attack graph: nodes/edges, BFS shortest path, pre-built queries,
//! and weighted risk scoring.
//!
//! The graph is the lab fixture graph — no live collection, no network.
//! Pathfinding is BFS over directed edges (the direction an agent can
//! call / read / write). Deterministic: adjacency is sorted, so the same
//! fixtures always yield the same path.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

// ---------------------------------------------------------------------------
// Signal weights (research §2.2 step 3). An agent's 0–100 risk score is
// the sum of its applicable signal weights, capped at 100. The fixture
// signal sets were chosen so the computed scores match the v4 mockup:
// billing 92, admin 88, email 85, researcher 64, slackbot 61, copilot 59,
// summarizer 55, retriever 52, calendar 42, docs 38, notes 36, logs 35,
// support 33, cache 30, metrics 28.
// ---------------------------------------------------------------------------

pub const W_PROD_WRITE: u32 = 30;
pub const W_OVER_PERM: u32 = 22;
pub const W_EXPOSED: u32 = 20;
pub const W_SHARED_CRED: u32 = 12;
pub const W_EGRESS: u32 = 8;
pub const W_NO_APPROVAL: u32 = 5;
pub const W_SHADOW: u32 = 3;

/// Weight of one signal flag, 0 for an unknown flag (never panics on a
/// typo'd fixture — the score just ignores it).
pub fn signal_weight(signal: &str) -> u32 {
    match signal {
        "prod_write" => W_PROD_WRITE,
        "over_perm" => W_OVER_PERM,
        "exposed" => W_EXPOSED,
        "shared_cred" => W_SHARED_CRED,
        "egress" => W_EGRESS,
        "no_approval" => W_NO_APPROVAL,
        "shadow" => W_SHADOW,
        _ => 0,
    }
}

/// 0–100 risk score from the agent's signal flags.
pub fn score_signals(signals: &[String]) -> u32 {
    signals.iter().map(|s| signal_weight(s)).sum::<u32>().min(100)
}

pub fn risk_group(score: u32) -> &'static str {
    if score >= 80 {
        "Critical"
    } else if score >= 50 {
        "High"
    } else {
        "Medium"
    }
}

// ---------------------------------------------------------------------------
// Graph shapes (serialized to the frontend, camelCase).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphNode {
    pub id: String,
    pub label: String,
    pub sub: String,
    pub kind: String,
    pub x: u32,
    pub y: u32,
    pub critical: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    /// The permission / tool call that enables this hop (the evidence).
    pub via: String,
    pub critical: bool,
}

#[derive(Debug, Clone)]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    /// Directed adjacency, sorted for determinism.
    pub adjacency: BTreeMap<String, Vec<usize>>,
}

impl Graph {
    pub fn new(nodes: Vec<GraphNode>, edges: Vec<GraphEdge>) -> Self {
        let mut adjacency: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, e) in edges.iter().enumerate() {
            adjacency.entry(e.from.clone()).or_default().push(i);
        }
        for list in adjacency.values_mut() {
            list.sort_by_key(|&i| edges[i].to.clone());
        }
        Graph { nodes, edges, adjacency }
    }

    pub fn node(&self, id: &str) -> Option<&GraphNode> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

// ---------------------------------------------------------------------------
// BFS shortest path (multi-source, directed, isolated nodes excluded).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathHop {
    pub node_id: String,
    pub label: String,
    pub kind: String,
    /// The edge label that got us here (`None` for the entry node).
    pub via: Option<String>,
    /// Agent risk score, when the node is an agent.
    pub risk: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathResult {
    pub target_id: String,
    pub target_label: String,
    pub found: bool,
    pub hops: usize,
    /// Entry agent the path starts from.
    pub entry_id: Option<String>,
    pub entry_label: Option<String>,
    pub nodes: Vec<PathHop>,
    /// Edge pairs (from, to) for graph highlighting.
    pub edge_pairs: Vec<(String, String)>,
    /// Human-readable one-liner for the UI / report.
    pub summary: String,
}

/// BFS from every entry agent at once; returns the shortest directed path
/// to `target`, or `found: false` when no entry reaches it (e.g. every
/// entry agent is isolated — the path is closed). `isolated` nodes are
/// never traversed. `risk_of` maps agent ids to their risk scores.
pub fn shortest_path(
    graph: &Graph,
    entries: &[String],
    target: &str,
    isolated: &BTreeSet<String>,
    risk_of: &BTreeMap<String, u32>,
) -> PathResult {
    let target_node = graph.node(target);
    let target_label = target_node
        .map(|n| n.label.clone())
        .unwrap_or_else(|| target.to_string());

    // BFS: predecessor map (node -> (prev node, edge index)).
    let mut prev: BTreeMap<String, (String, usize)> = BTreeMap::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    for e in entries {
        if isolated.contains(e) || graph.node(e).is_none() {
            continue;
        }
        if !prev.contains_key(e) {
            prev.insert(e.clone(), (String::new(), usize::MAX));
            queue.push_back(e.clone());
        }
    }

    let mut found = false;
    while let Some(cur) = queue.pop_front() {
        if cur == target {
            found = true;
            break;
        }
        if let Some(edge_idxs) = graph.adjacency.get(&cur) {
            for &ei in edge_idxs {
                let edge = &graph.edges[ei];
                if isolated.contains(&edge.to) || prev.contains_key(&edge.to) {
                    continue;
                }
                prev.insert(edge.to.clone(), (cur.clone(), ei));
                queue.push_back(edge.to.clone());
            }
        }
    }

    if !found || !prev.contains_key(target) {
        return PathResult {
            target_id: target.to_string(),
            target_label,
            found: false,
            hops: 0,
            entry_id: None,
            entry_label: None,
            nodes: vec![],
            edge_pairs: vec![],
            summary: format!("No path from any entry agent to {target} — the path is closed (entry agents isolated or no route in the lab graph)."),
        };
    }

    // Reconstruct the path from target back to its entry.
    let mut chain: Vec<(String, Option<usize>)> = vec![];
    let mut cur = target.to_string();
    loop {
        let (p, ei) = prev.get(&cur).cloned().unwrap_or_default();
        chain.push((cur.clone(), if ei == usize::MAX { None } else { Some(ei) }));
        if p.is_empty() {
            break;
        }
        cur = p;
    }
    chain.reverse();

    let mut nodes: Vec<PathHop> = Vec::new();
    let mut edge_pairs: Vec<(String, String)> = Vec::new();
    for (i, (id, ei)) in chain.iter().enumerate() {
        let node = graph.node(id);
        let via = ei.map(|e| graph.edges[e].via.clone());
        if i > 0 {
            let prev_id = &chain[i - 1].0;
            edge_pairs.push((prev_id.clone(), id.clone()));
        }
        nodes.push(PathHop {
            node_id: id.clone(),
            label: node.map(|n| n.label.clone()).unwrap_or_else(|| id.clone()),
            kind: node.map(|n| n.kind.clone()).unwrap_or_else(|| "agent".to_string()),
            via,
            risk: risk_of.get(id).copied(),
        });
    }

    let entry_id = nodes.first().map(|n| n.node_id.clone());
    let entry_label = nodes.first().map(|n| n.label.clone());
    let hops = edge_pairs.len();
    let path_str = nodes.iter().map(|n| n.label.as_str()).collect::<Vec<_>>().join(" → ");
    PathResult {
        target_id: target.to_string(),
        target_label,
        found: true,
        hops,
        entry_id,
        entry_label,
        nodes,
        edge_pairs,
        summary: format!("Shortest path ({hops} hops): {path_str}"),
    }
}

// ---------------------------------------------------------------------------
// Pre-built queries (research §2.4 — the BloodHound-style query library).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryItem {
    pub id: String,
    pub label: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResult {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub count: usize,
    pub node_ids: Vec<String>,
    pub edge_pairs: Vec<(String, String)>,
    pub items: Vec<QueryItem>,
}

/// One agent in the inventory, as the query engine sees it. Kept small
/// and dependency-free so the queries are pure functions of the fixtures.
#[derive(Debug, Clone)]
pub struct AgentFacts {
    pub id: String,
    pub name: String,
    pub risk: u32,
    pub signals: Vec<String>,
    /// (resource, access, risk) permission rows.
    pub permissions: Vec<(String, String, String)>,
    pub mcp_servers: Vec<String>,
}

pub fn run_query(
    query_id: &str,
    graph: &Graph,
    agents: &[AgentFacts],
    entries: &[String],
    isolated: &BTreeSet<String>,
    risk_of: &BTreeMap<String, u32>,
) -> Result<QueryResult, String> {
    match query_id {
        "shortest-path" => {
            let path = shortest_path(graph, entries, "agent-billing", isolated, risk_of);
            let items = path
                .nodes
                .iter()
                .map(|n| QueryItem {
                    id: n.node_id.clone(),
                    label: n.label.clone(),
                    detail: n.via.clone().unwrap_or_else(|| "entry agent".to_string()),
                })
                .collect::<Vec<_>>();
            Ok(QueryResult {
                id: query_id.to_string(),
                title: "Shortest path to agent-billing (finance)".to_string(),
                summary: path.summary.clone(),
                count: path.nodes.len(),
                node_ids: path.nodes.iter().map(|n| n.node_id.clone()).collect(),
                edge_pairs: path.edge_pairs.clone(),
                items,
            })
        }
        "can-write-payment-api" => {
            let mut items: Vec<QueryItem> = agents
                .iter()
                .filter(|a| {
                    a.permissions
                        .iter()
                        .any(|(r, acc, _)| r == "payment_api" && acc == "WRITE")
                })
                .map(|a| QueryItem {
                    id: a.id.clone(),
                    label: a.name.clone(),
                    detail: format!("payment_api WRITE · risk {}/100", a.risk),
                })
                .collect();
            items.sort_by_key(|i| {
                std::cmp::Reverse(agents.iter().find(|a| a.id == i.id).map(|a| a.risk).unwrap_or(0))
            });
            // Highest risk first (deterministic).
            let node_ids = items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
            let edge_pairs = graph
                .edges
                .iter()
                .filter(|e| node_ids.contains(&e.from) && e.to == "payment-api")
                .map(|e| (e.from.clone(), e.to.clone()))
                .collect();
            Ok(QueryResult {
                id: query_id.to_string(),
                title: "All agents that can write to payment-api".to_string(),
                summary: format!("{} agent(s) hold payment_api WRITE in the lab inventory.", items.len()),
                count: items.len(),
                node_ids,
                edge_pairs,
                items,
            })
        }
        "shared-credential" => {
            let mut items: Vec<QueryItem> = agents
                .iter()
                .filter(|a| {
                    a.signals.iter().any(|s| s == "shared_cred")
                        || graph.edges.iter().any(|e| e.from == a.id && e.to == "token-vault")
                })
                .map(|a| QueryItem {
                    id: a.id.clone(),
                    label: a.name.clone(),
                    detail: "shares credential svc-agent-shared via token-vault".to_string(),
                })
                .collect();
            items.sort_by_key(|i| {
                std::cmp::Reverse(agents.iter().find(|a| a.id == i.id).map(|a| a.risk).unwrap_or(0))
            });
            let node_ids = items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
            let mut edge_pairs: Vec<(String, String)> = graph
                .edges
                .iter()
                .filter(|e| e.to == "token-vault" && node_ids.contains(&e.from))
                .map(|e| (e.from.clone(), e.to.clone()))
                .collect();
            edge_pairs.sort();
            Ok(QueryResult {
                id: query_id.to_string(),
                title: "All agents sharing a credential".to_string(),
                summary: format!("{} agent(s) share credential svc-agent-shared through token-vault — one leak reaches them all.", items.len()),
                count: items.len(),
                node_ids,
                edge_pairs,
                items,
            })
        }
        "external-egress" => {
            let mut items: Vec<QueryItem> = agents
                .iter()
                .filter(|a| a.signals.iter().any(|s| s == "egress"))
                .map(|a| QueryItem {
                    id: a.id.clone(),
                    label: a.name.clone(),
                    detail: format!("external egress · risk {}/100", a.risk),
                })
                .collect();
            items.sort_by_key(|i| {
                std::cmp::Reverse(agents.iter().find(|a| a.id == i.id).map(|a| a.risk).unwrap_or(0))
            });
            let node_ids = items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
            Ok(QueryResult {
                id: query_id.to_string(),
                title: "All agents with external egress".to_string(),
                summary: format!("{} agent(s) can reach the outside world — each one is an exfiltration hop.", items.len()),
                count: items.len(),
                node_ids,
                edge_pairs: vec![],
                items,
            })
        }
        "poisoned-mcp" => {
            let mut items: Vec<QueryItem> = agents
                .iter()
                .filter(|a| !a.mcp_servers.is_empty())
                .map(|a| QueryItem {
                    id: a.id.clone(),
                    label: a.name.clone(),
                    detail: format!("uses poisoned MCP server(s): {} (see MCPGhost)", a.mcp_servers.join(", ")),
                })
                .collect();
            items.sort_by_key(|i| {
                std::cmp::Reverse(agents.iter().find(|a| a.id == i.id).map(|a| a.risk).unwrap_or(0))
            });
            let node_ids = items.iter().map(|i| i.id.clone()).collect::<Vec<_>>();
            Ok(QueryResult {
                id: query_id.to_string(),
                title: "All paths through a poisoned MCP server".to_string(),
                summary: format!("{} agent(s) call a poisoned MCP server — cross-link to the MCPGhost finding (mcp-payments).", items.len()),
                count: items.len(),
                node_ids,
                edge_pairs: vec![],
                items,
            })
        }
        other => Err(format!("unknown pre-built query: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_graph() -> (Graph, BTreeMap<String, u32>) {
        let nodes = vec![
            GraphNode { id: "a".into(), label: "a".into(), sub: "".into(), kind: "agent".into(), x: 0, y: 0, critical: false },
            GraphNode { id: "b".into(), label: "b".into(), sub: "".into(), kind: "agent".into(), x: 0, y: 0, critical: false },
            GraphNode { id: "c".into(), label: "c".into(), sub: "".into(), kind: "target".into(), x: 0, y: 0, critical: true },
        ];
        let edges = vec![
            GraphEdge { from: "a".into(), to: "b".into(), via: "calls b".into(), critical: true },
            GraphEdge { from: "b".into(), to: "c".into(), via: "reads cred".into(), critical: true },
            GraphEdge { from: "a".into(), to: "c".into(), via: "direct".into(), critical: false },
        ];
        let risk = BTreeMap::from([("a".to_string(), 85u32), ("b".to_string(), 64), ("c".to_string(), 92)]);
        (Graph::new(nodes, edges), risk)
    }

    #[test]
    fn signal_weights_sum_to_mockup_scores() {
        // The exact fixture signal sets, asserted against the v4 mockup.
        let cases: &[(&[&str], u32)] = &[
            (&["prod_write", "over_perm", "exposed", "shared_cred", "egress"], 92),
            (&["prod_write", "over_perm", "exposed", "egress", "no_approval", "shadow"], 88),
            (&["prod_write", "over_perm", "exposed", "egress", "no_approval"], 85),
            (&["prod_write", "over_perm", "shared_cred"], 64),
            (&["prod_write", "exposed", "egress", "shadow"], 61),
            (&["over_perm", "exposed", "shared_cred", "no_approval"], 59),
            (&["over_perm", "exposed", "egress", "no_approval"], 55),
            (&["prod_write", "over_perm"], 52),
            (&["over_perm", "exposed"], 42),
            (&["prod_write", "egress"], 38),
            (&["exposed", "egress", "no_approval", "shadow"], 36),
            (&["over_perm", "egress", "no_approval"], 35),
            (&["exposed", "egress", "no_approval"], 33),
            (&["over_perm", "egress"], 30),
            (&["exposed", "egress"], 28),
        ];
        for (signals, want) in cases {
            let owned: Vec<String> = signals.iter().map(|s| s.to_string()).collect();
            assert_eq!(score_signals(&owned), *want, "signals {signals:?}");
        }
    }

    #[test]
    fn unknown_signal_scores_zero_and_caps_at_100() {
        assert_eq!(score_signals(&["bogus".to_string()]), 0);
        let many = vec!["prod_write".to_string(); 5];
        assert_eq!(score_signals(&many), 100);
    }

    #[test]
    fn risk_groups_match_the_mockup_bands() {
        assert_eq!(risk_group(92), "Critical");
        assert_eq!(risk_group(80), "Critical");
        assert_eq!(risk_group(79), "High");
        assert_eq!(risk_group(50), "High");
        assert_eq!(risk_group(49), "Medium");
    }

    #[test]
    fn bfs_finds_the_shortest_directed_path() {
        let (g, risk) = test_graph();
        let isolated = BTreeSet::new();
        // a → c direct (1 hop) beats a → b → c (2 hops).
        let p = shortest_path(&g, &["a".to_string()], "c", &isolated, &risk);
        assert!(p.found);
        assert_eq!(p.hops, 1);
        assert_eq!(p.nodes.iter().map(|n| n.node_id.as_str()).collect::<Vec<_>>(), vec!["a", "c"]);
        assert_eq!(p.entry_id.as_deref(), Some("a"));
    }

    #[test]
    fn bfs_is_directed_and_skips_isolated_nodes() {
        let (g, risk) = test_graph();
        // No reverse traversal: starting at c cannot reach a.
        let isolated = BTreeSet::new();
        let p = shortest_path(&g, &["c".to_string()], "a", &isolated, &risk);
        assert!(!p.found);
        assert_eq!(p.hops, 0);
        // Isolate the direct hop's target: a → c is gone, so a → b → c (2 hops).
        let mut iso = BTreeSet::new();
        iso.insert("b".to_string());
        let p2 = shortest_path(&g, &["a".to_string()], "c", &iso, &risk);
        assert!(p2.found);
        assert_eq!(p2.hops, 1, "a → c direct edge survives isolating b");
        // Isolate c itself: unreachable.
        iso.insert("c".to_string());
        let p3 = shortest_path(&g, &["a".to_string()], "c", &iso, &risk);
        assert!(!p3.found);
    }

    #[test]
    fn bfs_multi_source_picks_the_shortest_entry() {
        let (g, risk) = test_graph();
        let isolated = BTreeSet::new();
        // b → c is 1 hop; a → c is also 1 hop — tie broken by entry order.
        let p = shortest_path(&g, &["b".to_string(), "a".to_string()], "c", &isolated, &risk);
        assert!(p.found);
        assert_eq!(p.hops, 1);
    }

    #[test]
    fn bfs_unknown_target_reports_not_found() {
        let (g, risk) = test_graph();
        let isolated = BTreeSet::new();
        let p = shortest_path(&g, &["a".to_string()], "no-such-node", &isolated, &risk);
        assert!(!p.found);
    }

    #[test]
    fn queries_filter_agents_correctly() {
        let (g, risk) = test_graph();
        let agents = vec![
            AgentFacts { id: "a".into(), name: "a".into(), risk: 85, signals: vec!["egress".into()], permissions: vec![("payment_api".into(), "WRITE".into(), "Critical".into())], mcp_servers: vec!["mcp-payments".into()] },
            AgentFacts { id: "b".into(), name: "b".into(), risk: 64, signals: vec!["shared_cred".into()], permissions: vec![("payment_api".into(), "READ".into(), "High".into())], mcp_servers: vec![] },
            AgentFacts { id: "c".into(), name: "c".into(), risk: 92, signals: vec![], permissions: vec![], mcp_servers: vec![] },
        ];
        let isolated = BTreeSet::new();
        let w = run_query("can-write-payment-api", &g, &agents, &[], &isolated, &risk).unwrap();
        assert_eq!(w.count, 1);
        assert_eq!(w.node_ids, vec!["a"]);
        let s = run_query("shared-credential", &g, &agents, &[], &isolated, &risk).unwrap();
        assert_eq!(s.count, 1);
        assert_eq!(s.node_ids, vec!["b"]);
        let e = run_query("external-egress", &g, &agents, &[], &isolated, &risk).unwrap();
        assert_eq!(e.count, 1);
        let m = run_query("poisoned-mcp", &g, &agents, &[], &isolated, &risk).unwrap();
        assert_eq!(m.count, 1);
        assert_eq!(m.node_ids, vec!["a"]);
        assert!(run_query("nope", &g, &agents, &[], &isolated, &risk).is_err());
    }
}
