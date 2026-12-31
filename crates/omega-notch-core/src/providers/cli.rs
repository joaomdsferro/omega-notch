//! Finding the command-line tools some providers ask for their usage.

use std::path::{Path, PathBuf};

/// The places installers actually land first (a Finder launch has none of
/// them on `PATH`); absolute `PATH` entries last.
pub(super) fn locate(name: &str) -> Option<PathBuf> {
    let candidates = [
        dirs::home_dir()?.join(".local/bin").join(name),
        Path::new("/opt/homebrew/bin").join(name),
        Path::new("/usr/local/bin").join(name),
    ];
    if let Some(found) = candidates.into_iter().find(|path| is_runnable(path)) {
        return Some(found);
    }

    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(name))
            .find(|path| is_runnable(path))
    })
}

pub(super) fn is_runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_file()
        && std::fs::metadata(path)
            .map(|meta| meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
}
