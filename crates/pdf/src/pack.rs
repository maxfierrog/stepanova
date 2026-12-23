//! # Pack Module
//!
//! PDFs made for the tests of what reads them.

/* IMPLEMENTATIONS */

/// A PDF of `pages` Letter pages, each with a filled square.
pub fn letter(pages: usize) -> Vec<u8> {
    sheets(pages, (612, 792))
}

/// A PDF of `pages` pages of `size` points, each with a filled square.
pub fn sheets(pages: usize, size: (u32, u32)) -> Vec<u8> {
    document(pages, size, "", &[])
}

/// A PDF of `pages` pages of `size` points, each with a filled square,
/// with `catalog` added to its catalog and `extra` objects numbered
/// from just after the pages.
pub fn document(
    pages: usize,
    size: (u32, u32),
    catalog: &str,
    extra: &[&str],
) -> Vec<u8> {
    let (w, h) = size;
    let content = "0 g 100 100 200 200 re f";
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"),
        String::new(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let kids: Vec<String> = (0..pages)
        .map(|n| {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] \
                 /Contents 3 0 R >>"
            ));
            format!("{} 0 R", 4 + n)
        })
        .collect();
    objects[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {pages} >>",
        kids.join(" ")
    );
    objects.extend(
        extra
            .iter()
            .map(|o| (*o).to_owned()),
    );
    file(&objects)
}

/// A one-page Letter PDF drawing `content`, with Helvetica as `/F1`.
pub fn page(content: &str) -> Vec<u8> {
    sheet(content, "")
}

/// As [`page`], with `extra` added to the page's dictionary.
pub fn sheet(content: &str, extra: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R \
             {extra} >>"
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    file(&objects)
}

/// A Letter PDF with one page per item of `contents`, each drawn with
/// Helvetica as `/F1`.
pub fn pages(contents: &[&str]) -> Vec<u8> {
    let kids: Vec<String> = (0..contents.len())
        .map(|n| format!("{} 0 R", 4 + 2 * n))
        .collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            contents.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    contents
        .iter()
        .enumerate()
        .for_each(|(n, content)| {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
                5 + 2 * n
            ));
            objects.push(format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ));
        });
    file(&objects)
}

/// As [`pages`], each of `texts` set line by line down its page.
pub fn printed(texts: &[&str]) -> Vec<u8> {
    let drawn = |text: &&str| {
        let lines: String = text
            .lines()
            .map(|line| format!("({line}) Tj 0 -16 Td "))
            .collect();
        format!("BT /F1 12 Tf 72 700 Td {lines}ET")
    };
    let drawn: Vec<String> = texts.iter().map(drawn).collect();
    let drawn: Vec<&str> = drawn
        .iter()
        .map(String::as_str)
        .collect();
    pages(&drawn)
}

/// A PDF whose first page says `text`, and whose second is made to be
/// drawn for ever: a form of ten forms, each of ten others, and so on.
pub fn swelling(text: &str) -> Vec<u8> {
    let stream = |head: &str, drawn: &str| {
        let size = drawn.len();
        format!("<< {head} /Length {size} >>\nstream\n{drawn}\nendstream")
    };
    let page = |n: usize| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
             /Resources << /Font << /F1 7 0 R >> \
             /XObject << /X 8 0 R >> >> /Contents {n} 0 R >>"
        )
    };
    let form = |n: usize| {
        let next = format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 9 9] \
             /Resources << /XObject << /X {} 0 R >> >>",
            9 + n
        );
        stream(&next, &"/X Do ".repeat(10))
    };
    let objects: Vec<String> = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_owned(),
        page(5),
        page(6),
        stream(
            "",
            &format!("BT /F1 3 Tf 72 700 Td ({text}) Tj ET"),
        ),
        stream("", "/X Do"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ]
    .into_iter()
    .chain((0..12).map(form))
    .collect();
    file(&objects)
}

/// A PDF of one page made to be drawn for ever: filled with a pattern whose
/// ten marks are filled with another, and so on.
pub fn patterned() -> Vec<u8> {
    let stream = |head: &str, drawn: &str| {
        let size = drawn.len();
        format!("<< {head} /Length {size} >>\nstream\n{drawn}\nendstream")
    };
    let held = |n: usize| format!("/Resources << /Pattern << /P {n} 0 R >> >>");
    let tile = |n: usize| {
        let head = format!(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 \
             /BBox [0 0 9 9] /XStep 9 /YStep 9 {}",
            held(6 + n)
        );
        let marks = "0 0 9 9 re f ".repeat(10);
        stream(&head, &format!("/Pattern cs /P scn {marks}"))
    };
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] {} \
         /Contents 4 0 R >>",
        held(5)
    );
    let objects: Vec<String> = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        page,
        stream("", "/Pattern cs /P scn 0 0 600 700 re f"),
    ]
    .into_iter()
    .chain((0..12).map(tile))
    .collect();
    file(&objects)
}

/// A PDF file of `objects`, numbered from 1, the first its catalog.
fn file(objects: &[String]) -> Vec<u8> {
    let mut body = b"%PDF-1.4\n".to_vec();
    let offsets: Vec<usize> = objects
        .iter()
        .enumerate()
        .map(|(n, object)| {
            let at = body.len();
            let text = format!("{} 0 obj\n{object}\nendobj\n", n + 1);
            body.extend(text.as_bytes());
            at
        })
        .collect();
    let xref = body.len();
    let count = objects.len() + 1;
    let mut table = format!("xref\n0 {count}\n0000000000 65535 f \n");
    offsets
        .iter()
        .for_each(|at| table.push_str(&format!("{at:010} 00000 n \n")));
    let trailer = format!("<< /Size {count} /Root 1 0 R >>");
    table.push_str(&format!(
        "trailer\n{trailer}\nstartxref\n{xref}\n%%EOF\n"
    ));
    body.extend(table.as_bytes());
    body
}
