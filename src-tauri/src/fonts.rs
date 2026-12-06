//! The font family a PDF's front matter names, found for rinpdf (which
//! finds no fonts itself): in the `fonts` folder beside the document, then
//! among the fonts installed on this computer.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use rinee_core::pdf::Family;

/// The faces of `family` in `root`'s `fonts` folder, if any are there;
/// otherwise those installed.
pub fn find(root: &Path, family: &str) -> Option<Family> {
    if let Some(found) = Family::find(family, read(own_fonts(root))) {
        return Some(found);
    }
    // Files named for the family first, which spares reading all the rest
    // unless the family is incomplete without them.
    let key = squash(family);
    let (named, rest): (Vec<PathBuf>, Vec<PathBuf>) = installed_dirs()
        .iter()
        .flat_map(|dir| font_files(dir))
        .partition(|p| p.file_stem().is_some_and(|s| squash(&s.to_string_lossy()).contains(&key)));
    let found = Family::find(family, read(named.clone()));
    let complete = found.as_ref().is_some_and(|f| f.bold.is_some() && f.italic.is_some() && f.bold_italic.is_some());
    if complete { found } else { Family::find(family, read(named.into_iter().chain(rest))).or(found) }
}

/// As [`find`], remembered for the editor, which asks for each formula it
/// shows: a family that isn't found costs a read of every installed font.
/// One added later is found once rinee starts again.
pub fn remembered(root: &Path, family: &str) -> Option<Family> {
    type Found = HashMap<(PathBuf, String), Option<Family>>;
    static FOUND: LazyLock<Mutex<Found>> = LazyLock::new(Mutex::default);
    // Held while looking, so the formulas waiting for a family wait for one
    // look.
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    found.entry((root.to_path_buf(), family.to_owned())).or_insert_with(|| find(root, family)).clone()
}

/// A name's letters and digits, lowercase, for comparing it with a file's.
fn squash(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// The most bytes of a font read: more than the largest installed, Apple
/// Color Emoji at 190 MB.
const MAX_FONT_BYTES: u64 = 256 << 20;

/// The files at `paths`, read one at a time as they are needed: only
/// files, so a font linked to a device such as /dev/zero, or a pipe, isn't
/// read without end, and none larger than [`MAX_FONT_BYTES`].
fn read(paths: impl IntoIterator<Item = PathBuf>) -> impl Iterator<Item = Arc<Vec<u8>>> {
    paths
        .into_iter()
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX_FONT_BYTES))
        .filter_map(|p| {
            // No further than the limit, should the file grow.
            let mut bytes = Vec::new();
            std::fs::File::open(p).and_then(|f| f.take(MAX_FONT_BYTES + 1).read_to_end(&mut bytes)).ok()?;
            (bytes.len() as u64 <= MAX_FONT_BYTES).then(|| Arc::new(bytes))
        })
}

/// The fonts in `root`'s `fonts` folder, as [`font_files`] finds them but
/// with no link followed, the folder's own included: a document's folder
/// lends only fonts it holds, as one link could lead anywhere, and many to
/// one large font would have it read again and again.
fn own_fonts(root: &Path) -> Vec<PathBuf> {
    let dir = root.join("fonts");
    let mut out = Vec::new();
    if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        walk(&dir, 0, false, &mut out);
    }
    out
}

/// The TrueType and OpenType fonts and collections in `dir` and the
/// folders in it, in order. Links to fonts are kept, as macOS installs
/// some, but no linked folder is walked: a few links to a folder holding
/// them would have the walk read it more times than it could.
fn font_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk(dir, 0, true, &mut out);
    out
}

/// The fonts in `dir` and the folders in it, as [`font_files`] finds them;
/// links to fonts only if `links`.
fn walk(dir: &Path, depth: usize, links: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<(PathBuf, std::fs::FileType)> =
        entries.filter_map(Result::ok).filter_map(|e| Some((e.path(), e.file_type().ok()?))).collect();
    entries.sort_by(|(p, _), (q, _)| p.cmp(q));
    for (path, kind) in entries {
        if kind.is_dir() {
            if depth < 6 {
                walk(&path, depth + 1, links, out);
            }
        } else if (links || !kind.is_symlink())
            && path
                .extension()
                .is_some_and(|e| matches!(e.to_ascii_lowercase().to_str(), Some("ttf" | "otf" | "ttc" | "otc")))
        {
            out.push(path);
        }
    }
}

