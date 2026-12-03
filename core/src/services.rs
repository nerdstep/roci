//! Dev services: the servers and tools that editors, terminals and coding agents leave
//! running. Finds them in a process sample, and says what each one is.

use std::collections::HashMap;

use crate::samplers::{
    ports::Ports,
    processes::{Id, Sample},
};

/// Runtimes and tools that dev servers and agent helpers run on. Databases are left out on
/// purpose: stopping one this way could lose data.
#[rustfmt::skip]
const TOOLS: &[&str] = &[
    "bun", "chrome-headless-shell", "deno", "esbuild", "java", "node", "php", "python",
    "pythonw", "ruby", "uv", "uvx", "workerd",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    pub id: Id,
    pub name: String,
    /// TCP ports it accepts connections on, in order. Empty for background tools.
    pub listening: Vec<u16>,
    /// Everything it started, directly or not. Stopping it stops these too.
    pub descendants: Vec<Id>,
    /// Its own and its descendants'.
    pub private_bytes: u64,
}

pub fn is_tool(name: &str) -> bool {
    TOOLS.contains(&name) || name.starts_with("python3")
}

/// The running dev services, servers first, then oldest first.
///
/// Every tool that listens on a port is listed. Other tools are listed once per group: a
/// tool that another tool started isn't shown separately.
pub fn find(running: &[Sample], ports: &HashMap<u32, Ports>) -> Vec<Service> {
    let by_pid: HashMap<u32, &Sample> = running.iter().map(|s| (s.id.pid, s)).collect();
    // Windows reuses IDs, so a parent younger than its child is someone else.
    let parent = |s: &Sample| {
        let parent = by_pid.get(&s.parent_pid).copied();
        parent.filter(|p| p.id != s.id && p.id.created <= s.id.created)
    };
    let mut children: HashMap<Id, Vec<&Sample>> = HashMap::new();
    for s in running {
        if let Some(parent) = parent(s) {
            children.entry(parent.id).or_default().push(s);
        }
    }
    let listening = |s: &Sample| {
        let mut found = ports.get(&s.id.pid).map(|p| p.listening.clone()).unwrap_or_default();
        found.sort_unstable();
        found
    };
    // The limit is only for samples that make no sense, such as two processes that each
    // claim to have started the other.
    let has_tool_above = |s: &Sample| {
        std::iter::successors(parent(s), |p| parent(p)).take(64).any(|p| is_tool(&p.name))
    };

    let mut services: Vec<Service> = running
        .iter()
        .filter(|s| is_tool(&s.name))
        .filter_map(|s| {
            let listening = listening(s);
            if listening.is_empty() && has_tool_above(s) {
                return None;
            }
            let mut tree = vec![s];
            let mut next = 0;
            while let Some(&member) = tree.get(next) {
                next += 1;
                for &child in children.get(&member.id).into_iter().flatten() {
                    if tree.iter().all(|t| t.id != child.id) {
                        tree.push(child);
                    }
                }
            }
            Some(Service {
                id: s.id,
                name: s.name.clone(),
                listening,
                descendants: tree[1..].iter().map(|t| t.id).collect(),
                private_bytes: tree.iter().map(|t| t.private_bytes).sum(),
            })
        })
        .collect();
    services.sort_by_key(|s| (s.listening.is_empty(), s.id.created));
    services
}

/// A short name for what a command runs, such as `vite`, `@playwright/mcp` or `server.js`.
///
/// Only ever a package, module or file name. The rest of a command line can hold secrets,
/// so it goes no further than this.
pub fn label(command_line: &str) -> Option<String> {
    let args = split(command_line);
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-m" => return args.next().cloned(),
            "-e" | "-p" | "-c" | "--eval" | "--print" => return Some("inline script".into()),
            // These take a value that isn't the script.
            "-r" | "--require" | "--import" | "--loader" => {
                args.next();
            }
            "run" | "x" | "exec" => {}
            flag if flag.starts_with('-') => {}
            script => return Some(script_name(script)),
        }
    }
    None
}

fn script_name(path: &str) -> String {
    // Without `.bin\..`, which npm's launchers leave in.
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split(['\\', '/']).filter(|p| !p.is_empty() && *p != ".") {
        if part == ".." {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    if let Some(at) = parts.iter().rposition(|&p| p == "node_modules") {
        match parts[at + 1..] {
            [scope, package, ..] if scope.starts_with('@') => return format!("{scope}/{package}"),
            [".bin", package, ..] | [package, ..] => return package.into(),
            [] => {}
        }
    }
    parts.last().map_or_else(|| path.into(), |&p| p.into())
}

/// Splits a command line at spaces outside quotes.
fn split(command_line: &str) -> Vec<String> {
    let (mut args, mut arg, mut quoted) = (Vec::new(), String::new(), false);
    for c in command_line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !arg.is_empty() {
                    args.push(std::mem::take(&mut arg));
                }
            }
            c => arg.push(c),
        }
    }
    if !arg.is_empty() {
        args.push(arg);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(pid: u32, created: i64, parent_pid: u32, name: &str) -> Sample {
        let id = Id { pid, created };
        Sample {
            id,
            parent_pid,
            name: name.into(),
            cpu: 0,
            private_bytes: 10,
            io_bytes: 0,
            page_reads: 0,
        }
    }

    fn listens(pid: u32, port: u16) -> HashMap<u32, Ports> {
        HashMap::from([(pid, Ports { listening: vec![port], tcp: 1, udp: 0 })])
    }

    fn pids(services: &[Service]) -> Vec<u32> {
        services.iter().map(|s| s.id.pid).collect()
    }

    #[test]
    fn a_server_comes_with_what_it_started() {
        let running = [
            s(10, 1, 1, "agent"),
            s(20, 2, 10, "node"),
            s(30, 3, 20, "cmd"),
            s(40, 4, 30, "esbuild"),
        ];
        let found = find(&running, &listens(20, 5173));
        assert_eq!(pids(&found), [20]);
        assert_eq!(found[0].listening, [5173]);
        assert_eq!(found[0].descendants, [running[2].id, running[3].id]);
        assert_eq!(found[0].private_bytes, 30);
    }

    #[test]
    fn a_server_is_listed_apart_from_the_tool_that_ran_it() {
        // `npm run dev` (20) started the server (30).
        let running = [s(20, 2, 1, "node"), s(30, 3, 20, "node"), s(40, 4, 1, "python")];
        assert_eq!(pids(&find(&running, &listens(30, 5173))), [30, 20, 40]);
    }

    #[test]
    fn a_reused_id_is_not_the_parent() {
        // Process 20 is younger than the one that names it as its parent.
        let running = [s(20, 9, 1, "node"), s(30, 3, 20, "node")];
        let found = find(&running, &HashMap::new());
        assert_eq!(pids(&found), [30, 20]);
        assert!(found.iter().all(|s| s.descendants.is_empty()));
    }

    #[test]
    fn labels() {
        let label = |command| label(command).unwrap_or_default();
        assert_eq!(label(r#"node "C:\my app\node_modules\vite\bin\vite.js" --port 1"#), "vite");
        assert_eq!(
            label(r"node C:\x\node_modules\.bin\\..\@playwright\mcp\cli.js"),
            "@playwright/mcp"
        );
        assert_eq!(label(r"node .\server.js --token abc"), "server.js");
        assert_eq!(label("python -m http.server 8000"), "http.server");
        assert_eq!(label(r#"node -e "secret()""#), "inline script");
        assert_eq!(label("bun run dev"), "dev");
        assert_eq!(label("node"), "");
    }
}
