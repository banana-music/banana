use banana_apple::process::SpawnSpec;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LocateError {
    HelperMissing,
    UnsafePath,
    Io(io::ErrorKind),
}

pub(crate) fn locate(local_app_data: &Path) -> Result<SpawnSpec, LocateError> {
    let data_dir = data_directory(
        local_app_data,
        cfg!(feature = "apple-dev"),
        cfg!(feature = "cdp-test"),
    )?;
    if cfg!(feature = "apple-dev") {
        let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-player");
        let electron = app.join("node_modules/electron/dist/electron.exe");
        return resolve_helper(&electron, &app, data_dir, None);
    }
    let executable = std::env::current_exe().map_err(|error| LocateError::Io(error.kind()))?;
    bundled_helper(&executable, data_dir)
}

fn bundled_helper(executable: &Path, data_dir: PathBuf) -> Result<SpawnSpec, LocateError> {
    let directory = executable.parent().ok_or(LocateError::UnsafePath)?;
    let directory = resolve(directory)?;
    let bundle = directory.join("apple-player");
    resolve_helper(
        &bundle.join("electron.exe"),
        &bundle.join("app"),
        data_dir,
        Some(&directory),
    )
}

fn resolve_helper(
    electron: &Path,
    app: &Path,
    data_dir: PathBuf,
    bundle_root: Option<&Path>,
) -> Result<SpawnSpec, LocateError> {
    let electron_exe = resolve(electron)?;
    let app_dir = resolve(app)?;
    if let Some(root) = bundle_root {
        for path in [&electron_exe, &app_dir] {
            if !path.starts_with(root) || path == root || has_node_modules(path) {
                return Err(LocateError::UnsafePath);
            }
        }
    }
    if !electron_exe.is_file() || !app_dir.is_dir() {
        return Err(LocateError::HelperMissing);
    }
    Ok(SpawnSpec {
        electron_exe,
        app_dir,
        data_dir,
    })
}

fn resolve(path: &Path) -> Result<PathBuf, LocateError> {
    fs::canonicalize(path)
        .map(without_verbatim_prefix)
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => LocateError::HelperMissing,
            kind => LocateError::Io(kind),
        })
}

/// `fs::canonicalize` answers in the verbatim form (`\\?\C:\...`). Widevine's VMP check does not verify an electron.exe started
/// by such a path (castLabs VMP Lab reports PLATFORM_TAMPERED for the same signed build that is PLATFORM_SOFTWARE_VERIFIED by
/// its plain path), and Apple then refuses every licence. Plain drive and UNC paths go back to their usual form; any other
/// verbatim path, and one that needs the verbatim form for its length, stays as it is.
fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    use std::path::Prefix;
    const MAX_PLAIN_PATH: usize = 259;
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return path;
    };
    let head = match prefix.kind() {
        Prefix::VerbatimDisk(drive) => format!("{}:", char::from(drive)),
        Prefix::VerbatimUNC(server, share) => match (server.to_str(), share.to_str()) {
            (Some(server), Some(share)) => format!(r"\\{server}\{share}"),
            _ => return path,
        },
        _ => return path,
    };
    let mut plain = PathBuf::from(head);
    plain.push(components.as_path());
    if plain.as_os_str().len() > MAX_PLAIN_PATH {
        return path;
    }
    plain
}

fn has_node_modules(path: &Path) -> bool {
    path.components().any(|part| match part {
        Component::Normal(name) => name.eq_ignore_ascii_case("node_modules"),
        _ => false,
    })
}

