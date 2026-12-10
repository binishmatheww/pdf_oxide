//! Normal appearance streams (/AP /N) for the mark-up annotations this writer makes without one:
//! highlight, underline, strike-out, squiggly, ink, sticky note and free text.
//!
//! Readers that know a subtype draw it themselves, but an annotation without /AP is drawn by nothing
//! else: strict viewers show nothing, and a flattener (which bakes /AP into the page) cannot flatten it.
//! Built from the annotation's own finished dictionary, so whatever the builder wrote is what is drawn.

use crate::object::Object;
use std::collections::HashMap;

fn numbers(obj: Option<&Object>) -> Vec<f64> {
    match obj {
        Some(Object::Array(items)) => items
            .iter()
            .filter_map(|o| match o {
                Object::Real(f) => Some(*f),
                Object::Integer(i) => Some(*i as f64),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn colour(dict: &HashMap<String, Object>, default: [f64; 3]) -> [f64; 3] {
    match numbers(dict.get("C")).as_slice() {
        [r, g, b] => [*r, *g, *b],
        [grey] => [*grey; 3],
        _ => default,
    }
}

/// A literal PDF string in WinAnsi: characters outside Latin-1 become '?'.
fn literal(text: &str) -> String {
    let mut out = String::from("(");
    for ch in text.chars() {
        match ch {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(ch);
            },
            c if (c as u32) < 0x20 => {},
            c if (c as u32) < 0x80 => out.push(c),
            c if (c as u32) <= 0xFF => out.push_str(&format!("\\{:03o}", c as u32)),
            _ => out.push('?'),
        }
    }
    out.push(')');
    out
}

/// The /AP dictionary for `dict` (a finished annotation dictionary), or `None` for a subtype this
/// does not draw or a dictionary without the geometry it needs.
pub(crate) fn appearance_for(dict: &HashMap<String, Object>) -> Option<Object> {
    let subtype = match dict.get("Subtype") {
        Some(Object::Name(n)) => n.as_str(),
        _ => return None,
    };
    let rect = numbers(dict.get("Rect"));
    let [x1, y1, x2, y2] = <[f64; 4]>::try_from(rect.as_slice()).ok()?;
    let (left, bottom, right, top) = (x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2));
    let mut resources: HashMap<String, Object> = HashMap::new();
    let mut ops = String::new();

    // Quads as [TL, TR, BL, BR] (x, y) each; a markup without /QuadPoints covers its /Rect.
    let quads = || -> Vec<[f64; 8]> {
        let q = numbers(dict.get("QuadPoints"));
        if q.len() >= 8 {
            q.chunks_exact(8)
                .map(|c| <[f64; 8]>::try_from(c).unwrap_or_default())
                .collect()
        } else {
            vec![[left, top, right, top, left, bottom, right, bottom]]
        }
    };

    match subtype {
        "Highlight" => {
            let [r, g, b] = colour(dict, [1.0, 1.0, 0.0]);
            let mut gs = HashMap::new();
            gs.insert("Type".to_string(), Object::Name("ExtGState".to_string()));
            gs.insert("BM".to_string(), Object::Name("Multiply".to_string()));
            let mut ext = HashMap::new();
            ext.insert("GS0".to_string(), Object::Dictionary(gs));
            resources.insert("ExtGState".to_string(), Object::Dictionary(ext));
            ops.push_str(&format!("/GS0 gs {r:.3} {g:.3} {b:.3} rg\n"));
            for q in quads() {
                ops.push_str(&format!(
                    "{:.2} {:.2} m {:.2} {:.2} l {:.2} {:.2} l {:.2} {:.2} l h f\n",
                    q[0], q[1], q[2], q[3], q[6], q[7], q[4], q[5]
                ));
            }
        },
        "Underline" | "StrikeOut" | "Squiggly" => {
            let [r, g, b] = colour(dict, [0.0, 0.0, 0.0]);
            ops.push_str(&format!("{r:.3} {g:.3} {b:.3} RG\n"));
            for q in quads() {
                let height = (q[1] - q[5]).abs().max(1.0);
                let width = (height / 14.0).max(0.5);
                let (y_left, y_right) = match subtype {
                    "StrikeOut" => ((q[1] + q[5]) / 2.0, (q[3] + q[7]) / 2.0),
                    _ => (q[5] + height * 0.08, q[7] + height * 0.08),
                };
                ops.push_str(&format!(
                    "{width:.2} w {:.2} {y_left:.2} m {:.2} {y_right:.2} l S\n",
                    q[4], q[6]
                ));
            }
        },
        "Ink" => {
            let [r, g, b] = colour(dict, [0.0, 0.0, 0.0]);
            let width = match dict.get("BS") {
                Some(Object::Dictionary(bs)) => {
                    numbers(Some(&Object::Array(bs.get("W").cloned().into_iter().collect())))
                        .first()
                        .copied()
                        .unwrap_or(1.0)
                },
                _ => 1.0,
            };
            ops.push_str(&format!("{r:.3} {g:.3} {b:.3} RG {width:.2} w 1 J 1 j\n"));
            let strokes = match dict.get("InkList") {
                Some(Object::Array(list)) => {
                    list.iter().map(|s| numbers(Some(s))).collect::<Vec<_>>()
                },
                _ => return None,
            };
            for stroke in strokes {
                let points: Vec<&[f64]> = stroke.chunks_exact(2).collect();
                let Some(first) = points.first() else {
                    continue;
                };
                ops.push_str(&format!("{:.2} {:.2} m", first[0], first[1]));
                for p in points.iter().skip(1) {
                    ops.push_str(&format!(" {:.2} {:.2} l", p[0], p[1]));
                }
                if points.len() == 1 {
                    ops.push_str(&format!(" {:.2} {:.2} l", first[0], first[1]));
                }
                ops.push_str(" S\n");
            }
        },
        "Text" => {
            // A folded note: the colour behind three ruled lines.
            let [r, g, b] = colour(dict, [1.0, 0.85, 0.0]);
            let (w, h) = (right - left, top - bottom);
            ops.push_str(&format!(
                "{r:.3} {g:.3} {b:.3} rg 0 0 0 RG 0.6 w {:.2} {:.2} {:.2} {:.2} re B\n",
                left + 0.5,
                bottom + 0.5,
                w - 1.0,
                h - 1.0
            ));
            for i in 1..=3 {
                let y = top - h * (0.25 * i as f64);
                ops.push_str(&format!(
                    "{:.2} {y:.2} m {:.2} {y:.2} l S\n",
                    left + w * 0.2,
                    right - w * 0.2
                ));
            }
        },
        "FreeText" => {
            let mut helv = HashMap::new();
            helv.insert("Type".to_string(), Object::Name("Font".to_string()));
            helv.insert("Subtype".to_string(), Object::Name("Type1".to_string()));
            helv.insert("BaseFont".to_string(), Object::Name("Helvetica".to_string()));
            helv.insert("Encoding".to_string(), Object::Name("WinAnsiEncoding".to_string()));
            let mut fonts = HashMap::new();
            fonts.insert("Helv".to_string(), Object::Dictionary(helv));
            resources.insert("Font".to_string(), Object::Dictionary(fonts));
            let text = match dict.get("Contents") {
                Some(Object::String(bytes)) => String::from_utf8_lossy(bytes).into_owned(),
                _ => String::new(),
            };
            let size = 12.0;
            ops.push_str(&format!(
                "q {:.2} {:.2} {:.2} {:.2} re W n BT /Helv {size} Tf 0 g\n",
                left,
                bottom,
                right - left,
                top - bottom
            ));
            ops.push_str(&format!("{:.2} {:.2} Td {:.1} TL\n", left + 2.0, top - size, size * 1.2));
            for (i, line) in text.lines().enumerate() {
                if i > 0 {
                    ops.push_str("T* ");
                }
                ops.push_str(&format!("{} Tj\n", literal(line)));
            }
            ops.push_str("ET Q\n");
        },
        _ => return None,
    }

    let mut stream = HashMap::new();
    stream.insert("Type".to_string(), Object::Name("XObject".to_string()));
    stream.insert("Subtype".to_string(), Object::Name("Form".to_string()));
    stream.insert(
        "BBox".to_string(),
        Object::Array(vec![
            Object::Real(left),
            Object::Real(bottom),
            Object::Real(right),
            Object::Real(top),
        ]),
    );
    stream.insert("Resources".to_string(), Object::Dictionary(resources));
    stream.insert("Length".to_string(), Object::Integer(ops.len() as i64));
    let mut ap = HashMap::new();
    ap.insert(
        "N".to_string(),
        Object::Stream {
            dict: stream,
            data: bytes::Bytes::from(ops.into_bytes()),
        },
    );
    Some(Object::Dictionary(ap))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(entries: &[(&str, Object)]) -> HashMap<String, Object> {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    fn rect() -> Object {
        Object::Array(
            [10.0, 20.0, 110.0, 40.0]
                .iter()
                .map(|f| Object::Real(*f))
                .collect(),
        )
    }

    fn content(ap: Object) -> String {
        let Object::Dictionary(ap) = ap else {
            panic!("ap")
        };
        let Some(Object::Stream { data, .. }) = ap.get("N") else {
            panic!("N")
        };
        String::from_utf8(data.to_vec()).unwrap()
    }

    #[test]
    fn each_markup_subtype_gets_a_drawing() {
        for (subtype, needle) in [
            ("Highlight", " f"),
            ("Underline", " S"),
            ("StrikeOut", " S"),
            ("Text", " re B"),
            ("FreeText", "(hi) Tj"),
        ] {
            let d = dict(&[
                ("Subtype", Object::Name(subtype.to_string())),
                ("Rect", rect()),
                ("Contents", Object::String(b"hi".to_vec())),
            ]);
            let drawn = content(appearance_for(&d).unwrap_or_else(|| panic!("{subtype}")));
            assert!(drawn.contains(needle), "{subtype}: {drawn}");
        }
        let ink = dict(&[
            ("Subtype", Object::Name("Ink".to_string())),
            ("Rect", rect()),
            (
                "InkList",
                Object::Array(vec![Object::Array(
                    [20.0, 25.0, 50.0, 35.0]
                        .iter()
                        .map(|f| Object::Real(*f))
                        .collect(),
                )]),
            ),
        ]);
        assert!(content(appearance_for(&ink).unwrap()).contains("20.00 25.00 m 50.00 35.00 l S"));
        assert!(appearance_for(&dict(&[
            ("Subtype", Object::Name("Link".to_string())),
            ("Rect", rect())
        ]))
        .is_none());
    }

    #[test]
    fn free_text_escapes_and_folds_non_latin() {
        assert_eq!(literal("a(b)\\ é 漢"), "(a\\(b\\)\\\\ \\351 ?)");
    }
}
