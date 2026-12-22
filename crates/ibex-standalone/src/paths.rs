//! @ref LLP 0019.003#6-source-loader — module identity on hosts where one
//! file has several absolute spellings.
use std::{
    io,
    path::{Path, PathBuf},
};

/// Resolve links the way Node's module loader does. On Windows this keeps the
/// caller's spelling of every ordinary component. `fs::canonicalize` would
/// expand `RUNNER~1`, so the same module could get two different names.
#[cfg(not(windows))]
pub fn realpath(path: &Path) -> io::Result<PathBuf> {
    std::fs::canonicalize(path)
}

#[cfg(windows)]
pub fn realpath(path: &Path) -> io::Result<PathBuf> {
    use std::path::Component;
    let mut full = std::path::absolute(dunce::simplified(path))?;
    // Windows follows at most 63 links in one path.
    'restart: for _ in 0..64 {
        let mut current = PathBuf::new();
        let mut parts = full.components();
        while let Some(part) = parts.next() {
            if !matches!(part, Component::Normal(_)) {
                current.push(part);
                continue;
            }
            let next = current.join(part);
            if std::fs::symlink_metadata(&next)?.is_symlink() {
                // Volume mount points and app execution links have no usable
                // target path. Leave those to the operating system.
                let Ok(target) = std::fs::read_link(&next) else {
                    return dunce::canonicalize(path);
                };
                let target = current.join(dunce::simplified(&target));
                full = std::path::absolute(target.join(parts.as_path()))?;
                continue 'restart;
            }
            current = next;
        }
        return Ok(current);
    }
    Err(io::Error::from_raw_os_error(1921)) // ERROR_CANT_RESOLVE_FILENAME
}

#[cfg(all(test, windows))]
mod tests {
    use super::realpath;

    #[test]
    fn links_resolve_and_other_components_keep_their_spelling() {
        let dir = tempfile::tempdir().unwrap();
        let root = realpath(dir.path()).unwrap();
        std::fs::create_dir_all(root.join("Real/inner")).unwrap();
        std::fs::write(root.join("Real/inner/File.txt"), "").unwrap();
        junction::create(root.join("Real"), root.join("link")).unwrap();
        assert_eq!(
            realpath(&root.join(r"link\inner\..\inner\FILE.TXT")).unwrap(),
            root.join(r"Real\inner\FILE.TXT")
        );
        assert_eq!(
            realpath(&root.join("missing")).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        let long = std::fs::canonicalize(root.join("Real")).unwrap();
        assert!(!realpath(&long).unwrap().to_string_lossy().starts_with(r"\\?\"));
    }
}
