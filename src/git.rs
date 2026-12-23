//! Détection git réelle (branche, dirty, +/- lignes, ahead/behind, dernier commit).
//! Fallback sur des valeurs de démo si on n'est pas dans un repo.
use std::process::Command;

#[derive(Clone)]
pub struct GitInfo {
    pub is_repo: bool,
    pub repo: String,
    pub branch: String,
    pub dirty: bool,
    pub changed: u32,
    pub added: u32,
    pub removed: u32,
    pub ahead: u32,
    pub behind: u32,
    pub commit: String,
}

fn run(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn parse_numstat(s: &str) -> (u32, u32) {
    let mut added = 0u32;
    let mut removed = 0u32;
    for line in s.lines() {
        let mut it = line.split('\t');
        let a = it.next().unwrap_or("");
        let r = it.next().unwrap_or("");
        added += a.parse::<u32>().unwrap_or(0);
        removed += r.parse::<u32>().unwrap_or(0);
    }
    (added, removed)
}

pub fn detect() -> GitInfo {
    let branch = run(&["rev-parse", "--abbrev-ref", "HEAD"]);
    let toplevel = run(&["rev-parse", "--show-toplevel"]);
    let (Some(branch), Some(top)) = (branch, toplevel) else {
        // Valeurs de démo si pas dans un repo git
        return GitInfo {
            is_repo: false,
            repo: "goose-tui".into(),
            branch: "feat/goose-tui".into(),
            dirty: true,
            changed: 4,
            added: 142,
            removed: 18,
            ahead: 2,
            behind: 1,
            commit: "a3f9c2 POC layout ratatui".into(),
        };
    };
    let repo = top
        .rsplit('/')
        .next()
        .unwrap_or("repo")
        .to_string();
    let status = run(&["status", "--porcelain"]).unwrap_or_default();
    let changed = status.lines().filter(|l| !l.trim().is_empty()).count() as u32;
    let (added, removed) = parse_numstat(&run(&["diff", "HEAD", "--numstat"]).unwrap_or_default());
    let (ahead, behind) = run(&["rev-list", "--left-right", "--count", "HEAD...@{u}"])
        .and_then(|s| {
            let mut it = s.split_whitespace();
            let a: u32 = it.next()?.parse().ok()?;
            let b: u32 = it.next()?.parse().ok()?;
            Some((a, b))
        })
        .unwrap_or((0, 0));
    let commit = run(&["log", "-1", "--format=%h %s"]).unwrap_or_default();
    GitInfo {
        is_repo: true,
        repo,
        branch,
        dirty: changed > 0,
        changed,
        added,
        removed,
        ahead,
        behind,
        commit,
    }
}
