//! The process's own look (`ui.brand: { file: <brand file> }` in the workflow file): the name, the accent colour and the
//! logo the pages wear, kept in a file of their own. rlt knows nothing of whose look it is; a process that belongs to
//! someone brings theirs, and without a `brand:` the pages keep rlt's own.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::workflow::runner::format::{BrandRef, BrandSpec};

/// The largest logo file served.
const MAX_LOGO: u64 = 512 * 1024;
/// The image kinds a logo may be, by extension.
const KINDS: [(&str, &str); 5] = [("png", "image/png"), ("svg", "image/svg+xml"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("webp", "image/webp")];

/// Whether `c` is `#rgb` or `#rrggbb` (it goes into the page's style, so nothing else is let through).
pub fn is_colour(c: &str) -> bool {
    c.strip_prefix('#').is_some_and(|h| matches!(h.len(), 3 | 6) && h.chars().all(|x| x.is_ascii_hexdigit()))
}

/// The brand file named by `r` (relative to the workflow file's folder `home`), read, with the folder it sits in.
pub fn load(home: &Path, r: &BrandRef) -> Result<(BrandSpec, PathBuf), String> {
    let file = home.join(&r.file);
    let text = std::fs::read_to_string(&file).map_err(|e| format!("ui.brand file `{}`: {e}", r.file))?;
    let spec = serde_yaml::from_str(&text).map_err(|e| format!("ui.brand file `{}`: {e}", r.file))?;
    Ok((spec, file.parent().map(Path::to_path_buf).unwrap_or_else(|| home.to_path_buf())))
}

/// What is wrong with a brand file: it does not read, a colour is no hex colour, a logo is no image or is missing.
pub fn problems(home: &Path, r: &BrandRef) -> Vec<String> {
    let (b, dir) = match load(home, r) {
        Ok(got) => got,
        Err(e) => return vec![e],
    };
    let mut out = spec_problems(&b);
    if let Some(l) = b.logo.as_deref().filter(|_| out.is_empty()) {
        if logo_file(&dir, l).is_none() {
            out.push(format!("ui.brand logo `{l}`: no such file below the brand file's folder, or over 512 KB"));
        }
    }
    out
}

/// What is wrong with the brand's own fields.
fn spec_problems(b: &BrandSpec) -> Vec<String> {
    let mut out = Vec::new();
    if b.name.trim().is_empty() {
        out.push("ui.brand: no name".to_string());
    }
    for (what, c) in [("accent", Some(&b.accent)), ("accent_dim", b.accent_dim.as_ref())] {
        if c.is_some_and(|c| !is_colour(c)) {
            out.push(format!("ui.brand {what}: `{}` is not a colour as #rrggbb", c.unwrap()));
        }
    }
    if let Some(l) = &b.logo {
        if kind_of(l).is_none() {
            out.push(format!("ui.brand logo `{l}`: a png, svg, jpg or webp file"));
        }
    }
    out
}

fn kind_of(file: &str) -> Option<&'static str> {
    let ext = Path::new(file).extension()?.to_str()?.to_ascii_lowercase();
    KINDS.iter().find(|(e, _)| *e == ext).map(|(_, k)| *k)
}

/// The brand as the page reads it; `None` when there is none or it has a problem (the page then keeps rlt's look).
pub fn page(home: &Path, r: &BrandRef) -> Option<Value> {
    let (b, _) = load(home, r).ok()?;
    if !problems(home, r).is_empty() {
        return None;
    }
    Some(json!({"name": b.name, "accent": b.accent, "accent_dim": b.accent_dim.as_ref().unwrap_or(&b.accent), "logo": b.logo.is_some()}))
}

/// A logo file below `dir` (canonical, small enough), or `None`.
fn logo_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let base = dir.canonicalize().ok()?;
    let file = base.join(name).canonicalize().ok()?;
    (file.starts_with(&base) && std::fs::metadata(&file).ok()?.len() <= MAX_LOGO).then_some(file)
}

/// The logo's bytes and image kind.
pub fn logo(home: &Path, r: &BrandRef) -> Option<(Vec<u8>, &'static str)> {
    let (b, dir) = load(home, r).ok()?;
    let name = b.logo?;
    Some((std::fs::read(logo_file(&dir, &name)?).ok()?, kind_of(&name)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(brand: &str) -> (tempfile::TempDir, BrandRef) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("ui")).unwrap();
        std::fs::write(dir.path().join("ui/brand.yaml"), brand).unwrap();
        std::fs::write(dir.path().join("ui/mark.svg"), "<svg/>").unwrap();
        std::fs::write(dir.path().join("secret.png"), "x").unwrap();
        (dir, BrandRef { file: "ui/brand.yaml".into() })
    }

    /// Only hex colours reach the page; a colour that could carry style is refused, and the accent stands in for a
    /// missing darker one.
    #[test]
    fn only_hex_colours_pass() {
        assert!(is_colour("#a100ff") && is_colour("#fff"));
        for bad in ["a100ff", "#a100f", "red", "#a100ff; x: y", "url(x)"] {
            assert!(!is_colour(bad), "{bad}");
        }
        let (d, r) = home("name: Acme\naccent: red\n");
        assert!(page(d.path(), &r).is_none() && problems(d.path(), &r).len() == 1);
        let (d, r) = home("name: Acme\naccent: '#a100ff'\n");
        assert_eq!(page(d.path(), &r).unwrap()["accent_dim"], "#a100ff");
    }

    /// The brand file is read beside the workflow file; a missing file or a typo in it is a problem that names it.
    #[test]
    fn the_brand_file_is_read_and_checked() {
        let (d, r) = home("name: Acme\naccent: '#fff'\nlogo: mark.svg\n");
        assert!(problems(d.path(), &r).is_empty());
        let (d, r) = home("name: Acme\naccnt: '#fff'\n");
        assert!(problems(d.path(), &r)[0].contains("accnt"));
        let gone = BrandRef { file: "ui/none.yaml".into() };
        assert!(problems(d.path(), &gone)[0].contains("none.yaml"));
    }

    /// A logo is served only from below the brand file's folder, only as an image, and a missing one is a problem.
    #[test]
    fn a_logo_stays_below_the_brand_folder() {
        let (d, r) = home("name: A\naccent: '#fff'\nlogo: ../secret.png\n");
        assert!(logo(d.path(), &r).is_none() && problems(d.path(), &r).len() == 1);
        let (d, r) = home("name: A\naccent: '#fff'\nlogo: mark.svg\n");
        assert_eq!(logo(d.path(), &r).unwrap().1, "image/svg+xml");
        let (d, r) = home("name: A\naccent: '#fff'\nlogo: mark.txt\n");
        assert!(problems(d.path(), &r).len() == 1);
        let (d, r) = home("name: A\naccent: '#fff'\nlogo: gone.svg\n");
        assert!(problems(d.path(), &r)[0].contains("no such file"));
    }
}
