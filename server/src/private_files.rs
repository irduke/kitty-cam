//! Files that hold secrets, which only this program's user may open.

use std::{
    fs::{self, DirBuilder, File, OpenOptions, Permissions},
    io::{self, ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

/// A directory of private files.
#[derive(Clone)]
pub struct PrivateFiles {
    directory: PathBuf,
}

impl PrivateFiles {
    /// Uses `directory`, which is created if needed.
    pub fn in_directory(directory: &Path) -> io::Result<Self> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)
            .map_err(|error| {
                let message = format!("Cannot create {}: {error}", directory.display());
                io::Error::new(error.kind(), message)
            })?;
        // It may have existed already.
        fs::set_permissions(directory, Permissions::from_mode(0o700))?;
        Ok(Self {
            directory: directory.to_owned(),
        })
    }

    /// The contents of a file, if it exists.
    pub fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.directory.join(name)) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            contents => contents.map(Some),
        }
    }

    /// Creates or replaces a file. After an error or a power cut, either the old or the new
    /// contents are there in full.
    pub fn write(&self, name: &str, contents: &[u8]) -> io::Result<()> {
        let unfinished = self.directory.join(format!("{name}.new"));
        let mut file = create_private(&unfinished)?;
        file.write_all(contents)?;
        file.sync_all()?;
        fs::rename(&unfinished, self.directory.join(name))?;
        File::open(&self.directory)?.sync_all()
    }

    /// Removes a file that may not exist. After a power cut, it stays gone.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        unless_missing(fs::remove_file(self.directory.join(name)))?;
        File::open(&self.directory)?.sync_all()
    }

    /// Like `write`, for what is not worth waiting for the disk: after a power cut, the file may be
    /// incomplete.
    pub fn add(&self, name: &str, contents: &[u8]) -> io::Result<()> {
        let unfinished = self.directory.join(format!("{name}.new"));
        let added = create_private(&unfinished).and_then(|mut file| {
            file.write_all(contents)?;
            fs::rename(&unfinished, self.directory.join(name))
        });
        if added.is_err() {
            // On a full disk, what was started would keep the space.
            let _ = fs::remove_file(&unfinished);
        }
        added
    }
}

/// Creates a file in place of any that a power cut left behind.
fn create_private(path: &Path) -> io::Result<File> {
    unless_missing(fs::remove_file(path))?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// Makes removing something that does not exist a success.
pub fn unless_missing(removed: io::Result<()>) -> io::Result<()> {
    match removed {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    use tempfile::TempDir;

    use super::*;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn only_the_owner_can_open_them() {
        let home = TempDir::new().unwrap();
        let directory = home.path().join("deep/down");
        let files = PrivateFiles::in_directory(&directory).unwrap();
        files.write("key", b"secret").unwrap();
        assert_eq!(mode(&directory), 0o700);
        assert_eq!(mode(&directory.join("key")), 0o600);
    }

    #[test]
    fn a_directory_that_was_open_to_others_is_closed() {
        let home = TempDir::new().unwrap();
        fs::set_permissions(home.path(), fs::Permissions::from_mode(0o755)).unwrap();
        PrivateFiles::in_directory(home.path()).unwrap();
        assert_eq!(mode(home.path()), 0o700);
    }

    #[test]
    fn files_are_replaced_whole() {
        let home = TempDir::new().unwrap();
        let files = PrivateFiles::in_directory(home.path()).unwrap();
        assert_eq!(files.read("key").unwrap(), None);
        fs::write(home.path().join("key.new"), "cut short by a power cu").unwrap();
        for contents in [&b"a long first version"[..], b"short"] {
            files.write("key", contents).unwrap();
            assert_eq!(files.read("key").unwrap().as_deref(), Some(contents));
        }
        assert_eq!(home.path().read_dir().unwrap().count(), 1);
    }

    /// Runs itself again in a shell that lets no file grow beyond one block, so that a write stops
    /// halfway: by killing the program, as a power cut would, or else with an error.
    #[test]
    fn a_file_that_cannot_be_written_whole_never_gets_its_name() {
        const DIRECTORY: &str = "KITTYCAM_TEST_SMALL_FILES";
        const NAME: &str =
            "private_files::tests::a_file_that_cannot_be_written_whole_never_gets_its_name";
        if let Some(directory) = std::env::var_os(DIRECTORY) {
            let files = PrivateFiles::in_directory(Path::new(&directory)).unwrap();
            files.add("picture", &[0; 10_000]).unwrap_err();
            return;
        }
        for (ignoring_the_signal, left) in [("", &["picture.new"][..]), ("trap '' XFSZ;", &[])] {
            let home = TempDir::new().unwrap();
            let script =
                format!(r#"ulimit -c 0; ulimit -f 1; {ignoring_the_signal} exec "$0" "$@""#);
            let run = Command::new("sh")
                .args(["-c", &script])
                .arg(std::env::current_exe().unwrap())
                .args(["--exact", NAME])
                .env(DIRECTORY, home.path())
                .output()
                .unwrap();

            let killed = ignoring_the_signal.is_empty();
            assert_eq!(run.status.success(), !killed, "{run:?}");
            let names: Vec<_> = fs::read_dir(home.path())
                .unwrap()
                .map(|file| file.unwrap().file_name())
                .collect();
            assert_eq!(names, left);
        }
    }
}
