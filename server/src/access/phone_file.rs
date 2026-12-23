//! Keeps the paired phones on disk.

use std::{
    io::{self, ErrorKind},
    path::Path,
};

use super::phone::Phone;
use crate::private_files::PrivateFiles;

const NAME: &str = "phones.json";

pub struct PhoneFile {
    files: PrivateFiles,
}

impl PhoneFile {
    /// Uses `directory`, which is created if needed.
    pub fn in_directory(directory: &Path) -> io::Result<Self> {
        let files = PrivateFiles::in_directory(directory)?;
        Ok(Self { files })
    }

    /// The saved phones, or none if nothing was ever saved.
    pub fn load(&self) -> io::Result<Vec<Phone>> {
        let Some(saved) = self.files.read(NAME)? else {
            return Ok(vec![]);
        };
        serde_json::from_slice(&saved).map_err(|error| {
            let message = format!("The paired phones in {NAME} are damaged: {error}");
            io::Error::new(ErrorKind::InvalidData, message)
        })
    }

    /// Replaces the saved phones, all or nothing.
    pub fn save(&self, phones: &[Phone]) -> io::Result<()> {
        self.files.write(NAME, &serde_json::to_vec(phones)?)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn damaged_files_are_an_error_that_names_the_file() {
        let directory = TempDir::new().unwrap();
        let file = PhoneFile::in_directory(directory.path()).unwrap();
        for damaged in ["", "{", "[{}]"] {
            fs::write(directory.path().join(NAME), damaged).unwrap();
            let error = file.load().err().expect(damaged).to_string();
            assert!(error.contains(NAME), "{error}");
        }
    }
}
