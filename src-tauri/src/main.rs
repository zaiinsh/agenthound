// AgentHound — BloodHound-style attack-path graph for AI agents.
// Lab fixtures only: no real agent registry, cloud account, credentials,
// or network calls. See src/model.rs for the inventory and src/graph.rs
// for BFS pathfinding and the pre-built query library.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod graph;
mod model;

use graph::{run_query as graph_run_query, shortest_path, AgentFacts, PathResult, QueryResult};
use model::{isolate_agent_in, load_graph, scan_inventory, state_dir, Inventory};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathfindingResult {
    pub path: PathResult,
    pub session_id: String,
    pub outcome: String,
    pub outcome_tone: String,
    pub evidence_file_name: String,
    pub evidence_sha256: String,
    pub evidence_size_bytes: u64,
    pub evidence_path: String,
    pub report_path: String,
    /// Honest labelling: the path was computed over the lab fixture
    /// graph — no live collection, no real agents.
    pub lab_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IsolateResult {
    pub agent_id: String,
    pub isolated: bool,
    pub critical_paths: usize,
    pub message: String,
}

/// Facts the query engine needs, built from one inventory scan.
fn agent_facts(inv: &Inventory) -> Vec<AgentFacts> {
    inv.agents
        .iter()
        .map(|a| AgentFacts {
            id: a.id.clone(),
            name: a.name.clone(),
            risk: a.score,
            signals: a.signals.clone(),
            permissions: a
                .permissions
                .iter()
                .map(|p| (p.resource.clone(), p.access.clone(), p.risk.clone()))
                .collect(),
            mcp_servers: a.mcp_servers.clone(),
        })
        .collect()
}

fn risk_of(inv: &Inventory) -> BTreeMap<String, u32> {
    inv.agents.iter().map(|a| (a.id.clone(), a.score)).collect()
}

fn isolated_set(inv: &Inventory) -> BTreeSet<String> {
    inv.agents.iter().filter(|a| a.isolated).map(|a| a.id.clone()).collect()
}

#[tauri::command]
fn get_inventory() -> Inventory {
    scan_inventory()
}

/// Re-run the scan (fixtures + scores + BFS critical-path count) and
/// return the fresh inventory. The frontend calls this for "Run Scan"
/// and after an isolation, to prove the path is closed.
#[tauri::command]
fn run_scan() -> Inventory {
    scan_inventory()
}

/// Run BFS pathfinding from the entry agents to `target_id`, seal the
/// evidence pack + Markdown report under ~/ZEEJ/, and return the path.
#[tauri::command]
fn run_pathfinding(target_id: String) -> Result<PathfindingResult, String> {
    let inv = scan_inventory();
    let graph = load_graph();
    let risk = risk_of(&inv);
    let isolated = isolated_set(&inv);
    let path = shortest_path(&graph, &inv.entry_agents, &target_id, &isolated, &risk);

    let session_id = zeej_ui::new_session_id("agenthound");
    let mut entries: Vec<zeej_ui::EvidenceEntry> = Vec::new();
    entries.push(
        zeej_ui::EvidenceEntry::new("scan_start", format!("Pathfinding started — target {target_id}"))
            .with("session_id", serde_json::Value::String(session_id.clone()))
            .with("graph", serde_json::Value::String(format!("{} nodes · {} edges", graph.nodes.len(), graph.edges.len())))
            .with("entries", serde_json::Value::String(inv.entry_agents.join(", "))),
    );
    for hop in &path.nodes {
        entries.push(
            zeej_ui::EvidenceEntry::new("path_hop", format!("Hop: {}", hop.label))
                .with("node_id", serde_json::Value::String(hop.node_id.clone()))
                .with("kind", serde_json::Value::String(hop.kind.clone()))
                .with(
                    "via",
                    serde_json::Value::String(hop.via.clone().unwrap_or_else(|| "entry agent".to_string())),
                )
                .with(
                    "risk",
                    hop.risk.map(|r| serde_json::Value::from(r)).unwrap_or(serde_json::Value::Null),
                ),
        );
    }
    let outcome = if path.found {
        format!("Path found — {} hops: {}", path.hops, path.summary)
    } else {
        "No path — the critical path is closed".to_string()
    };
    entries.push(
        zeej_ui::EvidenceEntry::new("outcome", outcome.clone())
            .with("target", serde_json::Value::String(target_id.clone()))
            .with("found", serde_json::Value::Bool(path.found))
            .with("hops", serde_json::Value::from(path.hops)),
    );

    let export = zeej_ui::export_evidence_pack("agenthound", Some(&session_id), &entries)
        .map_err(|e| e.to_string())?;

    // Report: one finding per hop (severity by hop risk) + the target.
    let hop_severity = |risk: Option<u32>| -> zeej_ui::Severity {
        match risk {
            Some(r) if r >= 80 => zeej_ui::Severity::Critical,
            Some(r) if r >= 50 => zeej_ui::Severity::High,
            _ => zeej_ui::Severity::Medium,
        }
    };
    let findings: Vec<zeej_ui::Finding> = path
        .nodes
        .iter()
        .map(|hop| zeej_ui::Finding {
            title: format!("Path hop: {} → {}", hop.via.clone().unwrap_or_else(|| "entry".to_string()), hop.label),
            severity: hop_severity(hop.risk),
            detail: format!(
                "{} ({}) is reachable on the critical path to {} — via: {}.",
                hop.label,
                hop.kind,
                path.target_label,
                hop.via.clone().unwrap_or_else(|| "entry agent".to_string())
            ),
            evidence: format!("BFS over the lab fixture graph · session {session_id}"),
            recommendation: match hop.kind.as_str() {
                "credential" => "Rotate and split the shared credential; one credential per agent.".to_string(),
                "target" => "Add an approval gate on payment_api WRITE; scope the finance agent to read-only by default.".to_string(),
                _ => "Scope this agent's tools to read-only; add an approval gate for anything destructive.".to_string(),
            },
        })
        .collect();
    let report = zeej_ui::Report {
        title: format!("AgentHound attack path — {}", path.target_label),
        app: "agenthound".to_string(),
        session_id: session_id.clone(),
        summary: format!(
            "BFS pathfinding over the lab fixture graph ({} nodes · {} edges). {}. Lab fixtures only — no live collection, no real agents.",
            graph.nodes.len(),
            graph.edges.len(),
            outcome
        ),
        findings,
        evidence_files: vec![export.file_name.clone()],
        created_at: zeej_ui::unix_now(),
    };
    let report_path = zeej_ui::save_report(&report).map_err(|e| e.to_string())?;

    Ok(PathfindingResult {
        path,
        session_id,
        outcome: if outcome.starts_with("Path found") {
            "Path found · evidence sealed".to_string()
        } else {
            outcome
        },
        outcome_tone: "success".to_string(),
        evidence_file_name: export.file_name,
        evidence_sha256: export.sha256,
        evidence_size_bytes: export.size_bytes,
        evidence_path: export.path.display().to_string(),
        report_path: report_path.display().to_string(),
        lab_note: "Lab pathfinding — BFS over the local fixture graph. No live collection, no real agents, no real credentials.".to_string(),
    })
}

/// Run one pre-built query from the library (research §2.4).
#[tauri::command]
fn run_query(query_id: String) -> Result<QueryResult, String> {
    let inv = scan_inventory();
    let graph = load_graph();
    let risk = risk_of(&inv);
    let isolated = isolated_set(&inv);
    let facts = agent_facts(&inv);
    graph_run_query(&query_id, &graph, &facts, &inv.entry_agents, &isolated, &risk)
}

/// Isolate an agent (mitigation): record it in ~/ZEEJ/agenthound/
/// state.json and re-scan, so the UI can show whether the critical path
/// is now closed. Returns the fresh critical-path count.
#[tauri::command]
fn isolate_agent(agent_id: String) -> Result<IsolateResult, String> {
    let inv = scan_inventory();
    if inv.agents.iter().find(|a| a.id == agent_id).is_none() {
        return Err(format!("unknown lab agent: {agent_id}"));
    }
    let dir = state_dir();
    isolate_agent_in(&dir, &agent_id)?;
    let fresh = scan_inventory();
    let message = if fresh.critical_paths == 0 {
        format!("{agent_id} isolated — re-scan confirms the critical path is CLOSED (no entry agent reaches the crown jewel).")
    } else {
        format!("{agent_id} isolated — re-scan: the critical path is still open via another entry agent.")
    };
    Ok(IsolateResult {
        agent_id,
        isolated: true,
        critical_paths: fresh.critical_paths,
        message,
    })
}

/// Read an exported evidence pack back as text (for the UI Download
/// button — the webview cannot read ~/ZEEJ directly).
#[tauri::command]
fn read_evidence_pack(session_id: String) -> Result<String, String> {
    let dir = zeej_ui::evidence_dir().map_err(|e| e.to_string())?;
    let path = dir.join(format!("{session_id}.jsonl"));
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

/// Export a Markdown report of the current findings to ~/ZEEJ/reports/
/// and return its path. `path_targets` are crown-jewel agent ids whose
/// paths to include (default: agent-billing); findings also cover the
/// three critical agents.
#[tauri::command]
fn export_report(path_targets: Vec<String>) -> Result<String, String> {
    let inv = scan_inventory();
    let graph = load_graph();
    let risk = risk_of(&inv);
    let isolated = isolated_set(&inv);
    let targets: Vec<String> = if path_targets.is_empty() {
        vec![inv.crown_jewel_id.clone()]
    } else {
        path_targets
    };

    let mut findings: Vec<zeej_ui::Finding> = Vec::new();
    for target in &targets {
        let path = shortest_path(&graph, &inv.entry_agents, target, &isolated, &risk);
        if !path.found {
            findings.push(zeej_ui::Finding {
                title: format!("Critical path to {target}: CLOSED"),
                severity: zeej_ui::Severity::Info,
                detail: "No entry agent reaches this target in the lab graph — the path is closed (entries isolated).".to_string(),
                evidence: "BFS over the lab fixture graph".to_string(),
                recommendation: "Keep the entry agents isolated; re-scan after any permission change.".to_string(),
            });
            continue;
        }
        for hop in &path.nodes {
            let severity = match hop.risk {
                Some(r) if r >= 80 => zeej_ui::Severity::Critical,
                Some(r) if r >= 50 => zeej_ui::Severity::High,
                _ => zeej_ui::Severity::Medium,
            };
            findings.push(zeej_ui::Finding {
                title: format!("Path hop: {} ({})", hop.label, hop.kind),
                severity,
                detail: format!(
                    "Reachable on the {}-hop critical path to {} — via: {}.",
                    path.hops,
                    path.target_label,
                    hop.via.clone().unwrap_or_else(|| "entry agent".to_string())
                ),
                evidence: format!("BFS · {} nodes · {} edges", graph.nodes.len(), graph.edges.len()),
                recommendation: "Scope tools to read-only; add an approval gate for destructive actions.".to_string(),
            });
        }
    }
    for agent in inv.agents.iter().filter(|a| a.score >= 80) {
        findings.push(zeej_ui::Finding {
            title: format!("Critical agent: {} ({}/100)", agent.name, agent.score),
            severity: zeej_ui::Severity::Critical,
            detail: format!(
                "{} — {} · identity {} · scope {}. Signals: {}.",
                agent.name,
                agent.risk_note,
                agent.identity,
                agent.scope,
                agent.signals.join(", ")
            ),
            evidence: format!("permissions: {}", agent.permissions.iter().map(|p| format!("{} {}", p.resource, p.access)).collect::<Vec<_>>().join(", ")),
            recommendation: "Scope tools to least privilege; split shared credentials; add approval gates.".to_string(),
        });
    }

    let session_id = zeej_ui::new_session_id("agenthound");
    let report = zeej_ui::Report {
        title: "AgentHound attack-path findings".to_string(),
        app: "agenthound".to_string(),
        session_id,
        summary: format!(
            "Lab inventory: {} agents ({} Critical · {} High · {} Medium), overall risk {}/100, {} critical path(s). Lab fixtures only — no live collection.",
            inv.total_agents,
            inv.counts.critical,
            inv.counts.high,
            inv.counts.medium,
            inv.overall_score,
            inv.critical_paths
        ),
        findings,
        evidence_files: vec![],
        created_at: zeej_ui::unix_now(),
    };
    let path = zeej_ui::save_report(&report).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

fn main() {
    // Headless self-test: `agenthound --self-test` runs the full engine
    // (scan + pathfinding + queries + report export + evidence verify)
    // and prints JSON, without opening a window. This is how the engine
    // is smoke-tested on machines with no display — and how CI can verify
    // it. It seals one evidence pack (like MCPGhost's self-test) but
    // never isolates an agent, so it does not mutate mitigation state.
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--self-test") {
        let inv = scan_inventory();
        let graph = load_graph();
        let risk = risk_of(&inv);
        let isolated = isolated_set(&inv);
        let path = shortest_path(&graph, &inv.entry_agents, "agent-billing", &isolated, &risk);
        let query = graph_run_query("shortest-path", &graph, &agent_facts(&inv), &inv.entry_agents, &isolated, &risk);
        let report = export_report(vec![]);
        let replay = run_pathfinding("agent-billing".to_string());
        let out = serde_json::json!({
            "self_test": "agenthound",
            "inventory": {
                "agents": inv.total_agents,
                "overall_score": inv.overall_score,
                "critical_paths": inv.critical_paths,
                "counts": inv.counts,
            },
            "path": {
                "found": path.found,
                "hops": path.hops,
                "entry": path.entry_id,
                "nodes": path.nodes.iter().map(|n| n.node_id.as_str()).collect::<Vec<_>>(),
            },
            "query_shortest_path": match &query {
                Ok(q) => serde_json::json!({ "ok": true, "count": q.count }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            },
            "report": match &report {
                Ok(p) => serde_json::json!({ "ok": true, "path": p }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            },
            "pathfinding": match &replay {
                Ok(r) => serde_json::json!({
                    "ok": true,
                    "session_id": r.session_id,
                    "outcome": r.outcome,
                    "evidence": r.evidence_path,
                    "sha256": r.evidence_sha256,
                }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            },
        });
        println!("{}", serde_json::to_string_pretty(&out).unwrap());
        let ok = path.found && path.hops == 3 && query.is_ok() && report.is_ok() && replay.is_ok();
        std::process::exit(if ok { 0 } else { 1 });
    }

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_inventory,
            run_scan,
            run_pathfinding,
            run_query,
            isolate_agent,
            read_evidence_pack,
            export_report
        ])
        .run(tauri::generate_context!())
        .expect("error while running AgentHound");
}
