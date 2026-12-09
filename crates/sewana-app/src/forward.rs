//! Two programs install a `sewana` command: this app (`open`, `tail`) and the Python package
//! (`serve`, `info`). Whichever comes first on PATH hands the other's subcommands to the
//! other one, so the documented commands work in any order.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Subcommands that belong to the Python package.
const PYTHON_COMMANDS: [&str; 2] = ["serve", "info"];

/// Set on a forwarded call; a forwarded call never forwards again.
pub const FORWARDED_ENV: &str = "SEWANA_FORWARDED";

/// When the first argument is a Python subcommand, runs the Python `sewana` with all the
/// arguments and returns its exit code. `None`: not ours to forward, carry on.
pub fn python_command(args: &[OsString]) -> Option<i32> {
    let first = args.first()?.to_str()?;
    if !PYTHON_COMMANDS.contains(&first) {
        return None;
    }
    let me = std::env::current_exe().ok();
    let found = (std::env::var_os(FORWARDED_ENV).is_none())
        .then(|| find_other(&std::env::var_os("PATH").unwrap_or_default(), me.as_deref()))
        .flatten();
    let Some(other) = found else {
        eprintln!(
            "`sewana {first}` comes from the Python package, which is not on PATH.\n\
             Install it next to your agent: pip install sewana (or uv add sewana)"
        );
        return Some(2);
    };
    match std::process::Command::new(&other).args(args).env(FORWARDED_ENV, "1").status() {
        Ok(status) => Some(status.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("could not run {}: {e}", other.display());
            Some(1)
        }
    }
}

/// The first `sewana` executable on `path` that is not `me`.
fn find_other(path: &OsStr, me: Option<&Path>) -> Option<PathBuf> {
    let me = me.and_then(|p| p.canonicalize().ok());
    let name = if cfg!(windows) { "sewana.exe" } else { "sewana" };
    std::env::split_paths(path)
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate) && candidate.canonicalize().ok() != me)
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else { return false };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).expect("test fixture");
        let file = dir.join(if cfg!(windows) { "sewana.exe" } else { "sewana" });
        std::fs::write(&file, b"").expect("test fixture");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("test fixture");
        }
        file
    }

    #[test]
    fn finds_the_other_sewana_and_skips_itself() {
        let root = std::env::temp_dir().join(format!("sewana-forward-{}", uuid::Uuid::new_v4()));
        let (a, b, empty) = (root.join("a"), root.join("b"), root.join("empty"));
        std::fs::create_dir_all(&empty).expect("test fixture");
        let (me, other) = (exe(&a), exe(&b));
        let path = std::env::join_paths([&empty, &a, &b]).expect("test fixture");

        assert_eq!(find_other(&path, Some(&me)), Some(other.clone()));
        assert_eq!(find_other(&path, Some(&other)), Some(me.clone()));
        let only_me = std::env::join_paths([&a]).expect("test fixture");
        assert_eq!(find_other(&only_me, Some(&me)), None);
        std::fs::remove_dir_all(&root).expect("test fixture");
    }

    #[test]
    fn only_python_subcommands_are_forwarded() {
        assert_eq!(python_command(&[]), None);
        assert_eq!(python_command(&["tail".into()]), None);
        assert_eq!(python_command(&["open".into()]), None);
    }
}
