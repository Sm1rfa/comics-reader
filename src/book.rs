//! Opening comic archives: fixed-layout / image EPUBs and CBZ (zip) files.

use image::RgbImage;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use zip::ZipArchive;

pub struct Comic {
    zip: ZipArchive<BufReader<File>>,
    /// lower-cased entry name -> real entry name
    names: HashMap<String, String>,
    pub pages: Vec<String>,
}

pub fn extension(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub fn is_candidate(p: &Path) -> bool {
    matches!(extension(p).as_str(), "epub" | "cbz")
}

fn is_image_name(n: &str) -> bool {
    let l = n.to_ascii_lowercase();
    [".jpg", ".jpeg", ".png", ".gif", ".webp"].iter().any(|e| l.ends_with(e))
}

impl Comic {
    pub fn open(path: &Path) -> Result<Comic, String> {
        let f = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let zip = ZipArchive::new(BufReader::new(f)).map_err(|e| format!("Not a zip/epub: {e}"))?;
        let names: HashMap<String, String> =
            zip.file_names().map(|n| (n.to_lowercase(), n.to_string())).collect();
        let mut c = Comic { zip, names, pages: Vec::new() };
        c.pages = if c.names.contains_key("meta-inf/container.xml") {
            c.epub_pages()?
        } else {
            c.image_entries()
        };
        if c.pages.is_empty() {
            return Err("No comic pages (images) found in this book".into());
        }
        Ok(c)
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn read(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let real = self
            .names
            .get(&name.to_lowercase())
            .cloned()
            .ok_or_else(|| format!("Missing file in archive: {name}"))?;
        let mut f = self.zip.by_name(&real).map_err(|e| e.to_string())?;
        let mut v = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut v).map_err(|e| e.to_string())?;
        Ok(v)
    }

    fn read_string(&mut self, name: &str) -> Result<String, String> {
        Ok(String::from_utf8_lossy(&self.read(name)?).into_owned())
    }

    fn image_entries(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .names
            .values()
            .filter(|n| is_image_name(n) && !n.starts_with("__MACOSX"))
            .cloned()
            .collect();
        v.sort_by(|a, b| natural_cmp(a, b));
        v
    }

    fn epub_pages(&mut self) -> Result<Vec<String>, String> {
        let opf = self.parse_opf()?;
        let opf_dir = parent_dir(&opf.path);
        let mut pages = Vec::new();
        for idref in &opf.spine {
            let Some((href, mt)) = opf.manifest.get(idref) else { continue };
            let full = resolve(&opf_dir, href);
            if mt.starts_with("image/") {
                pages.push(full);
            } else if let Ok(doc) = self.read_string(&full) {
                if let Some(src) = first_image_ref(&doc) {
                    pages.push(resolve(&parent_dir(&full), &src));
                }
            }
        }
        if pages.is_empty() {
            let mut imgs: Vec<String> = opf
                .manifest
                .values()
                .filter(|(_, mt)| mt.starts_with("image/"))
                .map(|(h, _)| resolve(&opf_dir, h))
                .collect();
            imgs.sort_by(|a, b| natural_cmp(a, b));
            pages = imgs;
        }
        pages.dedup();
        Ok(pages)
    }

    fn parse_opf(&mut self) -> Result<Opf, String> {
        let container = self.read_string("META-INF/container.xml")?;
        let doc = parse_xml(&container)?;
        let path = doc
            .descendants()
            .find(|n| n.tag_name().name() == "rootfile")
            .and_then(|n| n.attribute("full-path"))
            .ok_or("EPUB has no rootfile")?
            .to_string();
        let xml = self.read_string(&path)?;
        let doc = parse_xml(&xml)?;
        let mut manifest = HashMap::new();
        let mut spine = Vec::new();
        for n in doc.descendants() {
            match n.tag_name().name() {
                "item" => {
                    if let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) {
                        let mt = n.attribute("media-type").unwrap_or("").to_string();
                        manifest.insert(id.to_string(), (href.to_string(), mt));
                    }
                }
                "itemref" => {
                    if let Some(id) = n.attribute("idref") {
                        spine.push(id.to_string());
                    }
                }
                _ => {}
            }
        }
        Ok(Opf { path, manifest, spine })
    }

    pub fn decode_page(&mut self, i: usize) -> Result<RgbImage, String> {
        let name = self.pages.get(i).cloned().ok_or("Page out of range")?;
        let bytes = self.read(&name)?;
        image::load_from_memory(&bytes)
            .map(|im| im.to_rgb8())
            .map_err(|e| format!("{name}: {e}"))
    }
}

