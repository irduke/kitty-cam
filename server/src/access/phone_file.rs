//! Keeps the paired phones on disk.

use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use super::phone::Phone;

pub struct PhoneFile {
    directory: PathBuf,
}

impl PhoneFile {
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
        Ok(Self {
            directory: directory.to_owned(),
        })
    }

    /// The saved phones, or none if nothing was ever saved.
    pub fn load(&self) -> io::Result<Vec<Phone>> {
        let path = self.path();
        let saved = match fs::read(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(vec![]),
            saved => saved?,
        };
        serde_json::from_slice(&saved).map_err(|error| {
            let path = path.display();
            let message = format!("The paired phones in {path} are damaged: {error}");
            io::Error::new(ErrorKind::InvalidData, message)
        })
    }

    /// Replaces the saved phones. After an error or a power cut, either the old or the new
    /// ones are there in full.
    pub fn save(&self, phones: &[Phone]) -> io::Result<()> {
        let unfinished = self.directory.join("phones.json.new");
        let mut file = create_private(&unfinished)?;
        file.write_all(&serde_json::to_vec(phones)?)?;
        file.sync_all()?;
        fs::rename(&unfinished, self.path())?;
        File::open(&self.directory)?.sync_all()
    }

    fn path(&self) -> PathBuf {
        self.directory.join("phones.json")
    }
}

/// Creates a file that only its owner can open, in place of any that a power cut left behind.
fn create_private(path: &Path) -> io::Result<File> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn damaged_files_are_an_error_that_names_the_file() {
        let directory = TempDir::new().unwrap();
        let file = PhoneFile::in_directory(directory.path()).unwrap();
        for damaged in ["", "{", "[{}]"] {
            fs::write(file.path(), damaged).unwrap();
            let error = file.load().err().expect(damaged).to_string();
            assert!(error.contains("phones.json"), "{error}");
        }
    }

    #[test]
    fn a_save_that_was_cut_short_changes_nothing_and_can_be_repeated() {
        let directory = TempDir::new().unwrap();
        let file = PhoneFile::in_directory(directory.path()).unwrap();
        fs::write(directory.path().join("phones.json.new"), "[{").unwrap();
        assert!(file.load().unwrap().is_empty());
        file.save(&[]).unwrap();
        assert!(file.load().unwrap().is_empty());
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }
}
