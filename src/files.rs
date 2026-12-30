//! Saving exports and agent settings without truncating an existing file on a failed write.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, fchown};
use std::path::Path;

/// Write beside the destination so only a complete file replaces it. A link
/// to a settings file stays a link and the target keeps its permissions.
pub fn replace(path: &Path, text: &str, new_mode: u32) -> io::Result<()> {
    let (path, original) = match path.canonicalize() {
        Ok(path) => {
            let file = OpenOptions::new().write(true).open(&path)?;
            (path, Some(file.metadata()?))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(dir)?;
            }
            (path.to_path_buf(), None)
        }
        Err(e) => return Err(e),
    };
    let part = path.with_file_name(format!(
        ".tables-{}-{}.tmp",
        std::process::id(),
        crate::app::now_ms()
    ));
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    options.mode(if original.is_some() { 0o600 } else { new_mode });
    #[cfg(not(unix))]
    let _ = new_mode;
    let mut file = options.write(true).create_new(true).open(&part)?;
    let write = || {
        // Apply the original ACL before writing, even if it was empty. A
        // shared folder can add read grants independently of the Unix mode.
        #[cfg(target_os = "macos")]
        if original.is_some() || new_mode == 0o600 {
            let acl = if original.is_some() {
                exacl::getfacl(&path, None)?
            } else {
                Vec::new()
            };
            exacl::setfacl(&[&part], &acl, None)?;
        }
        file.write_all(text.as_bytes())?;
        if let Some(original) = original {
            #[cfg(unix)]
            {
                let staged = file.metadata()?;
                if (staged.uid(), staged.gid()) != (original.uid(), original.gid()) {
                    fchown(&file, Some(original.uid()), Some(original.gid()))?;
                }
            }
            file.set_permissions(original.permissions())?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&part, &path)
    };
    write().inspect_err(|_| drop(fs::remove_file(&part)))
}
