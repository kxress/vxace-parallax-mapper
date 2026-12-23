// Reads the fog tags of Victor Engine - Fog and Overlay from a map note,
// with the same patterns and defaults as that script's setup_fog, and puts the
// mapper's own fogs in the note without touching the user's.
//
// The script keeps fogs by ID. A fog stays when the player goes to another map,
// until a fog with its ID or <no fog> replaces it, events refer to fogs by ID,
// and of two as deep the one with the higher ID is on top. So the mapper's
// have the same IDs in every map, far from those that people give theirs.

use regex_lite::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct Fog {
    pub id: i32,
    pub name: String,
    pub opacity: i32,
    pub move_rate: i32,
    pub zoom: f64,
    pub hue: i32,
    pub blend: i32,
    pub depth: i32,
}

struct Patterns {
    block: Regex,
    no_fog: Regex,
    opacity_tag: Regex,
    id: Regex,
    name: Regex,
    opacity: Regex,
    move_rate: Regex,
    zoom: Regex,
    hue: Regex,
    blend: Regex,
    depth: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| {
        let re = |s: &str| Regex::new(s).unwrap();
        Patterns {
            block: re(r"(?i)<FOG EFFECT>((?:[^<]|<[^/])*)</FOG EFFECT>"),
            no_fog: re(r"(?i)<NO[-_ ]FOGS?\s*>"),
            opacity_tag: re(r"(?i)<FOG OPACITY (\d+): (\d+) *, *(\d+)>"),
            id: re(r"(?i)ID: (\d+)"),
            name: re(r#"(?i)NAME: ["'“‘]([^"'”‘”’]+)["'”’]"#),
            opacity: re(r"(?i)OPACITY: (\d+)"),
            move_rate: re(r"(?i)MOVE: (\d+)"),
            zoom: re(r"(?i)ZOOM: (\d+)"),
            hue: re(r"(?i)HUE: (\d+)"),
            blend: re(r"(?i)BLEND: (\d+)"),
            depth: re(r"(?i)DEPTH: ([+-]?\d+)"),
        }
    })
}

fn number(re: &Regex, text: &str, default: i32) -> i32 {
    re.captures(text).and_then(|c| c[1].parse().ok()).unwrap_or(default)
}

/// Returns the fogs the note creates when the map loads, in note order.
/// `<fog opacity id: o, d>` sets the opacity the fog ends at.
pub fn parse(note: &str) -> Vec<Fog> {
    let p = patterns();
    if p.no_fog.is_match(note) {
        return Vec::new();
    }
    let mut fogs: Vec<Fog> = p
        .block
        .captures_iter(note)
        .map(|c| {
            let info = &c[1];
            Fog {
                id: number(&p.id, info, 0),
                name: p.name.captures(info).map(|c| c[1].to_string()).unwrap_or_default(),
                opacity: number(&p.opacity, info, 192),
                move_rate: number(&p.move_rate, info, 32),
                zoom: p.zoom.captures(info).and_then(|c| c[1].parse().ok()).unwrap_or(100.0),
                hue: number(&p.hue, info, 0),
                blend: number(&p.blend, info, 0),
                depth: number(&p.depth, info, 300),
            }
        })
        .collect();
    for c in p.opacity_tag.captures_iter(note) {
        let (Ok(id), Ok(opacity)) = (c[1].parse::<i32>(), c[2].parse::<i32>()) else { continue };
        for fog in fogs.iter_mut().filter(|f| f.id == id) {
            fog.opacity = opacity;
        }
    }
    fogs
}

/// A fog of the mapper's.
pub struct Own {
    pub name: String,
    pub depth: i32,
    /// The ID it gets, unless a fog of the user's has it.
    pub id: i32,
    /// Its image exists. Without one it has no place in the note.
    pub exists: bool,
}

impl Own {
    fn block(&self, id: i32) -> String {
        format!("<fog effect>\r\nid: {id}\r\nname: \"{}\"\r\nopacity: 255\r\nmove: 32\r\ndepth: {}\r\n</fog effect>", self.name, self.depth)
    }
}

