//! ATS-friendly export: plain text, DOCX and PDF.
//!
//! Single column, standard section headings, no tables, images, text boxes
//! or multi-column layout. Only exportable claims (included and verified /
//! rewritten / user confirmed) are rendered.

use super::{ResumeContent, date_range, format_month, zip};

/// Layout blocks shared by every format.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Name(String),
    Contact(String),
    Headline(String),
    Heading(String),
    EntryTitle(String),
    EntryMeta(String),
    Paragraph(String),
    Bullet(String),
}

fn join_non_empty(parts: &[Option<String>], sep: &str) -> String {
    parts
        .iter()
        .flatten()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(sep)
}

pub fn blocks(content: &ResumeContent) -> Vec<Block> {
    let mut out = Vec::new();
    let h = &content.header;
    out.push(Block::Name(h.name.clone()));
    let mut contact = vec![h.location.clone(), h.email.clone(), h.phone.clone()];
    contact.extend(h.links.iter().cloned().map(Some));
    let contact = join_non_empty(&contact, " | ");
    if !contact.is_empty() {
        out.push(Block::Contact(contact));
    }
    if content.headline.is_exportable() {
        out.push(Block::Headline(content.headline.text.clone()));
    }

    for section in content.sections() {
        match section {
            "summary" => {
                let summary: Vec<&str> = content
                    .summary
                    .iter()
                    .filter(|c| c.is_exportable())
                    .map(|c| c.text.trim())
                    .collect();
                if !summary.is_empty() {
                    out.push(Block::Heading("Professional Summary".into()));
                    out.push(Block::Paragraph(summary.join(" ")));
                }
            }
            "skills" => {
                let groups: Vec<String> = content
                    .skills
                    .iter()
                    .filter_map(|g| {
                        let names: Vec<&str> = g.skills.iter().filter(|s| s.included).map(|s| s.name.as_str()).collect();
                        (!names.is_empty()).then(|| format!("{}: {}", g.category, names.join(", ")))
                    })
                    .collect();
                if !groups.is_empty() {
                    out.push(Block::Heading("Technical Skills".into()));
                    out.extend(groups.into_iter().map(Block::Paragraph));
                }
            }
            "experience" => {
                let experience: Vec<_> = content.experience.iter().filter(|e| e.included).collect();
                if !experience.is_empty() {
                    out.push(Block::Heading("Professional Experience".into()));
                    for e in experience {
                        out.push(Block::EntryTitle(format!("{} | {}", e.title, e.company)));
                        let dates = date_range(e.start_date, e.end_date, e.is_current);
                        let meta = join_non_empty(&[e.location.clone(), Some(dates), e.employment_type.clone()], " | ");
                        if !meta.is_empty() {
                            out.push(Block::EntryMeta(meta));
                        }
                        out.extend(e.bullets.iter().filter(|c| c.is_exportable()).map(|c| Block::Bullet(c.text.clone())));
                    }
                }
            }
            "projects" => {
                let projects: Vec<_> = content.projects.iter().filter(|p| p.included).collect();
                if !projects.is_empty() {
                    out.push(Block::Heading("Selected Projects".into()));
                    for p in projects {
                        out.push(Block::EntryTitle(join_non_empty(&[Some(p.name.clone()), p.role.clone()], " | ")));
                        let tech = (!p.technologies.is_empty()).then(|| format!("Technologies: {}", p.technologies.join(", ")));
                        let meta = join_non_empty(&[tech, p.url.clone()], " | ");
                        if !meta.is_empty() {
                            out.push(Block::EntryMeta(meta));
                        }
                        out.extend(p.bullets.iter().filter(|c| c.is_exportable()).map(|c| Block::Bullet(c.text.clone())));
                    }
                }
            }
            "education" => {
                let education: Vec<_> = content.education.iter().filter(|e| e.included).collect();
                if !education.is_empty() {
                    out.push(Block::Heading("Education".into()));
                    for e in education {
                        let degree = match (&e.degree, &e.field_of_study) {
                            (Some(d), Some(f)) => Some(format!("{d} in {f}")),
                            (Some(d), None) => Some(d.clone()),
                            (None, Some(f)) => Some(f.clone()),
                            (None, None) => None,
                        };
                        out.push(Block::EntryTitle(join_non_empty(&[degree, Some(e.institution.clone())], " | ")));
                        let meta = join_non_empty(&[Some(date_range(e.start_date, e.end_date, false)), e.grade.clone()], " | ");
                        if !meta.is_empty() {
                            out.push(Block::EntryMeta(meta));
                        }
                    }
                }
            }
            "certifications" => {
                let certs: Vec<_> = content.certifications.iter().filter(|c| c.included).collect();
                if !certs.is_empty() {
                    out.push(Block::Heading("Certifications".into()));
                    for c in certs {
                        let text = join_non_empty(&[Some(c.name.clone()), c.issuer.clone(), format_month(c.issue_date)], " | ");
                        out.push(Block::Bullet(text));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub fn to_text(content: &ResumeContent) -> String {
    let mut out = String::new();
    for block in blocks(content) {
        match block {
            Block::Name(s) => out.push_str(&format!("{}\n", s.to_uppercase())),
            Block::Contact(s) | Block::Headline(s) | Block::EntryMeta(s) | Block::Paragraph(s) => {
                out.push_str(&format!("{s}\n"))
            }
            Block::Heading(s) => out.push_str(&format!("\n{}\n", s.to_uppercase())),
            Block::EntryTitle(s) => out.push_str(&format!("\n{s}\n")),
            Block::Bullet(s) => out.push_str(&format!("- {s}\n")),
        }
    }
    out
}

/// Version of the renderers below. Bump it whenever the bytes produced for
/// the same content change (layout, fonts, HTML markup). Stored with every
/// saved artifact (Resume Store), so an old artifact is never confused with
/// a new rendering of the same content.
pub const RENDERER_VERSION: i32 = 1;
/// The single built-in template (ATS-friendly, one column).
pub const TEMPLATE_ID: &str = "ats-classic";
pub const TEMPLATE_VERSION: i32 = 1;

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Self-contained HTML rendering (no scripts, no external resources), the
/// same blocks as every other format. Saved as the `html` artifact and
/// shown in the Resume Library preview inside a sandboxed frame.
pub fn to_html(content: &ResumeContent) -> String {
    let mut body = String::new();
    let mut in_list = false;
    for block in blocks(content) {
        let is_bullet = matches!(block, Block::Bullet(_));
        if in_list && !is_bullet {
            body.push_str("</ul>\n");
            in_list = false;
        }
        match block {
            Block::Name(s) => body.push_str(&format!("<h1>{}</h1>\n", html_escape(&s))),
            Block::Contact(s) => body.push_str(&format!("<p class=\"contact\">{}</p>\n", html_escape(&s))),
            Block::Headline(s) => body.push_str(&format!("<p class=\"headline\">{}</p>\n", html_escape(&s))),
            Block::Heading(s) => body.push_str(&format!("<h2>{}</h2>\n", html_escape(&s))),
            Block::EntryTitle(s) => body.push_str(&format!("<h3>{}</h3>\n", html_escape(&s))),
            Block::EntryMeta(s) => body.push_str(&format!("<p class=\"meta\">{}</p>\n", html_escape(&s))),
            Block::Paragraph(s) => body.push_str(&format!("<p>{}</p>\n", html_escape(&s))),
            Block::Bullet(s) => {
                if !in_list {
                    body.push_str("<ul>\n");
                    in_list = true;
                }
                body.push_str(&format!("<li>{}</li>\n", html_escape(&s)));
            }
        }
    }
    if in_list {
        body.push_str("</ul>\n");
    }
    let title = html_escape(&content.header.name);
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>{title}</title>\n\
         <style>body{{font-family:Arial,Helvetica,sans-serif;max-width:780px;margin:24px auto;padding:0 16px;color:#111;line-height:1.45}}\
         h1{{font-size:24px;margin:0}}h2{{font-size:15px;text-transform:uppercase;border-bottom:1px solid #999;margin:18px 0 6px}}\
         h3{{font-size:14px;margin:10px 0 2px}}.contact,.meta{{color:#444;font-size:13px;margin:2px 0}}ul{{margin:4px 0 8px 18px;padding:0}}</style>\n\
         </head><body>\n{body}</body></html>\n"
    )
}

/// Safe ASCII file name: "Asha_Rao_Resume_Backend_Engineer.docx".
pub fn file_name(content: &ResumeContent, job_title: &str, ext: &str) -> String {
    let clean = |s: &str| {
        s.chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>()
            .split('_')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("_")
    };
    let name = clean(&content.header.name);
    let job = clean(job_title);
    let mut base = [name.as_str(), "Resume", job.as_str()]
        .iter()
        .filter(|p| !p.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("_");
    base.truncate(100);
    format!("{base}.{ext}")
}

// ---------------------------------------------------------------------------
// DOCX
// ---------------------------------------------------------------------------

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(' '),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Para<'a> {
    text: &'a str,
    bold: bool,
    /// Half-points (21 = 10.5 pt).
    size: u32,
    before: u32,
    after: u32,
    center: bool,
    rule: bool,
    hanging: bool,
}

impl Para<'_> {
    fn xml(&self) -> String {
        let mut ppr = String::new();
        if self.rule {
            ppr.push_str(r#"<w:pBdr><w:bottom w:val="single" w:sz="6" w:space="1" w:color="444444"/></w:pBdr>"#);
        }
        ppr.push_str(&format!(r#"<w:spacing w:before="{}" w:after="{}"/>"#, self.before, self.after));
        if self.hanging {
            ppr.push_str(r#"<w:ind w:left="300" w:hanging="300"/>"#);
        }
        if self.center {
            ppr.push_str(r#"<w:jc w:val="center"/>"#);
        }
        let bold = if self.bold { "<w:b/>" } else { "" };
        format!(
            r#"<w:p><w:pPr>{ppr}</w:pPr><w:r><w:rPr>{bold}<w:sz w:val="{size}"/><w:szCs w:val="{size}"/></w:rPr><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#,
            size = self.size,
            text = xml_escape(self.text)
        )
    }
}

fn docx_body(content: &ResumeContent) -> String {
    let base = Para { text: "", bold: false, size: 21, before: 0, after: 60, center: false, rule: false, hanging: false };
    let mut body = String::new();
    for block in blocks(content) {
        let p = match &block {
            Block::Name(s) => Para { text: s, bold: true, size: 36, after: 40, center: true, ..base },
            Block::Contact(s) => Para { text: s, size: 19, after: 80, center: true, ..base },
            Block::Headline(s) => Para { text: s, bold: true, size: 23, after: 120, center: true, ..base },
            Block::Heading(s) => Para { text: s, bold: true, size: 23, before: 200, after: 80, rule: true, ..base },
            Block::EntryTitle(s) => Para { text: s, bold: true, before: 120, after: 20, ..base },
            Block::EntryMeta(s) => Para { text: s, size: 19, after: 60, ..base },
            Block::Paragraph(s) => Para { text: s, ..base },
            Block::Bullet(_) => base,
        };
        if let Block::Bullet(s) = &block {
            let text = format!("• {s}");
            body.push_str(&Para { text: &text, after: 40, hanging: true, ..base }.xml());
        } else {
            body.push_str(&p.xml());
        }
    }
    body
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/></Types>"#;

const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#;

const DOCUMENT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Calibri" w:cs="Calibri"/><w:sz w:val="21"/><w:szCs w:val="21"/><w:lang w:val="en-US"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="60" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style></w:styles>"#;

pub fn to_docx(content: &ResumeContent) -> Vec<u8> {
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1000" w:right="1080" w:bottom="1000" w:left="1080" w:header="0" w:footer="0" w:gutter="0"/></w:sectPr></w:body></w:document>"#,
        docx_body(content)
    );
    let name = xml_escape(&content.header.name);
    let core = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>{name} - Resume</dc:title><dc:creator>{name}</dc:creator></cp:coreProperties>"#
    );
    zip::write(&[
        ("[Content_Types].xml", CONTENT_TYPES.as_bytes().to_vec()),
        ("_rels/.rels", ROOT_RELS.as_bytes().to_vec()),
        ("word/_rels/document.xml.rels", DOCUMENT_RELS.as_bytes().to_vec()),
        ("word/document.xml", document.into_bytes()),
        ("word/styles.xml", STYLES.as_bytes().to_vec()),
        ("docProps/core.xml", core.into_bytes()),
    ])
}

// ---------------------------------------------------------------------------
// PDF
// ---------------------------------------------------------------------------

/// Helvetica glyph widths (1/1000 em) for ASCII 32..=126.
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, //
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, //
    278, 278, 584, 584, 584, 556, 1015, //
    667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611,
    722, 667, 944, 667, 667, 611, //
    278, 278, 278, 469, 556, 333, //
    556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278,
    556, 500, 722, 500, 500, 500, //
    334, 260, 334, 584,
];

const HELVETICA_BOLD: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, //
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, //
    333, 333, 584, 584, 584, 611, 975, //
    722, 722, 722, 722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611,
    722, 667, 944, 667, 667, 611, //
    333, 278, 333, 584, 556, 333, //
    556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333,
    611, 556, 778, 556, 556, 500, //
    389, 280, 389, 584,
];

/// Map a character to WinAnsiEncoding; unsupported characters become '?'.
fn win_ansi(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        '\u{a0}'..='\u{ff}' => c as u32 as u8,
        '€' => 0x80,
        '‚' => 0x82,
        '„' => 0x84,
        '…' => 0x85,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '™' => 0x99,
        '\t' | '\n' | '\r' => b' ',
        _ => b'?',
    }
}

fn glyph_width(b: u8, bold: bool) -> u16 {
    let table = if bold { &HELVETICA_BOLD } else { &HELVETICA };
    match b {
        32..=126 => table[(b - 32) as usize],
        0x95 => 350,
        0x96 => 556,
        0x97 | 0x85 => 1000,
        0x91 | 0x92 => if bold { 278 } else { 222 },
        0x93 | 0x94 => if bold { 500 } else { 333 },
        _ => if bold { 611 } else { 556 },
    }
}

fn text_width(text: &str, bold: bool, size: f32) -> f32 {
    text.chars().map(|c| f32::from(glyph_width(win_ansi(c), bold))).sum::<f32>() * size / 1000.0
}

fn wrap(text: &str, bold: bool, size: f32, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() { word.to_string() } else { format!("{current} {word}") };
        if current.is_empty() || text_width(&candidate, bold, size) <= width {
            current = candidate;
        } else {
            lines.push(std::mem::take(&mut current));
            current = word.to_string();
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// PDF literal string bytes: WinAnsi, with (, ) and \ escaped and
/// non-ASCII bytes as octal escapes.
fn pdf_string(text: &str) -> Vec<u8> {
    let mut out = vec![b'('];
    for c in text.chars() {
        let b = win_ansi(c);
        match b {
            b'(' | b')' | b'\\' => {
                out.push(b'\\');
                out.push(b);
            }
            32..=126 => out.push(b),
            _ => out.extend_from_slice(format!("\\{b:03o}").as_bytes()),
        }
    }
    out.push(b')');
    out
}

const PAGE_W: f32 = 595.0;
const PAGE_H: f32 = 842.0;
const MARGIN: f32 = 54.0;

struct PdfLayout {
    pages: Vec<Vec<u8>>,
    current: Vec<u8>,
    y: f32,
}

impl PdfLayout {
    fn new() -> Self {
        Self { pages: Vec::new(), current: Vec::new(), y: PAGE_H - MARGIN }
    }

    fn ensure(&mut self, height: f32) {
        if self.y - height < MARGIN {
            self.pages.push(std::mem::take(&mut self.current));
            self.y = PAGE_H - MARGIN;
        }
    }

    fn text_at(&mut self, x: f32, text: &str, bold: bool, size: f32, gray: bool) {
        let font = if bold { "F2" } else { "F1" };
        let color = if gray { "0.3 g" } else { "0 g" };
        self.current.extend_from_slice(format!("BT {color} /{font} {size} Tf 1 0 0 1 {x:.2} {:.2} Tm ", self.y).as_bytes());
        self.current.extend_from_slice(&pdf_string(text));
        self.current.extend_from_slice(b" Tj ET\n");
    }

    #[allow(clippy::too_many_arguments)]
    fn paragraph(&mut self, text: &str, bold: bool, size: f32, indent: f32, center: bool, gray: bool, before: f32) {
        let width = PAGE_W - 2.0 * MARGIN - indent;
        let leading = size * 1.3;
        self.y -= before;
        for line in wrap(text, bold, size, width) {
            self.ensure(leading);
            self.y -= leading;
            let x = if center {
                (PAGE_W - text_width(&line, bold, size)) / 2.0
            } else {
                MARGIN + indent
            };
            self.text_at(x, &line, bold, size, gray);
        }
    }

    fn rule(&mut self) {
        self.y -= 3.0;
        self.current.extend_from_slice(
            format!("0.5 w 0.3 G {MARGIN:.2} {y:.2} m {x2:.2} {y:.2} l S\n", y = self.y, x2 = PAGE_W - MARGIN).as_bytes(),
        );
        self.y -= 4.0;
    }

    fn finish(mut self) -> Vec<Vec<u8>> {
        if !self.current.is_empty() || self.pages.is_empty() {
            self.pages.push(self.current);
        }
        self.pages
    }
}

pub fn to_pdf(content: &ResumeContent) -> Vec<u8> {
    let mut layout = PdfLayout::new();
    for block in blocks(content) {
        match block {
            Block::Name(s) => layout.paragraph(&s, true, 18.0, 0.0, true, false, 0.0),
            Block::Contact(s) => layout.paragraph(&s, false, 9.0, 0.0, true, true, 2.0),
            Block::Headline(s) => layout.paragraph(&s, true, 11.0, 0.0, true, false, 4.0),
            Block::Heading(s) => {
                layout.ensure(40.0);
                layout.paragraph(&s.to_uppercase(), true, 11.0, 0.0, false, false, 10.0);
                layout.rule();
            }
            Block::EntryTitle(s) => {
                layout.ensure(30.0);
                layout.paragraph(&s, true, 10.5, 0.0, false, false, 5.0);
            }
            Block::EntryMeta(s) => layout.paragraph(&s, false, 9.0, 0.0, false, true, 0.0),
            Block::Paragraph(s) => layout.paragraph(&s, false, 10.0, 0.0, false, false, 1.0),
            Block::Bullet(s) => {
                let size = 10.0;
                let leading = size * 1.3;
                let lines = wrap(&s, false, size, PAGE_W - 2.0 * MARGIN - 12.0);
                layout.y -= 1.0;
                for (i, line) in lines.iter().enumerate() {
                    layout.ensure(leading);
                    layout.y -= leading;
                    if i == 0 {
                        layout.text_at(MARGIN + 2.0, "•", false, size, false);
                    }
                    layout.text_at(MARGIN + 12.0, line, false, size, false);
                }
            }
        }
    }
    let pages = layout.finish();

    // Objects: 1 catalog, 2 pages, 3 Helvetica, 4 Helvetica-Bold, 5 info,
    // then (content, page) pairs.
    let mut objects: Vec<Vec<u8>> = Vec::new();
    let page_ids: Vec<usize> = (0..pages.len()).map(|i| 7 + i * 2).collect();
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    let kids = page_ids.iter().map(|id| format!("{id} 0 R")).collect::<Vec<_>>().join(" ");
    objects.push(format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()).into_bytes());
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_vec());
    let mut info = b"<< /Title ".to_vec();
    info.extend_from_slice(&pdf_string(&format!("{} - Resume", content.header.name)));
    info.extend_from_slice(b" /Producer (Personal Job Search OS) >>");
    objects.push(info);
    for (i, stream) in pages.iter().enumerate() {
        let mut obj = format!("<< /Length {} >>\nstream\n", stream.len()).into_bytes();
        obj.extend_from_slice(stream);
        obj.extend_from_slice(b"\nendstream");
        objects.push(obj);
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
                6 + i * 2
            )
            .into_bytes(),
        );
    }

    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(obj);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resume::{
        ClaimStatus, generate::base_content, jd::JdProfile, profile::fixtures::sample_profile, story::rules_story,
    };

    fn content() -> ResumeContent {
        let p = sample_profile();
        let jd = JdProfile { required_skills: vec!["Rust".into()], ..Default::default() };
        let mut c = base_content(&p, &jd, &rules_story(&jd, &p));
        // An unsupported statement must never be exported.
        let mut bad = c.experience[0].bullets[0].clone();
        bad.text = "Invented 99% revenue growth".into();
        bad.status = ClaimStatus::Unsupported;
        bad.included = true;
        c.experience[0].bullets.push(bad);
        let mut pending = c.experience[0].bullets[0].clone();
        pending.text = "Pending confirmation statement".into();
        pending.status = ClaimStatus::NeedsConfirmation;
        c.experience[0].bullets.push(pending);
        c
    }

    #[test]
    fn blocks_follow_ats_section_order() {
        let b = blocks(&content());
        let headings: Vec<&str> = b
            .iter()
            .filter_map(|b| if let Block::Heading(h) = b { Some(h.as_str()) } else { None })
            .collect();
        assert_eq!(
            headings,
            vec!["Professional Summary", "Technical Skills", "Professional Experience", "Selected Projects", "Education", "Certifications"]
        );
        assert!(b.contains(&Block::EntryTitle("Senior Software Engineer | PayCo".into())));
        assert!(b.iter().any(|b| matches!(b, Block::EntryMeta(m) if m.contains("Apr 2021 – Present"))));
    }

    #[test]
    fn custom_section_order_is_respected_and_omitted_sections_are_not_rendered() {
        let mut c = content();
        c.section_order = vec!["experience".into(), "skills".into(), "education".into()];
        let headings: Vec<String> = blocks(&c)
            .into_iter()
            .filter_map(|b| if let Block::Heading(h) = b { Some(h) } else { None })
            .collect();
        assert_eq!(headings, vec!["Professional Experience", "Technical Skills", "Education"]);
    }

    #[test]
    fn text_export_excludes_non_final_claims() {
        let text = to_text(&content());
        assert!(text.starts_with("ASHA RAO\n"));
        assert!(text.contains("- Reduced p99 latency of the ledger service by 40%"));
        assert!(!text.contains("Invented"));
        assert!(!text.contains("Pending confirmation"));
    }

    #[test]
    fn docx_is_a_valid_package() {
        let docx = to_docx(&content());
        let document = String::from_utf8(zip::read_file(&docx, "word/document.xml").unwrap()).unwrap();
        assert!(document.contains("Asha Rao"));
        assert!(document.contains("• Reduced p99 latency of the ledger service by 40%"));
        assert!(!document.contains("Invented"));
        assert!(!document.contains("<w:tbl>"), "no tables in the ATS template");
        for part in ["[Content_Types].xml", "_rels/.rels", "word/_rels/document.xml.rels", "word/styles.xml", "docProps/core.xml"] {
            assert!(zip::read_file(&docx, part).is_ok(), "{part}");
        }
    }

    #[test]
    fn pdf_has_valid_structure() {
        let pdf = to_pdf(&content());
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("(Asha Rao) Tj"));
        assert!(!text.contains("Invented"));
        let startxref: usize = text.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        assert_eq!(&pdf[startxref..startxref + 4], b"xref");
        // En dash is WinAnsi 0x96 → octal escape.
        assert!(text.contains("\\226"));
    }

    #[test]
    fn long_text_wraps_and_paginates() {
        let mut c = content();
        for _ in 0..60 {
            let mut extra = c.experience[0].bullets[0].clone();
            extra.text = "Reduced p99 latency of the ledger service by 40% ".repeat(3);
            c.experience[0].bullets.push(extra);
        }
        let pdf = String::from_utf8_lossy(&to_pdf(&c)).to_string();
        let count: usize = pdf.split("/Count ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
        assert!(count > 1, "multiple pages expected, got {count}");
        assert!(wrap(&"word ".repeat(200), false, 10.0, 200.0).len() > 5);
        assert_eq!(pdf_string("a(b)\\"), b"(a\\(b\\)\\\\)".to_vec());
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name(&content(), "Senior Backend Engineer (Rust/Go)", "pdf"), "Asha_Rao_Resume_Senior_Backend_Engineer_Rust_Go.pdf");
    }
}
