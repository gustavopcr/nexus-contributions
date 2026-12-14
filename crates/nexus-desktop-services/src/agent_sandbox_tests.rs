use std::path::{Path, PathBuf};

use super::*;

/// A folder with a closed part, an open folder inside it, and a file outside.
struct Tree {
    root: PathBuf,
}

impl Tree {
    fn new(name: &str) -> Tree {
        let root = std::env::temp_dir().join(format!("nexus-agent-sandbox-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("closed").join("open")).expect("folders");
        std::fs::create_dir_all(root.join("elsewhere")).expect("folders");
        std::fs::write(root.join("closed").join("secret.txt"), "closed words").expect("file");
        std::fs::write(root.join("closed").join("open").join("page.txt"), "open words").expect("file");
        std::fs::write(root.join("elsewhere").join("plain.txt"), "plain words").expect("file");
        Tree { root }
    }

    fn plan(&self) -> Plan {
        Plan {
            closed: vec![self.root.join("closed")],
            open: vec![self.root.join("closed").join("open")],
            files: Vec::new(),
        }
    }

    fn secret(&self) -> PathBuf {
        self.root.join("closed").join("secret.txt")
    }

    fn page(&self) -> PathBuf {
        self.root.join("closed").join("open").join("page.txt")
    }

    fn plain(&self) -> PathBuf {
        self.root.join("elsewhere").join("plain.txt")
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn nexus_s_own_agent_and_a_switch_left_off_start_as_before() {
    let spawn = Spawn {
        program: "agent".into(),
        args: vec!["--flag".into()],
        env: Default::default(),
        cwd: std::env::temp_dir(),
    };
    // The switch is off in tests, and Nexus's own agent is never wrapped.
    assert_eq!(wrap(&spawn, SessionAgent::Claude), None);
    assert_eq!(wrap(&spawn, SessionAgent::Nexus), None);
}

/// Runs `spawn` and returns whether it succeeded and what it printed.
#[cfg(unix)]
fn run(spawn: &Spawn) -> (bool, String) {
    let output = nexus_workbench::process::command(&spawn.program)
        .args(&spawn.args)
        .output()
        .expect("the sandbox starts");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[cfg(unix)]
fn cat(path: &Path) -> Spawn {
    Spawn {
        program: "/bin/cat".into(),
        args: vec![path.to_string_lossy().into_owned()],
        env: Default::default(),
        cwd: std::env::temp_dir(),
    }
}

/// Whether this system can sandbox here: always on macOS, with a working `bwrap` on Linux.
#[cfg(unix)]
fn can_sandbox() -> bool {
    #[cfg(target_os = "linux")]
    if bwrap().is_none() {
        eprintln!("no working bwrap here: the Linux sandbox test is skipped");
        return false;
    }
    true
}

#[cfg(unix)]
#[test]
fn a_sandboxed_command_cannot_read_a_closed_folder() {
    if !can_sandbox() {
        return;
    }
    let tree = Tree::new("read");
    let plan = tree.plan();
    let (read, _) = run(&sandboxed(cat(&tree.secret()), &plan));
    assert!(!read, "the closed file was read");
    let (read, text) = run(&sandboxed(cat(&tree.page()), &plan));
    assert!(read && text == "open words", "the open folder stays readable");
    let (read, text) = run(&sandboxed(cat(&tree.plain()), &plan));
    assert!(read && text == "plain words", "the rest stays readable");
    // A file written in the open folder from inside lands on disk.
    let written = tree.root.join("closed").join("open").join("written.txt");
    let write = Spawn {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), format!("echo hi > '{}'", written.display())],
        env: Default::default(),
        cwd: std::env::temp_dir(),
    };
    assert!(run(&sandboxed(write, &plan)).0);
    assert_eq!(std::fs::read_to_string(&written).expect("written").trim(), "hi");
}

/// Codex and Claude Code start sandboxes of their own (bubblewrap or Landlock on Linux): one must still start inside
/// this one. macOS cannot start a Seatbelt sandbox inside another, so Codex is left out there
/// (`nexus_desktop_core::agent_sandbox::left_out`).
#[cfg(target_os = "linux")]
#[test]
fn a_sandbox_starts_inside_the_sandbox() {
    if !can_sandbox() {
        return;
    }
    let tree = Tree::new("nested");
    let plan = tree.plan();
    let nested = ["bwrap", "--dev-bind", "/", "/", "--", "/bin/echo", "nested"];
    let spawn = Spawn {
        program: nested[0].into(),
        args: nested[1..].iter().map(|arg| arg.to_string()).collect(),
        env: Default::default(),
        cwd: std::env::temp_dir(),
    };
    let (started, text) = run(&sandboxed(spawn, &plan));
    assert!(started && text.trim() == "nested", "{text}");
}

#[cfg(windows)]
#[test]
fn a_restricted_command_cannot_read_a_closed_folder() {
    let tree = Tree::new("restricted");
    let plan = tree.plan();
    close_folders(&plan);
    close_folders(&plan);
    let listing = nexus_workbench::process::command("icacls")
        .arg(tree.root.join("closed"))
        .output()
        .expect("icacls");
    let listing = String::from_utf8_lossy(&listing.stdout);
    let denies = listing
        .lines()
        .filter(|line| line.trim_end().ends_with(":(OI)(CI)(DENY)(R)"));
    assert_eq!(denies.count(), 1, "a second launch adds no second entry: {listing}");
    let comspec = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into());
    let restricted = |path: &Path| {
        let line = policy::windows_command_line(&[
            comspec.clone(),
            "/c".into(),
            "type".into(),
            path.to_string_lossy().into_owned(),
        ]);
        nexus_process_tree::restricted::run_restricted(line.as_ref()).expect("started")
    };
    assert_ne!(restricted(&tree.secret()), 0, "the closed file was read");
    assert_eq!(restricted(&tree.page()), 0, "the open folder stays readable");
    assert_eq!(restricted(&tree.plain()), 0, "the rest stays readable");
    // The person's own processes still read it.
    assert_eq!(std::fs::read_to_string(tree.secret()).expect("read"), "closed words");
}

/// The plan names the files the service and outside access really use: their own path functions agree.
#[cfg(unix)]
#[test]
fn the_plan_closes_the_service_s_real_token_and_sockets() {
    let tree = Tree::new("service-paths");
    let data = tree.root.join("data");
    let runtime = tree.root.join("runtime");
    std::fs::create_dir_all(&runtime).expect("runtime");
    let vars = |name: &str| (name == "XDG_RUNTIME_DIR").then(|| runtime.to_string_lossy().into_owned());
    let plan = policy::plan(Os::this(), &tree.root, Some(&data), &vars, None, false);
    let closed =
        |path: &Path| plan.closed.iter().any(|dir| path.starts_with(dir)) || plan.files.contains(&path.to_path_buf());
    let id = nexus_desktop_core::settings::APP_IDENTIFIER;
    for path in [
        nexus_desktop_core::service::socket(id, &data, Some(runtime.clone())),
        nexus_desktop_core::service::socket(id, &data, None),
        data.join("token"),
    ] {
        assert!(closed(&path), "{} stays open", path.display());
    }
}

/// End to end with bubblewrap: the token and both sockets cannot be reached, the data folder's `run` can.
#[cfg(target_os = "linux")]
#[test]
fn a_sandboxed_command_cannot_reach_the_service() {
    if !can_sandbox() {
        return;
    }
    use std::os::unix::net::UnixListener;
    let tree = Tree::new("service");
    let data = tree.root.join("data");
    let run_dir = data.join("run");
    let runtime = tree.root.join("runtime");
    let folder = runtime.join(nexus_desktop_core::settings::APP_IDENTIFIER);
    std::fs::create_dir_all(&run_dir).expect("run");
    std::fs::create_dir_all(&folder).expect("runtime folder");
    std::fs::write(data.join("token"), "service token").expect("token");
    std::fs::write(run_dir.join("workbench.lock"), "lock").expect("lock");
    let _service = UnixListener::bind(folder.join("service.sock")).expect("service socket");
    let _outside = UnixListener::bind(folder.join("sessions.sock")).expect("outside socket");
    let _fallback = UnixListener::bind(run_dir.join("service.sock")).expect("fallback socket");
    let _git = UnixListener::bind(run_dir.join("git.sock")).expect("git socket");
    let vars = |name: &str| (name == "XDG_RUNTIME_DIR").then(|| runtime.to_string_lossy().into_owned());
    let plan = policy::plan(Os::Linux, &tree.root, Some(&data), &vars, None, false);

    let (read, text) = run(&sandboxed(cat(&data.join("token")), &plan));
    assert!(!read && text.is_empty(), "the token was read: {text}");
    let socket = |path: &Path| Spawn {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), format!("test -S '{}'", path.display())],
        env: Default::default(),
        cwd: std::env::temp_dir(),
    };
    for closed in [
        folder.join("service.sock"),
        folder.join("sessions.sock"),
        run_dir.join("service.sock"),
    ] {
        assert!(
            !run(&sandboxed(socket(&closed), &plan)).0,
            "{} is reachable",
            closed.display()
        );
    }
    assert!(
        run(&sandboxed(socket(&run_dir.join("git.sock")), &plan)).0,
        "run/git.sock stays reachable"
    );
    let (read, text) = run(&sandboxed(cat(&run_dir.join("workbench.lock")), &plan));
    assert!(read && text == "lock", "the rest of run stays readable");
}
