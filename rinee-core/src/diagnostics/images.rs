//! Images: their attributes, and what the PDF can draw.

use rinc::Diagnostic;

use rinc::ast::{BlockKind, Document, InlineKind, each_block, each_inline};

/// The attributes an image takes, besides its `#label`.
const ATTRIBUTES: &[&str] = &["width", "height"];

/// `em` is the body text's size in points, as the PDF measures `em` sizes.
pub(super) fn check(doc: &Document, em: f32, out: &mut Vec<Diagnostic>) {
    let mut figures = std::collections::HashSet::new();
    each_block(&doc.blocks, &mut |b| {
        if let BlockKind::Figure { image, .. } = &b.kind {
            figures.insert(image.span.start);
        }
    });
    each_inline(&doc.blocks, &mut |i| {
        let InlineKind::Image { url, attrs, .. } = &i.kind else { return };
        let at = i.span.clone();
        for (key, value) in attrs {
            if !ATTRIBUTES.contains(&key.as_str()) {
                out.push(
                    Diagnostic::error(at.clone(), format!("an image has no attribute `{key}`"))
                        .help("an image takes `width`, `height` and a `#label`"),
                );
            } else if crate::pdf::length(value, em).is_none() {
                out.push(
                    Diagnostic::error(at.clone(), format!("`{key}={value}` isn't a size"))
                        .help("write a number and a unit: `%` (up to 100), `cm`, `mm`, `in`, `pt`, `em` or `px`"),
                );
            }
        }
        if !figures.contains(&at.start) {
            out.push(
                Diagnostic::error(at, "the PDF draws an image only alone in its paragraph, as a figure")
                    .help("put the image in a paragraph of its own"),
            );
        } else if remote(url) {
            out.push(
                Diagnostic::error(at, "rinee doesn't fetch images from the web")
                    .help("save the image beside the document and give its path"),
            );
        } else if crate::rin::own_path(url).is_none() {
            out.push(
                Diagnostic::error(at, "an image is a file in the document's folder")
                    .help("give its path from the document, as `assets/photo.png`: no `/` first, `..` or `:`"),
            );
        } else if !super::figure_is_drawable(url) {
            out.push(Diagnostic::error(at, "the PDF draws PNG and JPEG images").help("save the image as PNG or JPEG"));
        }
    });
}

fn remote(url: &str) -> bool {
    url.contains("://") || url.starts_with("data:")
}

/// Whether the PDF can draw the figure `url` names, as far as its address
/// shows: a file beside the document named as a PNG or JPEG.
pub fn drawable(url: &str) -> bool {
    let ext = url.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    !remote(url) && matches!(ext.as_deref(), Some("png" | "jpg" | "jpeg"))
}

#[cfg(test)]
mod tests {
    fn found(src: &str) -> Vec<String> {
        super::super::check(&rinc::analyze(src)).into_iter().map(|d| d.message).collect()
    }

    #[test]
    fn a_figure_with_valid_attributes_is_fine() {
        assert!(found("![A](a.png){width=60% #fig-a}\n\n![B](b.JPG){height=4.5cm}").is_empty());
    }

    #[test]
    fn attributes_are_checked() {
        assert_eq!(
            found("![A](a.png){widht=50%}\n\n![B](b.png){width=50}"),
            ["an image has no attribute `widht`", "`width=50` isn't a size"]
        );
    }

    #[test]
    fn a_size_too_large_to_measure_isnt_a_size() {
        let huge = format!("2{}cm", "0".repeat(38));
        assert_eq!(found(&format!("![A](a.png){{width={huge}}}")), [format!("`width={huge}` isn't a size")]);
        assert!(found(&format!("![A](a.png){{width=2{}pt}}", "0".repeat(37))).is_empty(), "large, but finite");
        let ems = format!("width=2{}em", "0".repeat(37));
        assert!(found(&format!("![A](a.png){{{ems}}}")).is_empty(), "finite at 11pt");
        assert_eq!(
            found(&format!("---\nfontsize: 24pt\n---\n![A](a.png){{{ems}}}")),
            [format!("`{ems}` isn't a size")]
        );
    }

    #[test]
    fn the_pdf_draws_local_png_and_jpeg_figures() {
        assert_eq!(
            found("Text ![a](a.png) here.\n\n![W](https://e.x/w.png)\n\n![S](s.svg)"),
            [
                "the PDF draws an image only alone in its paragraph, as a figure",
                "rinee doesn't fetch images from the web",
                "the PDF draws PNG and JPEG images",
            ]
        );
    }

    #[test]
    fn a_figure_is_a_file_in_the_documents_folder() {
        let outside = "an image is a file in the document's folder";
        assert_eq!(found("![A](/Users/me/a.png)\n\n![B](../b.png)\n\n![C](//host/share/c.png)"), [outside; 3]);
        assert!(found("![A](assets/a.png)").is_empty());
    }
}