/// Where this system keeps the fonts installed: the user's, then everyone's.
fn installed_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut dirs = Vec::new();
    if cfg!(target_os = "macos") {
        dirs.extend(home.map(|h| h.join("Library/Fonts")));
        dirs.extend(["/Library/Fonts", "/System/Library/Fonts", "/System/Library/AssetsV2"].map(PathBuf::from));
    } else if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        dirs.extend(local.map(|l| l.join("Microsoft/Windows/Fonts")));
        let windir = std::env::var_os("WINDIR").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
        dirs.push(windir.join("Fonts"));
    } else {
        dirs.extend(home.iter().flat_map(|h| [h.join(".local/share/fonts"), h.join(".fonts")]));
        dirs.extend(["/usr/local/share/fonts", "/usr/share/fonts"].map(PathBuf::from));
    }
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_family_in_the_documents_fonts_folder_first() {
        let root = std::env::temp_dir().join(format!("rinee-fonts-{}", std::process::id()));
        std::fs::create_dir_all(root.join("fonts/more")).unwrap();
        let mono = include_bytes!("../../rinpdf/fonts/NotoSansMono-Regular.ttf");
        std::fs::write(root.join("fonts/more/Mono.TTF"), mono).unwrap();
        let family = find(&root, "noto sans mono").unwrap();
        assert_eq!(family.regular.map(|f| f.data.len()), Some(mono.len()));
        std::fs::remove_dir_all(root).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_font_linked_to_a_device_is_not_read() {
        let root = std::env::temp_dir().join(format!("rinee-fonts-device-{}", std::process::id()));
        std::fs::create_dir_all(root.join("fonts")).unwrap();
        // Read first, in name order: without end, were it read.
        std::os::unix::fs::symlink("/dev/zero", root.join("fonts/A.ttf")).unwrap();
        let mono = include_bytes!("../../rinpdf/fonts/NotoSansMono-Regular.ttf");
        std::fs::write(root.join("fonts/Mono.ttf"), mono).unwrap();
        let family = find(&root, "noto sans mono").unwrap();
        assert_eq!(family.regular.map(|f| f.data.len()), Some(mono.len()));
        std::fs::remove_dir_all(root).ok();
    }

    #[cfg(unix)]
    #[test]
    fn walks_into_no_linked_folders() {
        let fonts = std::env::temp_dir().join(format!("rinee-fonts-loops-{}", std::process::id()));
        std::fs::create_dir_all(&fonts).unwrap();
        std::fs::write(fonts.join("Mono.ttf"), b"x").unwrap();
        // Were they followed, the font would be found 1,093 times.
        for n in 0..3 {
            std::os::unix::fs::symlink(".", fonts.join(format!("loop{n}"))).unwrap();
        }
        assert_eq!(font_files(&fonts), [fonts.join("Mono.ttf")]);
        std::fs::remove_dir_all(fonts).ok();
    }

    #[cfg(unix)]
    #[test]
    fn a_documents_folder_lends_no_linked_fonts() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("rinee-fonts-own-{}", std::process::id()));
        let (fonts, elsewhere) = (root.join("doc/fonts"), root.join("elsewhere"));
        std::fs::create_dir_all(&fonts).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("Large.ttf"), b"x").unwrap();
        std::fs::write(fonts.join("Own.ttf"), b"x").unwrap();
        for n in 0..3 {
            symlink(elsewhere.join("Large.ttf"), fonts.join(format!("Copy{n}.ttf"))).unwrap();
        }
        assert_eq!(own_fonts(&root.join("doc")), [fonts.join("Own.ttf")]);
        // Nor a fonts folder that is a link.
        std::fs::create_dir_all(root.join("other")).unwrap();
        symlink(&elsewhere, root.join("other/fonts")).unwrap();
        assert_eq!(own_fonts(&root.join("other")), Vec::<PathBuf>::new());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn reads_no_font_larger_than_the_largest_installed() {
        let dir = std::env::temp_dir().join(format!("rinee-fonts-large-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (large, small) = (dir.join("Large.ttf"), dir.join("Small.ttf"));
        // Its size set, not written.
        std::fs::File::create(&large).unwrap().set_len(MAX_FONT_BYTES + 1).unwrap();
        std::fs::write(&small, b"x").unwrap();
        assert_eq!(read([large, small]).map(|f| f.len()).collect::<Vec<_>>(), [1]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn names_compare_by_their_letters() {
        assert_eq!(squash("Helvetica Neue"), "helveticaneue");
        assert!(squash("HelveticaNeue-Bold").contains(&squash("Helvetica Neue")));
    }
}
