// `luma update`: reinstall the latest GitHub release via install.sh when it is newer.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

const REPO: &str = "https://github.com/sakurartro/luma";

pub fn run() -> Result<()> {
    let exe = std::env::current_exe()?;
    let dir = if exe.starts_with("/nix/store") {
        let invocation = std::env::args_os().next();
        let Some(dir) = installer_dir(&exe, invocation.as_deref().map(Path::new)) else {
            println!("Luma is managed by Nix. Update the Nix profile or flake used to install it.");
            return Ok(());
        };
        dir
    } else {
        exe.parent().context("binary has no parent dir")?.to_owned()
    };

    let current = env!("CARGO_PKG_VERSION");
    // /releases/latest redirects to /releases/tag/vX.Y.Z, same trick as install.sh.
    let resp = reqwest::blocking::get(format!("{REPO}/releases/latest"))
        .and_then(|r| r.error_for_status())
        .context("cannot reach GitHub to check the latest release")?;
    let tag = resp.url().path().rsplit('/').next().unwrap_or("");
    let latest = tag.strip_prefix('v').context("cannot resolve the latest release tag")?;
    if !is_newer(latest, current) {
        println!("Luma {current} is up to date (latest release: {latest}).");
        return Ok(());
    }
    println!("Updating Luma {current} -> {latest}");

    // Install the same tag that we compared, using the installer from that tag.
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(r#"script=$(curl -fsSL "https://raw.githubusercontent.com/sakurartro/luma/$2/install.sh") || exit $?; printf '%s\n' "$script" | sh -s -- "$1" "$2""#)
        .arg("luma-update")
        .arg(dir)
        .arg(tag)
        .status()?;
    std::process::exit(status.code().unwrap_or(1));
}

// Nix's wrapper preserves its invocation path in argv[0]. Only the installer
// creates the sibling out-link and relative command symlink.
fn installer_dir(exe: &Path, invocation: Option<&Path>) -> Option<PathBuf> {
    let dir = invocation?.parent()?;
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let dir = dir.canonicalize().ok()?;
    let link = std::fs::read_link(dir.join("luma")).ok()?;
    let wrapped = dir.join(".luma-nix/bin/.luma-wrapped").canonicalize().ok()?;
    (link == Path::new(".luma-nix/bin/luma") && wrapped == exe).then_some(dir)
}

// Numeric compare, so a local dev build ahead of the release is never downgraded.
fn is_newer(latest: &str, current: &str) -> bool {
    let parse = |v: &str| -> Vec<u32> { v.split('.').filter_map(|p| p.parse().ok()).collect() };
    parse(latest) > parse(current)
}

#[cfg(test)]
mod tests {
    use super::is_newer;

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer("1.0.1", "1.0.0"));
        assert!(is_newer("1.10.0", "1.9.0"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("0.9.0", "1.0.0"));
    }
}
