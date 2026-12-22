// What the status bar says while one of the mapper's tools is on: what is
// going on, and the keys that nobody would guess. With the editor's own tools
// it only names what was undone or redone, which can be anywhere on the map.

use crate::mapper::{objects, Brush, Status, Tool};

const BETWEEN: &str = "   |   ";

pub fn text(s: &Status) -> String {
    if let Some(note) = &s.note {
        return note.clone();
    }
    if !s.tagged || s.tool == Tool::Paint {
        return String::new();
    }
    let grid = if s.snap { "Shift: off the grid" } else { "Shift: on the grid" };
    let mut parts: Vec<String> = Vec::new();
    let mut add = |part: &str| parts.push(part.to_string());
    if s.tool == Tool::Reference {
        add(&s.reference_name);
        for part in ["Drag: move", "Corner: resize", grid, "Arrows: 1 pixel", "Esc: done"] {
            add(part);
        }
    } else if let Some((x, y)) = s.moving {
        add(&format!("Moving {} to {x}, {y}", objects(s.selected)));
        add(grid);
    } else if s.selecting {
        add(&format!("{} selected", objects(s.selected)));
    } else if s.tool == Tool::Place {
        match s.brush {
            Brush::Autotile => add("Autotiles only go on the grid. Paint them with the pencil."),
            Brush::Region => add("F5: back to the tiles"),
            Brush::None => add("Select tiles in the palette"),
            Brush::Tiles(w, h) => {
                let from = if s.other_tileset { format!(" from {}", s.tileset) } else { String::new() };
                let tiles = if w * h == 1 { "1 tile".into() } else { format!("{w} \u{d7} {h} tiles") };
                add(&format!("Placing {tiles}{from}"));
                add(grid);
                if s.selected > 0 {
                    add("Arrows: move the last one");
                }
                add("Ctrl+click: select an object");
                if w * h > 1 {
                    add("Right-click a tile in the selection: leave it out");
                }
            }
        }
    } else if s.selected > 0 {
        if s.whole_group {
            add(&format!("Group of {}", s.selected));
            add("Ctrl+Shift+G: ungroup");
        } else {
            add(&objects(s.selected));
            if s.can_group() {
                add("Ctrl+G: group");
            }
        }
        for part in ["Arrows: 1 pixel", "Shift+Arrows: 1 tile", "Shift+click: add or remove"] {
            add(part);
        }
    } else if s.tool == Tool::Lasso {
        for part in ["Draw a line around the objects", "Shift: add to the selection"] {
            add(part);
        }
    } else {
        for part in ["Alt+drag: lasso", "Shift+click: add or remove", "Ctrl+A: all"] {
            add(part);
        }
    }
    parts.join(BETWEEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_only_what_was_undone_while_the_editor_paints() {
        assert_eq!(text(&Status { tagged: true, ..Default::default() }), "");
        assert_eq!(text(&Status { tool: Tool::Place, ..Default::default() }), "");
        let status = Status { note: Some("Undone: painted tiles".into()), ..Default::default() };
        assert_eq!(text(&status), "Undone: painted tiles");
        assert_eq!(text(&Status { tool: Tool::Place, tagged: true, ..status }), "Undone: painted tiles");
    }

    #[test]
    fn follows_what_can_be_done() {
        let placing = Status { tagged: true, tool: Tool::Place, brush: Brush::Tiles(3, 5), ..Default::default() };
        assert!(text(&placing).starts_with("Placing 3 \u{d7} 5 tiles   |   Shift: on the grid"));
        assert!(text(&Status { snap: true, ..placing.clone() }).contains("Shift: off the grid"));
        assert!(text(&Status { other_tileset: true, tileset: "010: Snow".into(), ..placing.clone() }).starts_with("Placing 3 \u{d7} 5 tiles from 010: Snow"));
        assert!(!text(&Status { brush: Brush::Tiles(1, 1), ..placing.clone() }).contains("leave it out"));
        assert!(text(&Status { brush: Brush::Autotile, ..placing }).contains("pencil"));
        let two = Status { tagged: true, tool: Tool::Select, selected: 2, ..Default::default() };
        assert!(text(&two).starts_with("2 objects   |   Ctrl+G: group"));
        let group = Status { groups: 1, whole_group: true, ..two };
        assert!(text(&group).starts_with("Group of 2   |   Ctrl+Shift+G: ungroup"));
        assert!(text(&Status { tagged: true, tool: Tool::Reference, reference_name: "a.png".into(), ..Default::default() }).starts_with("a.png   |   Drag"));
    }
}
