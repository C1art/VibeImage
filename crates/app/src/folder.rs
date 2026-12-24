use std::{
    cmp::Ordering,
    fs,
    path::{Path, PathBuf},
};

use codec::Format;

/// The images next to the one being viewed, in Explorer's name order.
#[derive(Clone, Debug, Default)]
pub struct Folder {
    images: Vec<PathBuf>,
}

impl Folder {
    /// Lists the folder containing `path`. Slow on network drives, so call it from a worker.
    pub fn around(path: &Path) -> Self {
        let parent = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        Self::list(parent, |found| is_same_file(found, path))
    }

    /// Lists the images in a folder.
    pub fn inside(folder: &Path) -> Self {
        Self::list(folder, |_| false)
    }

    fn list(folder: &Path, is_wanted: impl Fn(&Path) -> bool) -> Self {
        let mut images: Vec<PathBuf> = fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            // The opened file belongs here even when its extension is unusual.
            .filter(|found| Format::from_path(found).is_some() || is_wanted(found))
            .collect();
        images.sort_by(|a, b| natural_order(&name(a), &name(b)));
        Self { images }
    }

    pub fn len(&self) -> usize {
        self.images.len()
    }

    pub fn get(&self, index: usize) -> Option<&Path> {
        self.images.get(index).map(PathBuf::as_path)
    }

    pub fn remove(&mut self, path: &Path) {
        self.images.retain(|image| !is_same_file(image, path));
    }

    pub fn position(&self, path: &Path) -> Option<usize> {
        self.images
            .iter()
            .position(|image| is_same_file(image, path))
    }

    /// The image `step` places away, wrapping around at the ends.
    ///
    /// `path` can also be a file that has been here, but is gone.
    pub fn neighbor(&self, path: &Path, step: isize) -> Option<&Path> {
        let position = match self.position(path) {
            Some(position) => position as isize,
            None => {
                self.images
                    .first()
                    .filter(|image| image.parent() == path.parent())?;
                let own = name(path);
                let next = self
                    .images
                    .partition_point(|image| natural_order(&name(image), &own).is_lt());
                // Its place is between two images, so the one after it is the first step.
                next as isize - isize::from(step > 0)
            }
        };
        let target = (position + step).rem_euclid(self.images.len() as isize) as usize;
        let neighbor = self.images.get(target)?;
        (!is_same_file(neighbor, path)).then_some(neighbor)
    }
}

/// Many folders hold files with equal names, such as `IMG_0001.jpg`, so the folder counts too.
fn is_same_file(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
    } else {
        a == b
    }
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
}

/// Compares numbers inside names by value, so that `2.png` comes before `10.png`.
fn natural_order(a: &str, b: &str) -> Ordering {
    let (mut rest_a, mut rest_b) = (a, b);
    loop {
        let (digits_a, digits_b) = (leading_digits(rest_a), leading_digits(rest_b));
        if !digits_a.is_empty() && !digits_b.is_empty() {
            let (value_a, value_b) = (
                digits_a.trim_start_matches('0'),
                digits_b.trim_start_matches('0'),
            );
            let order = value_a
                .len()
                .cmp(&value_b.len())
                .then_with(|| value_a.cmp(value_b));
            if order.is_ne() {
                return order;
            }
            rest_a = &rest_a[digits_a.len()..];
            rest_b = &rest_b[digits_b.len()..];
            continue;
        }
        let (mut chars_a, mut chars_b) = (rest_a.chars(), rest_b.chars());
        match (chars_a.next(), chars_b.next()) {
            (Some(x), Some(y)) if x == y => {
                rest_a = chars_a.as_str();
                rest_b = chars_b.as_str();
            }
            (x, y) if x == y => return a.cmp(b),
            (x, y) => return x.cmp(&y),
        }
    }
}

fn leading_digits(text: &str) -> &str {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_names_sort_by_value() {
        let mut names = [
            "img10",
            "img2",
            "img",
            "img002b",
            "img1",
            "a99999999999999999999",
        ];
        names.sort_by(|a, b| natural_order(a, b));
        assert_eq!(
            names,
            [
                "a99999999999999999999",
                "img",
                "img1",
                "img2",
                "img002b",
                "img10"
            ]
        );
    }

    #[test]
    fn neighbors_wrap_around_and_a_lone_image_has_none() {
        let folder = Folder {
            images: ["a.png", "b.png", "c.png"].map(PathBuf::from).to_vec(),
        };
        let neighbor = |step| folder.neighbor(Path::new("a.png"), step);
        assert_eq!(neighbor(1), Some(Path::new("b.png")));
        assert_eq!(neighbor(-1), Some(Path::new("c.png")));
        assert_eq!(neighbor(3), None);
        assert_eq!(folder.neighbor(Path::new("other/a.png"), 1), None);
    }

    #[test]
    fn browsing_goes_on_from_where_a_deleted_file_was() {
        let folder = Folder {
            images: ["a.png", "c.png"].map(PathBuf::from).to_vec(),
        };
        for (gone, step, expected) in [
            ("b.png", 1, "c.png"),
            ("b.png", -1, "a.png"),
            ("d.png", 1, "a.png"),
            ("0.png", -1, "c.png"),
        ] {
            let neighbor = folder.neighbor(Path::new(gone), step);
            assert_eq!(neighbor, Some(Path::new(expected)), "{gone} {step}");
        }
        assert_eq!(Folder::default().neighbor(Path::new("a.png"), 1), None);
    }
}
