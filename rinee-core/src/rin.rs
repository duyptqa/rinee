//! Local files as Rin addresses them.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Images larger than this are neither shown nor exported.
pub const MAX_IMAGE_BYTES: u64 = 25 * 1024 * 1024;

/// `path`, a file's path, as an address Rin reads: `%`, whitespace,
/// parentheses and angle brackets percent-encoded, which an address can't
/// hold as they are.
pub fn address(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if c.is_whitespace() || "%()<>".contains(c) {
            let mut buf = [0; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The path of the file a local address names: its `%xx` escapes decoded,
/// undoing [`address`].
pub fn local_path(url: &str) -> String {
    let b = url.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
        if b[i] == b'%'
            && let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| url.to_owned())
}

/// The path, relative to the document's folder, of the file of its own a
/// local address names, decoded as [`local_path`]: `None` unless the path
/// stays in that folder. It can't start with `/` or `\`, go up with `..`
/// or name a drive or a stream with `:`, so a document shows and exports
/// only files it comes with, and never reaches a network share.
pub fn own_path(url: &str) -> Option<String> {
    let path = local_path(url);
    let inside = !path.is_empty()
        && !path.starts_with(['/', '\\'])
        && !path.contains(':')
        && path.split(['/', '\\']).all(|part| part != "..");
    inside.then_some(path)
}

/// The bytes of the image file `path`, read no further than
/// [`MAX_IMAGE_BYTES`]: an error if it holds more.
pub fn read_image(path: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(format!("{} is too large", path.display()));
    }
    Ok(bytes)
}

/// The file of its own that a document in `root` names by the local
/// address `url` (see [`own_path`]). Its links are read one at a time and
/// none is followed out of the folder: one that leads out of it, or names
/// an absolute path, a drive or a share, is refused before anything there
/// is touched, as is anything but a file.
pub fn own_file(root: &Path, url: &str) -> Result<PathBuf, String> {
    let outside = || format!("{url} is not a file in the document's folder");
    let rel = own_path(url).ok_or_else(outside)?;
    let shown = root.join(&rel);
    let root = fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let parts = |p: &Path| p.components().rev().map(|c| PathBuf::from(c.as_os_str())).collect::<Vec<_>>();
    // What is left to walk, its next part last.
    let mut left = parts(Path::new(&rel));
    let mut path = root.clone();
    let mut links = 0;
    while let Some(part) = left.pop() {
        match part.components().next() {
            Some(Component::Normal(name)) => path.push(name),
            Some(Component::ParentDir) => _ = path.pop(),
            Some(Component::CurDir) | None => continue,
            Some(Component::RootDir | Component::Prefix(_)) => return Err(outside()),
        }
        if !path.starts_with(&root) {
            return Err(outside());
        }
        let meta = fs::symlink_metadata(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("{} was not found", shown.display()),
            _ => format!("{}: {e}", shown.display()),
        })?;
        if meta.file_type().is_symlink() {
            links += 1;
            let target = fs::read_link(&path).map_err(|e| format!("{}: {e}", shown.display()))?;
            if links > 32 || target.has_root() || target.components().any(|c| matches!(c, Component::Prefix(_))) {
                return Err(outside());
            }
            path.pop();
            left.extend(parts(&target));
        }
    }
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        return Err(outside());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {

    use super::*;
    use rinc::ast::{BlockKind, InlineKind};

    #[test]
    fn paths_and_addresses() {
        assert_eq!(address("my pics/a (1)<2>%.png"), "my%20pics/a%20%281%29%3C2%3E%25.png");
        assert_eq!(local_path("my%20pics/a%20%281%29%3C2%3E%25.png"), "my pics/a (1)<2>%.png");
        assert_eq!(address("日本 語.png"), "日本%20語.png");
        assert_eq!(local_path("%E4%B8%96 100% %zz"), "世 100% %zz");
        // An address made of a path reads back as an image of that path.
        let analysis = rinc::analyze(format!("![]({})", address("a (b).png")));
        let doc = analysis.document();
        let BlockKind::Figure { image, .. } = &doc.blocks[0].kind else { panic!("{doc:?}") };
        assert!(matches!(&image.kind, InlineKind::Image { url, .. } if local_path(url) == "a (b).png"));
    }

    #[test]
    fn own_paths_stay_in_the_documents_folder() {
        for url in ["a.png", "assets/a%20b.png", "./a.png", "a..b/c.png", "assets\\a.png"] {
            assert!(own_path(url).is_some(), "{url}");
        }
        let outside = [
            "",
            "/Users/me/a.png",
            "../a.png",
            "assets/../../a.png",
            "%2E%2E/a.png",
            "a\\..\\..\\b.png",
            "//host/share/a.png",
            "\\\\host\\share\\a.png",
            "%5C%5Chost/share/a.png",
            "C:\\a.png",
            "C:a.png",
            "file:///a.png",
            "a.png:stream",
        ];
        for url in outside {
            assert_eq!(own_path(url), None, "{url}");
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rinee-rin-{name}-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn own_files_are_in_the_documents_folder() {
        let d = temp_dir("own");
        fs::create_dir_all(d.join("doc/assets")).unwrap();
        fs::write(d.join("secret.png"), "outside").unwrap();
        fs::write(d.join("doc/assets/a.png"), "inside").unwrap();
        let root = d.join("doc");
        assert!(own_file(&root, "assets/a.png").unwrap().ends_with("doc/assets/a.png"));
        let missing = own_file(&root, "missing.png").unwrap_err();
        assert!(missing.ends_with("missing.png was not found"), "{missing}");
        let abs = d.join("secret.png");
        for url in ["../secret.png", "assets/../../secret.png", abs.to_str().unwrap(), "//host/share/a.png"] {
            let err = own_file(&root, url).unwrap_err();
            assert!(err.ends_with("is not a file in the document's folder"), "{url}: {err}");
        }
        fs::remove_dir_all(d).ok();
    }

    #[test]
    fn images_are_read_up_to_the_limit() {
        let d = temp_dir("big-image");
        let p = d.join("a.png");
        let f = fs::File::create(&p).unwrap();
        f.set_len(MAX_IMAGE_BYTES).unwrap();
        assert_eq!(read_image(&p).unwrap().len() as u64, MAX_IMAGE_BYTES);
        f.set_len(MAX_IMAGE_BYTES + 1).unwrap();
        let err = read_image(&p).unwrap_err();
        assert!(err.ends_with("a.png is too large"), "{err}");
        fs::remove_dir_all(d).ok();
    }

    #[cfg(unix)]
    #[test]
    fn links_out_of_the_documents_folder_are_not_followed() {
        let d = temp_dir("own-links");
        fs::create_dir_all(d.join("doc/assets")).unwrap();
        fs::write(d.join("secret.png"), "outside").unwrap();
        fs::write(d.join("doc/assets/a.png"), "inside").unwrap();
        let root = d.join("doc");
        std::os::unix::fs::symlink("assets/a.png", root.join("in.png")).unwrap();
        std::os::unix::fs::symlink("../secret.png", root.join("out.png")).unwrap();
        std::os::unix::fs::symlink("/dev/zero", root.join("zero.png")).unwrap();
        std::os::unix::fs::symlink("..", root.join("up")).unwrap();
        assert!(own_file(&root, "in.png").unwrap().ends_with("doc/assets/a.png"));
        // Refused by what the link says, before anything it names is touched.
        std::os::unix::fs::symlink("//host/share/a.png", root.join("share.png")).unwrap();
        std::os::unix::fs::symlink("/no/such/folder/a.png", root.join("absolute.png")).unwrap();
        std::os::unix::fs::symlink("loop.png", root.join("loop.png")).unwrap();
        for url in ["out.png", "zero.png", "up/secret.png", "assets", "share.png", "absolute.png", "loop.png"] {
            let err = own_file(&root, url).unwrap_err();
            assert!(err.ends_with("is not a file in the document's folder"), "{url}: {err}");
        }
        fs::remove_dir_all(d).ok();
    }
}
