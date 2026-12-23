// What the mapper's buttons and menu do: each command's icon, name and key,
// when it can be used, and when it looks on.

use crate::icons::Icon;
use crate::mapper::{self, Status, Tool};
use crate::overlay;
use crate::toolbar;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    /// Turns the parallax mode on.
    Mode,
    Tool(Tool),
    Snap,
    /// Chooses which point of the tiles goes at the mouse.
    Anchor,
    Group,
    Ungroup,
    SelectAll,
    Redo,
    Below,
    Above,
    Blocked,
    /// Shows or hides the reference images.
    Reference,
    /// Opens the panel for them.
    ReferencePanel,
    Help,
    /// Stops using the mapper in the open map.
    Stop,
}

pub struct Info {
    pub command: Command,
    pub icon: Option<Icon>,
    pub name: &'static str,
    pub key: &'static str,
    /// What the button's tooltip says after the name.
    about: &'static str,
}

const fn info(command: Command, icon: Option<Icon>, name: &'static str, key: &'static str, about: &'static str) -> Info {
    Info { command, icon, name, key, about }
}

pub const COMMANDS: [Info; 17] = [
    info(Command::Mode, Some(Icon::Mode), "Parallax Mode", "F8", "Put tiles anywhere on the map, off the grid, and have them block the player."),
    info(Command::Tool(Tool::Place), Some(Icon::Place), "Place", "P", "Puts the tiles selected in the palette anywhere on the map, as one object."),
    info(Command::Tool(Tool::Select), Some(Icon::Select), "Select", "S", "Click an object to select it and drag to move it.\nDrag from empty ground for a rectangle."),
    info(Command::Tool(Tool::Lasso), Some(Icon::Lasso), "Lasso", "L", "Draw a line around the objects to select. Alt+drag does it with any tool."),
    info(Command::Snap, Some(Icon::Snap), "Snap to Grid", "G", "What you place or move lines up with the map's grid.\nHold Shift to do the opposite."),
    info(Command::Anchor, Some(Icon::Anchor), "Anchor...", "", "Chooses which point of the object goes at the mouse when you place it."),
    info(Command::Group, Some(Icon::Group), "Group", "Ctrl+G", "Joins the selected objects, so that they are selected and moved together."),
    info(Command::Ungroup, Some(Icon::Ungroup), "Ungroup", "Ctrl+Shift+G", "Makes the selected group separate objects again."),
    info(Command::SelectAll, None, "Select All", "Ctrl+A", ""),
    info(Command::Redo, Some(Icon::Redo), "Redo", "Ctrl+Y", ""),
    info(Command::Below, Some(Icon::Below), "Show Layers Below the Player", "F2", ""),
    info(Command::Above, Some(Icon::Above), "Show Layers Above the Player", "F3", ""),
    info(Command::Blocked, Some(Icon::Blocked), "Show Blocked Cells", "B", "The cells the objects block in game, by the X in the tileset."),
    info(Command::Reference, Some(Icon::Picture), "Show Reference Images", "R", "Images to trace. Only the editor shows them, never the game."),
    info(Command::ReferencePanel, None, "Reference Images...", "", "Add an image, or change its opacity, size and position."),
    info(Command::Help, None, "How to Use...", "", ""),
    info(Command::Stop, None, "Stop Using in This Map...", "", ""),
];

impl Command {
    pub fn info(self) -> &'static Info {
        COMMANDS.iter().find(|i| i.command == self).unwrap_or(&COMMANDS[0])
    }

    pub fn enabled(self, s: &Status) -> bool {
        match self {
            Command::Mode | Command::Below | Command::Above => s.open,
            Command::Redo => s.can_redo,
            Command::Group => s.can_group(),
            Command::Ungroup => s.groups > 0,
            Command::Help => true,
            _ => s.tagged,
        }
    }

    pub fn checked(self, s: &Status) -> bool {
        self.enabled(s)
            && match self {
                Command::Mode => s.mode(),
                Command::Tool(tool) => s.tool == tool,
                Command::Snap => s.snap,
                Command::Below => s.shown.0,
                Command::Above => s.shown.1,
                Command::Blocked => s.blocked,
                Command::Reference => s.references_shown,
                _ => false,
            }
    }

    pub unsafe fn run(self) {
        match self {
            Command::Mode => mapper::enter_mode(),
            Command::Tool(tool) => mapper::set_tool(tool),
            Command::Snap => mapper::toggle_snap(),
            Command::Anchor => {
                // The button is there with this tool only.
                mapper::set_tool(Tool::Place);
                toolbar::update();
                return toolbar::choose_anchor();
            }
            Command::Group => mapper::group(true),
            Command::Ungroup => mapper::group(false),
            Command::SelectAll => mapper::select_all(),
            Command::Redo => mapper::undo(false),
            Command::Below => overlay::show(!overlay::shown().0, overlay::shown().1),
            Command::Above => overlay::show(overlay::shown().0, !overlay::shown().1),
            Command::Blocked => overlay::toggle_blocked(),
            Command::Reference if mapper::status().references > 0 => mapper::toggle_references(),
            // There is nothing to show yet. The panel has the keyboard until
            // it closes.
            Command::Reference | Command::ReferencePanel => return toolbar::open_reference_panel(),
            Command::Help => return mapper::show_help(),
            Command::Stop => mapper::use_in_map(false),
        }
        // The keys go on working on the map.
        mapper::focus_view();
        toolbar::update();
    }
}

impl Info {
    pub fn tip(&self) -> String {
        let key = if self.key.is_empty() { String::new() } else { format!(" ({})", self.key) };
        let about = if self.about.is_empty() { String::new() } else { format!("\n{}", self.about) };
        format!("{}{key}{about}", self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_cannot_be_used_does_not_look_on() {
        let untagged = Status { open: true, shown: (true, false), blocked: true, references_shown: true, snap: true, tool: Tool::Place, ..Default::default() };
        let on: Vec<Command> = COMMANDS.iter().map(|i| i.command).filter(|c| c.checked(&untagged)).collect();
        assert_eq!(on, [Command::Below]);
        assert!(!Command::Mode.checked(&untagged) && Command::Mode.enabled(&untagged));
        let tagged = Status { tagged: true, ..untagged };
        assert!(Command::Mode.checked(&tagged) && Command::Tool(Tool::Place).checked(&tagged) && !Command::Tool(Tool::Lasso).checked(&tagged));
        assert!(COMMANDS.iter().all(|i| i.command == Command::Help || !i.command.enabled(&Status::default())));
    }

    #[test]
    fn a_tooltip_has_the_key() {
        assert_eq!(Command::Redo.info().tip(), "Redo (Ctrl+Y)");
        assert!(Command::ReferencePanel.info().tip().starts_with("Reference Images...\nAdd"));
    }
}