fn data_directory(
    local_app_data: &Path,
    apple_dev: bool,
    cdp_test: bool,
) -> Result<PathBuf, LocateError> {
    if !local_app_data.is_absolute()
        || local_app_data
            .components()
            .any(|part| part == Component::ParentDir)
    {
        return Err(LocateError::UnsafePath);
    }
    let folder = if apple_dev || cdp_test {
        "apple-player-dev"
    } else {
        "apple-player"
    };
    Ok(local_app_data.join("Banana").join(folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_directory_keeps_release_dev_and_cdp_outside_webview() {
        let local = std::env::temp_dir();
        for (apple_dev, cdp_test, expected) in [
            (false, false, "apple-player"),
            (true, false, "apple-player-dev"),
            (false, true, "apple-player-dev"),
        ] {
            let data = data_directory(&local, apple_dev, cdp_test).unwrap();
            assert_eq!(data, local.join("Banana").join(expected));
            assert!(!data.starts_with(local.join("Banana/WebView2")));
        }
        for bad in [PathBuf::from("relative"), local.join("../other")] {
            assert_eq!(
                data_directory(&bad, false, false),
                Err(LocateError::UnsafePath)
            );
        }
    }

    #[test]
    fn bundled_helper_reports_missing_and_checks_resolved_paths() {
        let scratch = std::env::temp_dir().join(format!("banana-locate-{}", std::process::id()));
        fs::create_dir(&scratch).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(scratch.clone());
        let root = scratch.join("install");
        let executable = root.join("banana.exe");
        let bundle = root.join("apple-player");
        let electron = bundle.join("electron.exe");
        let app = bundle.join("app");
        let data = scratch.join("profile");
        fs::create_dir_all(&app).unwrap();
        assert_eq!(
            bundled_helper(&executable, data.clone()).unwrap_err(),
            LocateError::HelperMissing
        );
        fs::write(&electron, []).unwrap();
        let spec = bundled_helper(&executable, data.clone()).unwrap();
        assert_eq!(spec.electron_exe, resolve(&electron).unwrap());
        assert_eq!(spec.app_dir, resolve(&app).unwrap());
        assert_eq!(spec.data_dir, data);
        assert!(!data.exists());

        let resolved_root = resolve(&root).unwrap();
        let outside = scratch.join("install-other");
        let modules = bundle.join("NODE_MODULES");
        for unsafe_app in [&outside, &modules, &root] {
            fs::create_dir_all(unsafe_app).unwrap();
            assert_eq!(
                resolve_helper(&electron, unsafe_app, data.clone(), Some(&resolved_root))
                    .unwrap_err(),
                LocateError::UnsafePath
            );
        }
        assert!(resolve_helper(&electron, &modules, data, None).is_ok());
    }

    #[test]
    fn resolved_helper_paths_are_not_verbatim() {
        // Widevine's VMP check fails for an electron.exe started by a \\?\ path (castLabs VMP Lab: PLATFORM_TAMPERED for the
        // same signed build that is PLATFORM_SOFTWARE_VERIFIED by its plain path), and Apple then refuses every licence.
        let resolved = resolve(&std::env::temp_dir()).unwrap();
        assert!(
            !resolved.as_os_str().to_string_lossy().starts_with(r"\\?\"),
            "{}",
            resolved.display()
        );
        assert!(resolved.is_absolute() && resolved.is_dir());
    }

    #[test]
    fn verbatim_prefix_is_dropped_only_for_plain_drive_and_unc_paths() {
        for (given, expected) in [
            (
                r"\\?\C:\Banana\apple-player\electron.exe",
                r"C:\Banana\apple-player\electron.exe",
            ),
            (r"\\?\d:\x", r"d:\x"),
            (
                r"\\?\UNC\server\share\Banana\electron.exe",
                r"\\server\share\Banana\electron.exe",
            ),
            (r"C:\Banana\electron.exe", r"C:\Banana\electron.exe"),
            (
                r"\\?\Volume{0b1f}\Banana\electron.exe",
                r"\\?\Volume{0b1f}\Banana\electron.exe",
            ),
            (r"\\.\C:\x", r"\\.\C:\x"),
        ] {
            assert_eq!(
                without_verbatim_prefix(PathBuf::from(given)),
                PathBuf::from(expected),
                "{given}"
            );
        }
        // A path that only fits the length limit in verbatim form stays verbatim.
        let long = format!(r"\\?\C:\{}", "a".repeat(300));
        assert_eq!(
            without_verbatim_prefix(PathBuf::from(&long)),
            PathBuf::from(&long)
        );
    }

    #[test]
    #[cfg(not(feature = "apple-dev"))]
    fn default_build_cannot_start_apple() {
        assert!(!std::hint::black_box(banana_apple::APPLE_HOST_ENABLED));
        // The route gate and its pairing test live in the wiring.
        assert!(!std::hint::black_box(crate::core_thread::APPLE_ROUTE_READY));
    }
}