struct Opf {
    path: String,
    manifest: HashMap<String, (String, String)>,
    spine: Vec<String>,
}

fn parse_xml(s: &str) -> Result<roxmltree::Document<'_>, String> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    roxmltree::Document::parse_with_options(s, opts).map_err(|e| e.to_string())
}

/// Decide quickly whether a file looks like a comic (mostly images) rather than a text book.
pub fn probe(path: &Path) -> bool {
    if extension(path) != "epub" {
        return Comic::open(path).is_ok();
    }
    let Ok(f) = File::open(path) else { return false };
    let Ok(zip) = ZipArchive::new(BufReader::new(f)) else { return false };
    let names: HashMap<String, String> =
        zip.file_names().map(|n| (n.to_lowercase(), n.to_string())).collect();
    let mut c = Comic { zip, names, pages: Vec::new() };
    let Ok(opf) = c.parse_opf() else { return false };
    let images = opf.manifest.values().filter(|(_, mt)| mt.starts_with("image/")).count();
    let spine = opf.spine.len();
    spine > 0 && images * 10 >= spine * 7
}

fn parent_dir(p: &str) -> String {
    match p.rfind('/') {
        Some(i) => p[..=i].to_string(),
        None => String::new(),
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Join a relative href onto a directory inside the archive, normalising `.` and `..`.
fn resolve(dir: &str, href: &str) -> String {
    let href = href.split(['#', '?']).next().unwrap_or("");
    let href = percent_decode(href);
    let joined = if href.starts_with('/') { href[1..].to_string() } else { format!("{dir}{href}") };
    let mut parts: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// Find the first `<img src>` or SVG `<image xlink:href>` in an XHTML page.
fn first_image_ref(doc: &str) -> Option<String> {
    let low = doc.to_ascii_lowercase();
    let img = low.find("<img");
    let svg = low.find("<image");
    let (start, attr) = match (img, svg) {
        (Some(a), Some(b)) if b < a => (b, "href="),
        (Some(a), _) => (a, "src="),
        (None, Some(b)) => (b, "href="),
        (None, None) => return None,
    };
    let end = low[start..].find('>').map(|e| start + e)?;
    let tag = &low[start..end];
    let mut from = 0;
    while let Some(p) = tag[from..].find(attr) {
        let at = from + p;
        // make sure we matched a whole attribute name (e.g. not "data-src=")
        let prev = tag[..at].chars().last().unwrap_or(' ');
        if prev.is_whitespace() || prev == ':' {
            let vstart = start + at + attr.len();
            let quote = doc[vstart..].chars().next()?;
            if quote == '"' || quote == '\'' {
                let rest = &doc[vstart + 1..];
                let close = rest.find(quote)?;
                return Some(rest[..close].to_string());
            }
        }
        from = at + attr.len();
    }
    None
}

/// "Dog Man 2" < "Dog Man 10"
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(|c| c.is_ascii_digit()) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(|c| c.is_ascii_digit()) {
                    nb.push(c);
                    bi.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then(ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves_paths() {
        assert_eq!(resolve("OEBPS/text/", "../img/a%20b.jpg"), "OEBPS/img/a b.jpg");
        assert_eq!(resolve("", "0 - 0000.jpg"), "0 - 0000.jpg");
    }
    #[test]
    fn finds_images() {
        assert_eq!(first_image_ref(r#"<div><img src="1 - 0001.jpg" alt="x"/></div>"#).unwrap(), "1 - 0001.jpg");
        assert_eq!(
            first_image_ref(r#"<svg><image width="1" xlink:href="../i/p.png"/></svg>"#).unwrap(),
            "../i/p.png"
        );
    }
    #[test]
    fn natural() {
        assert_eq!(natural_cmp("p2.jpg", "p10.jpg"), Ordering::Less);
    }
}
