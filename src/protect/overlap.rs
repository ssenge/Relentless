//! Two globs compared as the sets of paths they cover: one inside the other, nothing in common, or neither said for
//! sure. A glob covers what it matches and everything under it (`src` covers `src/a.rs`), as the write check reads
//! `writes`. The comparison is conservative: [`Relation::Subset`] and [`Relation::Disjoint`] are said only when they
//! are certain; a glob that doesn't parse (`[ab]`, `{a,b}`) is never either.

use super::glob::{match_name, Comp, Glob};

/// How the paths of one glob relate to another's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// every path the first covers, the second covers too
    Subset,
    /// no path is covered by both
    Disjoint,
    /// they share a path, or the comparison can't tell
    Overlap,
}

/// How the paths `a` covers relate to those `b` covers.
pub fn relate(a: &str, b: &str) -> Relation {
    if a == b {
        return Relation::Subset;
    }
    let (Some(a), Some(b)) = (comps(a), comps(b)) else { return Relation::Overlap };
    if subset(&a, &b) {
        Relation::Subset
    } else if !may_meet(&a, &b) {
        Relation::Disjoint
    } else {
        Relation::Overlap
    }
}

/// The components of `g` with a trailing `**` (what is under a match is covered too); none when it doesn't parse.
fn comps(g: &str) -> Option<Vec<Comp>> {
    let mut c = Glob::parse(&untemplated(g)).ok()?.comps;
    if c.last() != Some(&Comp::AnyDepth) {
        c.push(Comp::AnyDepth);
    }
    Some(c)
}

/// `g` with each `{{ … }}` read as `*`.
/// shortcut: a variable is taken to fill part of one component; one whose value holds a `/` would need its value here.
fn untemplated(g: &str) -> String {
    let mut s = g.to_string();
    while let Some(i) = s.find("{{") {
        let Some(j) = s[i..].find("}}") else { break };
        s.replace_range(i..i + j + 2, "*");
    }
    s
}

/// Whether every path `a` matches, `b` matches.
fn subset(a: &[Comp], b: &[Comp]) -> bool {
    match (a.split_first(), b.split_first()) {
        (None, None) => true,
        (_, None) => false,
        (_, Some((Comp::AnyDepth, rest))) => rest.is_empty() || subset(a, rest) || (!a.is_empty() && subset(&a[1..], b)),
        (None, Some(_)) | (Some((Comp::AnyDepth, _)), Some(_)) => false,
        (Some((Comp::Name(x), ar)), Some((Comp::Name(y), br))) => name_subset(x, y) && subset(ar, br),
    }
}

/// Whether some path may match both `a` and `b` (true when it can't be ruled out).
fn may_meet(a: &[Comp], b: &[Comp]) -> bool {
    let any_depth = |cs: &[Comp]| cs.iter().all(|c| *c == Comp::AnyDepth);
    match (a.split_first(), b.split_first()) {
        (None, _) => any_depth(b),
        (_, None) => any_depth(a),
        (Some((Comp::AnyDepth, ar)), _) => may_meet(ar, b) || may_meet(a, &b[1..]),
        (_, Some((Comp::AnyDepth, br))) => may_meet(a, br) || may_meet(&a[1..], b),
        (Some((Comp::Name(x), ar)), Some((Comp::Name(y), br))) => !name_disjoint(x, y) && may_meet(ar, br),
    }
}

/// Whether `s` holds a wildcard.
fn wild(s: &str) -> bool {
    s.contains(['*', '?'])
}

/// The literal text before the first wildcard of `s` and after its last one.
fn ends(s: &str) -> (&str, &str) {
    let first = s.find(['*', '?']).unwrap_or(s.len());
    let last = s.rfind(['*', '?']).map_or(s.len(), |i| i + 1);
    (&s[..first], &s[last..])
}

/// Whether every name `x` matches, `y` matches: a literal matched by `y`, or `y` a `pre*post` whose ends `x`'s keep.
fn name_subset(x: &str, y: &str) -> bool {
    if !wild(x) || x == y {
        return match_name(y, x, false);
    }
    let ((xp, xs), (yp, ys)) = (ends(x), ends(y));
    y.matches('*').count() == 1 && !y.contains('?') && xp.starts_with(yp) && xs.ends_with(ys)
}

/// Whether no name matches both `x` and `y`: two different literals, a literal the other doesn't match, or literal
/// starts (or ends) that differ.
fn name_disjoint(x: &str, y: &str) -> bool {
    match (wild(x), wild(y)) {
        (false, false) => x != y,
        (false, true) => !match_name(y, x, false),
        (true, false) => !match_name(x, y, false),
        (true, true) => {
            let ((xp, xs), (yp, ys)) = (ends(x), ends(y));
            !(xp.starts_with(yp) || yp.starts_with(xp)) || !(xs.ends_with(ys) || ys.ends_with(xs))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Relation::*;

    /// Literals, folders and `**`: what lies under a glob is inside it.
    #[test]
    fn literals_folders_and_any_depth() {
        assert_eq!(relate("a.md", "a.md"), Subset);
        assert_eq!(relate("a.md", "b.md"), Disjoint);
        assert_eq!(relate("src/a.rs", "src"), Subset, "a folder covers what is under it");
        assert_eq!(relate("src", "src/a.rs"), Overlap, "a folder is more than one file in it");
        assert_eq!(relate("src/**", "docs/**"), Disjoint);
        assert_eq!(relate("anything/at/all.md", "**"), Subset);
        assert_eq!(relate("a/x/b.md", "**/b.md"), Subset);
        assert_eq!(relate("**/b.md", "**/b.md"), Subset);
        assert_eq!(relate("**/b.md", "a/**"), Overlap);
        assert_eq!(relate("**/x.md", "**/y.md"), Overlap, "`x.md/y.md` is under both");
    }

    /// `*` and `?` inside a component; globs are anchored at the project root.
    #[test]
    fn wildcards_in_a_component() {
        assert_eq!(relate("docs/a.md", "docs/*.md"), Subset);
        assert_eq!(relate("docs/ab*.md", "docs/a*.md"), Subset);
        assert_eq!(relate("docs/a*.md", "docs/ab*.md"), Overlap);
        assert_eq!(relate("docs/*.md", "docs/*.rs"), Disjoint);
        assert_eq!(relate("a*", "b*"), Disjoint);
        assert_eq!(relate("a?", "b*"), Disjoint);
        assert_eq!(relate("docs/x.md", "*.md"), Disjoint, "`*.md` is a file at the top");
        assert_eq!(relate("a?.md", "a*.md"), Subset);
        assert_eq!(relate("a*x.md", "a*x*.md"), Overlap, "only a lone `*` is proven to hold the other");
    }

    /// A template's variable is a wildcard; what doesn't parse is never subset nor disjoint.
    #[test]
    fn templates_and_what_does_not_parse() {
        assert_eq!(relate("units/{{ item }}.md", "units/*.md"), Subset);
        assert_eq!(relate("units/{{ item }}.md", "docs/**"), Disjoint);
        assert_eq!(relate("{{ app }}/x", "app/x"), Overlap);
        assert_eq!(relate("[ab].md", "a.md"), Overlap);
        assert_eq!(relate("[ab].md", "[ab].md"), Subset, "the same text is the same paths");
        assert_eq!(relate("../x", "**"), Overlap);
    }
}
