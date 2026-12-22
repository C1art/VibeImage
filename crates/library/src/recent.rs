use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const CAPACITY: usize = 12;

/// Recently opened files, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecentFiles(Vec<PathBuf>);

impl RecentFiles {
    pub fn add(&mut self, path: &Path) {
        self.remove(path);
        self.0.insert(0, path.to_owned());
        self.0.truncate(CAPACITY);
    }

    pub fn remove(&mut self, path: &Path) {
        self.0.retain(|recent| recent != path);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn iter(&self) -> impl Iterator<Item = &Path> {
        self.0.iter().map(PathBuf::as_path)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
