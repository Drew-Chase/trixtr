//! The order panels are read in: rows from the top, then left to right (or
//! right to left), with panels that span several rows where they belong.

/// x, y, width, height as fractions of the page.
pub type Panel = [f32; 4];

fn right(p: &Panel) -> f32 {
    p[0] + p[2]
}
fn bottom(p: &Panel) -> f32 {
    p[1] + p[3]
}
pub fn area(p: &Panel) -> f32 {
    p[2] * p[3]
}

pub fn overlap(a: &Panel, b: &Panel) -> f32 {
    let w = right(a).min(right(b)) - a[0].max(b[0]);
    let h = bottom(a).min(bottom(b)) - a[1].max(b[1]);
    w.max(0.0) * h.max(0.0)
}

/// Split panels where a straight line passes between them all. `from` and
/// `to` are a panel's near and far edge in the direction being split.
/// Slanted panels and ones that touch overlap a little, which is fine.
fn split(
    mut panels: Vec<Panel>,
    from: impl Fn(&Panel) -> f32,
    to: impl Fn(&Panel) -> f32,
) -> Vec<Vec<Panel>> {
    panels.sort_by(|a, b| from(a).total_cmp(&from(b)));
    let mut out: Vec<Vec<Panel>> = Vec::new();
    let mut end = f32::MIN;
    for p in panels {
        let slack = 0.18 * (to(&p) - from(&p)).min(0.3);
        if out.is_empty() || from(&p) + slack >= end {
            out.push(vec![p]);
        } else if let Some(last) = out.last_mut() {
            last.push(p);
        }
        end = end.max(to(&p));
    }
    out
}

fn sort(panels: Vec<Panel>, rtl: bool) -> Vec<Panel> {
    if panels.len() < 2 {
        return panels;
    }
    let rows = split(panels, |p| p[1], bottom);
    if rows.len() > 1 {
        return rows.into_iter().flat_map(|r| sort(r, rtl)).collect();
    }
    let all = rows.into_iter().flatten().collect();
    let columns = if rtl {
        split(all, |p| -right(p), |p| -p[0])
    } else {
        split(all, |p| p[0], right)
    };
    if columns.len() > 1 {
        return columns.into_iter().flat_map(|c| sort(c, rtl)).collect();
    }
    // Interlocked: whatever is nearest the corner reading starts in comes
    // first, and the rest may come apart without it
    let mut rest: Vec<Panel> = columns.into_iter().flatten().collect();
    let corner = |p: &Panel| p[1] * 2.0 + if rtl { 1.0 - right(p) } else { p[0] };
    let first = (0..rest.len())
        .min_by(|a, b| corner(&rest[*a]).total_cmp(&corner(&rest[*b])))
        .unwrap_or(0);
    let mut out = vec![rest.remove(first)];
    out.extend(sort(rest, rtl));
    out
}

pub fn order(panels: &[Panel], rtl: bool) -> Vec<Panel> {
    // A small panel set into a large one is read right after it
    let (mut free, mut inset): (Vec<Panel>, Vec<(Panel, Panel)>) = (Vec::new(), Vec::new());
    for (i, p) in panels.iter().enumerate() {
        let host = panels
            .iter()
            .enumerate()
            .filter(|(j, q)| *j != i && area(q) > area(p) * 1.8 && overlap(p, q) > area(p) * 0.85)
            .min_by(|a, b| area(a.1).total_cmp(&area(b.1)));
        match host {
            Some((_, q)) => inset.push((*q, *p)),
            None => free.push(*p),
        }
    }
    fn add(p: Panel, inset: &[(Panel, Panel)], rtl: bool, out: &mut Vec<Panel>) {
        out.push(p);
        let mine = inset
            .iter()
            .filter(|(q, _)| *q == p)
            .map(|(_, c)| *c)
            .collect();
        for c in sort(mine, rtl) {
            add(c, inset, rtl, out);
        }
    }
    let mut out = Vec::with_capacity(panels.len());
    for p in sort(free, rtl) {
        add(p, &inset, rtl, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Order panels given by name, and tell the names.
    fn read(layout: &[(&str, Panel)], rtl: bool) -> String {
        // Detection gives them in no order
        let mut shuffled: Vec<Panel> = layout.iter().map(|l| l.1).collect();
        shuffled.reverse();
        order(&shuffled, rtl)
            .iter()
            .map(|p| layout.iter().find(|l| l.1 == *p).unwrap().0)
            .collect()
    }

    #[test]
    fn grids_read_row_by_row() {
        let grid = [
            ("a", [0.0, 0.0, 0.48, 0.3]),
            ("b", [0.5, 0.0, 0.48, 0.31]),
            ("c", [0.0, 0.33, 0.3, 0.3]),
            ("d", [0.32, 0.32, 0.66, 0.3]),
            ("e", [0.0, 0.65, 1.0, 0.35]),
        ];
        assert_eq!(read(&grid, false), "abcde");
        assert_eq!(read(&grid, true), "badce");
    }

    #[test]
    fn a_tall_panel_is_read_before_the_stack_beside_it() {
        let page = [
            ("a", [0.0, 0.0, 0.3, 0.6]),
            ("b", [0.32, 0.0, 0.68, 0.28]),
            ("c", [0.32, 0.3, 0.68, 0.3]),
            ("d", [0.0, 0.62, 1.0, 0.38]),
        ];
        assert_eq!(read(&page, false), "abcd");
        // Read from the right, the stack comes first
        assert_eq!(read(&page, true), "bcad");
    }

    #[test]
    fn insets_follow_what_they_sit_in() {
        let page = [
            ("a", [0.0, 0.0, 1.0, 0.5]),
            ("b", [0.05, 0.05, 0.2, 0.2]),
            ("c", [0.7, 0.28, 0.25, 0.2]),
            ("d", [0.0, 0.52, 1.0, 0.48]),
        ];
        assert_eq!(read(&page, false), "abcd");
    }

    #[test]
    fn slanted_and_interlocked_panels_still_come_out_once_each() {
        // Boxes of slanted panels overlap
        let slanted = [
            ("a", [0.0, 0.0, 0.55, 0.3]),
            ("b", [0.48, 0.0, 0.52, 0.3]),
            ("c", [0.0, 0.27, 1.0, 0.3]),
        ];
        assert_eq!(read(&slanted, false), "abc");
        let wheel = [
            ("a", [0.0, 0.0, 0.65, 0.3]),
            ("b", [0.67, 0.0, 0.33, 0.65]),
            ("c", [0.0, 0.32, 0.3, 0.68]),
            ("d", [0.32, 0.32, 0.33, 0.33]),
            ("e", [0.32, 0.67, 0.68, 0.33]),
        ];
        let got = read(&wheel, false);
        assert!(
            got.starts_with('a') && got.ends_with('e') && got.len() == 5,
            "{got}"
        );
    }
}
