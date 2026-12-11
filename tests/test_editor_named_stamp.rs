//! A stamp an application can find again: named (/NM), drawn from a picture with transparency, then
//! read back, moved and removed across saves — what a placed signature needs.

use pdf_oxide::document::PdfDocument;
use pdf_oxide::editor::DocumentEditor;
use pdf_oxide::geometry::Rect;
use pdf_oxide::writer::{ImageData, StampAnnotation, StampType};

/// One blank 300×200 page.
fn blank_page() -> Vec<u8> {
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = vec![0usize];
    let mut object = |pdf: &mut Vec<u8>, body: &[u8]| {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", offsets.len() - 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };
    object(&mut pdf, b"<< /Type /Catalog /Pages 2 0 R >>");
    object(&mut pdf, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    object(
        &mut pdf,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << >> >>",
    );
    object(&mut pdf, b"<< /Length 0 >>\nstream\n\nendstream");
    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f\r\n", offsets.len()).as_bytes());
    for off in &offsets[1..] {
        pdf.extend_from_slice(format!("{:010} 00000 n\r\n", off).as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            offsets.len(),
            xref
        )
        .as_bytes(),
    );
    pdf
}

/// A 40×20 picture: an opaque red block in the middle, transparent around it (a signature's shape).
fn picture() -> ImageData {
    let img = image::RgbaImage::from_fn(40, 20, |x, y| {
        if (10..30).contains(&x) && (5..15).contains(&y) {
            image::Rgba([220, 0, 0, 255])
        } else {
            image::Rgba([0, 0, 0, 0])
        }
    });
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("png");
    ImageData::from_png(&png).expect("image data")
}

/// The colour at (x, y) points from the top left of the page, rendered at 72 dpi.
#[cfg(feature = "rendering")]
fn pixel(pdf: &[u8], x: u32, y: u32) -> [u8; 3] {
    use pdf_oxide::rendering::{render_page, ImageFormat, RenderOptions};
    let doc = PdfDocument::from_bytes(pdf.to_vec()).expect("open");
    let mut options = RenderOptions::with_dpi(72);
    options.format = ImageFormat::RawRgba8;
    let page = render_page(&doc, 0, &options).expect("render");
    let i = ((y * page.width + x) * 4) as usize;
    [page.data[i], page.data[i + 1], page.data[i + 2]]
}

fn named(pdf: &[u8], name: &str) -> Option<Rect> {
    let mut editor = DocumentEditor::from_bytes(pdf.to_vec()).expect("open");
    let page = editor.get_page(0).expect("page");
    page.annotations()
        .iter()
        .find(|a| a.name().as_deref() == Some(name))
        .map(|a| a.rect())
}

#[test]
fn a_named_picture_stamp_is_found_moved_and_removed_after_reopening() {
    // Place it: 80×40 pt at (20, 120) from the bottom left, i.e. the page's upper left.
    let mut editor = DocumentEditor::from_bytes(blank_page()).expect("open");
    let mut page = editor.get_page(0).expect("page");
    let stamp = StampAnnotation::new(
        Rect::new(20.0, 120.0, 80.0, 40.0),
        StampType::Custom("Signature".into()),
    )
    .with_name("ksig-0001")
    .with_image(picture());
    page.add_annotation(stamp);
    editor.save_page(page).expect("save_page");
    let placed = editor.save_to_bytes().expect("save");

    let rect = named(&placed, "ksig-0001").expect("found by name after reopening");
    assert!(
        (rect.x - 20.0).abs() < 0.01
            && (rect.y - 120.0).abs() < 0.01
            && (rect.width - 80.0).abs() < 0.01,
        "{rect:?}"
    );
    #[cfg(feature = "rendering")]
    {
        // The red middle is drawn at the stamp's centre (60, 60 from the top); its transparent edge is not.
        assert_eq!(pixel(&placed, 60, 60), [220, 0, 0], "picture drawn");
        assert_eq!(pixel(&placed, 25, 45), [255, 255, 255], "transparent edge shows the page");
    }

    // Move it, in a later session: to the lower right, twice the size.
    let mut editor = DocumentEditor::from_bytes(placed.clone()).expect("reopen");
    let mut page = editor.get_page(0).expect("page");
    let index = page
        .annotations()
        .iter()
        .position(|a| a.name().as_deref() == Some("ksig-0001"))
        .expect("named");
    page.annotation_mut(index)
        .expect("annotation")
        .set_rect(Rect::new(120.0, 10.0, 160.0, 80.0));
    editor.save_page(page).expect("save_page");
    let moved = editor.save_to_bytes().expect("save");

    let rect = named(&moved, "ksig-0001").expect("still found by name");
    assert!(
        (rect.x - 120.0).abs() < 0.01
            && (rect.y - 10.0).abs() < 0.01
            && (rect.width - 160.0).abs() < 0.01,
        "{rect:?}"
    );
    let count = DocumentEditor::from_bytes(moved.clone())
        .unwrap()
        .get_page(0)
        .unwrap()
        .annotations()
        .len();
    assert_eq!(count, 1, "moved, not copied");
    #[cfg(feature = "rendering")]
    {
        assert_eq!(pixel(&moved, 60, 60), [255, 255, 255], "gone from the old place");
        assert_eq!(pixel(&moved, 200, 150), [220, 0, 0], "drawn at the new place, scaled");
    }

    // Remove it.
    let mut editor = DocumentEditor::from_bytes(moved).expect("reopen");
    let mut page = editor.get_page(0).expect("page");
    let index = page
        .annotations()
        .iter()
        .position(|a| a.name().as_deref() == Some("ksig-0001"))
        .expect("named");
    page.remove_annotation(index);
    editor.save_page(page).expect("save_page");
    let removed = editor.save_to_bytes().expect("save");
    assert_eq!(named(&removed, "ksig-0001"), None);
    #[cfg(feature = "rendering")]
    assert_eq!(pixel(&removed, 200, 150), [255, 255, 255], "nothing drawn");
}
