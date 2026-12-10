//! An invisible text layer (render mode 3) over an image-only page — what OCR writes over a scan.
//!
//! The words must extract, in order, while the page draws exactly as before. Poppler's `pdftotext` agrees
//! (checked by hand on 2026-12-10; the Scanner crate's cross-reader check covers it).

use pdf_oxide::document::PdfDocument;
use pdf_oxide::editor::DocumentEditor;
use pdf_oxide::elements::{FontSpec, TextContent, TextStyle};
use pdf_oxide::geometry::Rect;

/// One page with nothing but a filled grey box: no text, no font resources (a scan's stand-in).
fn image_only_page() -> Vec<u8> {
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
    let content = b"0.6 g\n20 20 260 160 re f";
    let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    stream.extend_from_slice(content);
    stream.extend_from_slice(b"\nendstream");
    object(&mut pdf, &stream);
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

fn invisible(text: &str, x: f32, baseline: f32, size: f32, scaling: f32) -> TextContent {
    let style = TextStyle {
        invisible: true,
        horizontal_scaling: Some(scaling),
        ..TextStyle::default()
    };
    TextContent::new(text, Rect::new(x, baseline, 50.0, size), FontSpec::helvetica(size), style)
}

#[test]
fn invisible_words_extract_in_order_over_an_image_only_page() {
    let mut editor = DocumentEditor::from_bytes(image_only_page()).expect("open");
    let mut page = editor.get_page(0).expect("page");
    // One run per line: separate runs on one line extract glued together ("Invoicetotal").
    page.add_text(invisible("Invoice total", 40.0, 120.0, 18.0, 92.0));
    page.add_text(invisible("paid", 40.0, 80.0, 18.0, 110.0));
    editor.save_page(page).expect("save_page");
    let bytes = editor.save_to_bytes().expect("save");

    let doc = PdfDocument::from_bytes(bytes.clone()).expect("reopen");
    let text = doc.extract_text(0).expect("text");
    let words: Vec<&str> = text.split_whitespace().collect();
    assert_eq!(words, ["Invoice", "total", "paid"], "{text:?}");

    #[cfg(feature = "rendering")]
    {
        use pdf_oxide::rendering::{render_page, RenderOptions};
        let before = PdfDocument::from_bytes(image_only_page()).expect("source");
        let options = RenderOptions::default();
        let a = render_page(&before, 0, &options).expect("render source");
        let b = render_page(&doc, 0, &options).expect("render layered");
        assert_eq!(a.data, b.data, "an invisible layer must not change a single pixel");
    }
}