/// `note` with the blocks of the fogs `own`. A block that is there stays as it
/// is and where it is, with what the user changed in it. A new one goes to the
/// end, and one whose image is gone goes away.
pub fn with_own(note: &str, own: &[Own]) -> String {
    let p = patterns();
    let blocks: Vec<(std::ops::Range<usize>, i32, Option<usize>)> = p
        .block
        .captures_iter(note)
        .map(|c| {
            let name = p.name.captures(&c[1]).map(|n| n[1].to_string());
            (c.get(0).unwrap().range(), number(&p.id, &c[1], 0), own.iter().position(|o| Some(&o.name) == name.as_ref()))
        })
        .collect();
    let users: Vec<i32> = blocks.iter().filter(|b| b.2.is_none()).map(|b| b.1).collect();
    let mut taken: Vec<i32> = users.clone();
    taken.extend(blocks.iter().filter_map(|b| b.2.map(|_| b.1)));
    let highest = |ids: &[i32]| ids.iter().copied().max().unwrap_or(0);
    // The ID that a fog of the mapper's gets now, if it needs one.
    let free = |o: &Own, taken: &[i32]| if taken.contains(&o.id) { highest(taken).max(o.id) + 1 } else { o.id };
    let mut out = note.to_string();
    let mut found = vec![false; own.len()];
    // From the end, so that the places before stay right.
    for (range, id, place) in blocks.iter().rev() {
        let Some(place) = *place else { continue };
        let o = &own[place];
        if !o.exists {
            let (mut start, mut end) = (range.start, range.end);
            // With the line break before it, or after it at the very start.
            if let Some(before) = out[..start].strip_suffix('\n') {
                start = before.strip_suffix('\r').unwrap_or(before).len();
            } else if start == 0 {
                end += ["\r\n", "\n"].iter().find(|b| out[end..].starts_with(**b)).map_or(0, |b| b.len());
            }
            out.replace_range(start..end, "");
            continue;
        }
        found[place] = true;
        let clashes = users.contains(id);
        // Versions before 0.3.3 numbered them after the user's fogs. Those that
        // nobody changed or refers to get the ID they have now, when that
        // leaves every fog above and below the same ones.
        let old = *id != o.id && out[range.clone()] == o.block(*id) && !refers(note, *id) && *id > highest(&users) && o.id > highest(&users);
        if clashes || old {
            let new = free(o, &taken);
            let digits = p.id.captures(&out[range.clone()]).map(|c| c.get(1).unwrap().range());
            match digits {
                Some(d) => out.replace_range(range.start + d.start..range.start + d.end, &new.to_string()),
                None => continue,
            }
            taken.push(new);
        }
    }
    for (o, _) in own.iter().zip(found).filter(|(o, found)| o.exists && !found) {
        let id = free(o, &taken);
        taken.push(id);
        if !out.is_empty() && !out.ends_with('\n') {
            out += "\r\n";
        }
        out += &o.block(id);
    }
    out
}

/// True when a tag in `note` is about the fog `id`, such as <fog move 4: 0, 9>.
fn refers(note: &str, id: i32) -> bool {
    static TAG: OnceLock<Regex> = OnceLock::new();
    let tag = TAG.get_or_init(|| Regex::new(r"(?i)<(?:fog\s+(?:opacity|move|tone)\s+(\d+):|no[-_ ]fogs?:([\d\s,]+)>)").unwrap());
    tag.captures_iter(note).any(|c| c.iter().skip(1).flatten().any(|ids| ids.as_str().split(',').any(|v| v.trim().parse() == Ok(id))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(below: bool, above: bool) -> [Own; 2] {
        let fog = |name: &str, depth, id, exists| Own { name: name.into(), depth, id, exists };
        [fog("Parallax013_Below", 100, 98, below), fog("Parallax013_Above", 300, 99, above)]
    }

    fn fogs(note: &str) -> Vec<(i32, String)> {
        parse(note).into_iter().map(|f| (f.id, f.name)).collect()
    }

    #[test]
    fn the_users_fogs_stay_as_they_are() {
        let note = with_own(NOTE, &own(true, true));
        assert!(note.starts_with(NOTE));
        assert_eq!(fogs(&note)[3..], [(98, "Parallax013_Below".to_string()), (99, "Parallax013_Above".to_string())]);
        // Saving again changes nothing, and without objects the note is as it
        // was.
        assert_eq!(with_own(&note, &own(true, true)), note);
        assert_eq!(with_own(&note, &own(false, false)), NOTE.trim_end_matches("\r\n"));
        assert_eq!(with_own(NOTE, &own(false, false)), NOTE);
        assert_eq!(with_own("", &own(false, false)), "");
    }

    #[test]
    fn a_block_keeps_its_place_and_what_the_user_changed_in_it() {
        let mine = own(true, true);
        let changed = mine[0].block(98).replace("depth: 100", "depth: 40\r\nblend: 1");
        let note = format!("{changed}\r\n{NOTE}{}\r\n<fog move 3: 1, 1>", mine[1].block(99));
        assert_eq!(with_own(&note, &mine), note);
        // Only the one that has no tiles left goes.
        assert_eq!(with_own(&note, &own(false, true)), note.replacen(&format!("{changed}\r\n"), "", 1));
        let without = with_own(&note, &own(true, false));
        assert!(without.starts_with(&changed) && without.ends_with("90>\r\n<fog move 3: 1, 1>"), "{without:?}");
    }

    #[test]
    fn a_fog_of_the_users_keeps_its_id() {
        let mine = own(true, true);
        // The user has 98 already, and the mapper's go after it.
        let note = with_own(&NOTE.replace("id: 3", "id: 98"), &mine);
        assert_eq!(fogs(&note).iter().map(|f| f.0).collect::<Vec<_>>(), [1, 2, 98, 99, 100]);
        // The user gives a new fog the ID that one of the mapper's has.
        let note = format!("{}\r\n{}", with_own(NOTE, &mine), "<fog effect>\r\nid: 99\r\nname: \"New\"\r\n</fog effect>");
        assert_eq!(fogs(&with_own(&note, &mine)).iter().map(|f| f.0).collect::<Vec<_>>(), [1, 2, 3, 98, 100, 99]);
    }

    #[test]
    fn the_ids_of_old_versions_change_only_when_nothing_else_does() {
        let mine = own(true, true);
        let old = |after: &str| format!("{NOTE}{}\r\n{}{after}", mine[0].block(4), mine[1].block(5));
        let ids = |note: &str| fogs(&with_own(note, &mine)).iter().map(|f| f.0).collect::<Vec<_>>();
        assert_eq!(ids(&old("")), [1, 2, 3, 98, 99]);
        // A map with no other fogs, and one with a fog that has only an ID.
        assert_eq!(ids(&format!("{}
{}", mine[0].block(1), mine[1].block(2))), [98, 99]);
        assert_eq!(ids(&format!("<fog effect>
id: 3
</fog effect>
{}
{}", mine[0].block(4), mine[1].block(5))), [3, 98, 99]);
        // One that a tag is about, and those with a fog of the user's above.
        assert_eq!(ids(&old("\r\n<fog opacity 5: 100, 0>")), [1, 2, 3, 98, 5]);
        assert_eq!(ids(&old("\r\n<fog effect>\r\nid: 6\r\nname: \"Mist\"\r\n</fog effect>")), [1, 2, 3, 4, 5, 6]);
        assert!(refers("<no fogs: 3, 4>", 4) && !refers("<no fogs: 3, 14>", 4));
    }

    // A map with a ground layer, a layer above the player and rain that scrolls.
    const NOTE: &str = "<fog effect>\r\nid: 1\r\nname: \"GroundBL\"\r\nopacity: 255\r\nmove: 32\r\nzoom: 100   \r\nhue: 0\r\nblend: 0\r\ndepth: 100\r\n</fog effect>\r\n\r\n<fog effect>\r\nid: 2\r\nname: \"RoofsAL\"\r\nopacity: 255\r\nmove: 32\r\nzoom: 100   \r\nhue: 0\r\nblend: 0\r\ndepth: 300\r\n</fog effect>\r\n\r\n<fog effect>\r\nid: 3\r\nname: \"Rain\"\r\nopacity: 170\r\nmove: 34\r\nzoom: 100   \r\nhue: 0\r\nblend: 1\r\ndepth: 300\r\n</fog effect>\r\n<fog move 3: -90, 90>\r\n";

    #[test]
    fn reads_every_fog_block() {
        let fogs = parse(NOTE);
        let names: Vec<_> = fogs.iter().map(|f| (f.id, f.name.as_str(), f.depth, f.move_rate, f.blend)).collect();
        assert_eq!(names, [(1, "GroundBL", 100, 32, 0), (2, "RoofsAL", 300, 32, 0), (3, "Rain", 300, 34, 1)]);
        assert_eq!(fogs[2].opacity, 170);
    }

    #[test]
    fn missing_values_take_the_script_defaults() {
        let fogs = parse("<FOG EFFECT>name: 'Fog2'</FOG EFFECT>");
        assert_eq!(fogs, [Fog { id: 0, name: "Fog2".into(), opacity: 192, move_rate: 32, zoom: 100.0, hue: 0, blend: 0, depth: 300 }]);
    }

    #[test]
    fn no_fog_tag_removes_every_fog() {
        assert!(parse(&format!("{NOTE}\n<no fogs>")).is_empty());
        assert_eq!(parse(&format!("{NOTE}\n<no fogs: 1>")).len(), 3);
    }

    #[test]
    fn opacity_tag_sets_the_final_opacity() {
        let fogs = parse(&format!("{NOTE}\n<fog opacity 2: 0, 60>"));
        assert_eq!(fogs.iter().map(|f| f.opacity).collect::<Vec<_>>(), [255, 0, 170]);
    }
}
