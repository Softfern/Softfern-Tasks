//! Keyboard shortcuts.
//!
//! Shortcuts with Ctrl (Cmd on macOS) work everywhere, including while a text
//! field has focus. Single-key shortcuts only apply when no widget consumed
//! the key press, so typing is never interrupted.

use iced::keyboard::{Key, Modifiers, key::Named};

/// An action triggered from the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    /// Open the editor for a new task.
    NewTask,
    /// Open the form for a new project.
    NewProject,
    /// Move focus to the search field.
    FocusSearch,
    /// Move focus to the quick add field.
    FocusQuickAdd,
    /// Save the open editor or form.
    Save,
    /// Close the topmost dialog, editor, or notification.
    Close,
    /// Synchronize now.
    Sync,
    /// Show filters.
    ToggleFilters,
    /// Jump to a navigation entry, by position (0 = Dashboard).
    Navigate(usize),
    /// Open settings.
    Settings,
    /// Show the shortcut reference.
    Help,
}

/// Every shortcut with its key combination, for the reference in settings.
pub const REFERENCE: &[(&str, &str)] = &[
    ("Ctrl+N", "New task"),
    ("Ctrl+Shift+N", "New project"),
    ("Ctrl+F or /", "Search"),
    ("Ctrl+L", "Quick add"),
    ("Ctrl+S or Ctrl+Enter", "Save the open editor"),
    ("Esc", "Close dialog or editor"),
    ("Ctrl+R or F5", "Synchronize now"),
    ("Ctrl+Shift+F", "Show or hide filters"),
    (
        "Ctrl+1 to Ctrl+8",
        "Dashboard, Inbox, Today, Upcoming, All, Projects, Completed, Tags",
    ),
    ("Ctrl+,", "Settings"),
    ("F1 or ?", "Keyboard shortcuts"),
];

/// Maps a key press to a shortcut. `captured` is whether a widget (such as a
/// focused text input) already handled the key.
#[must_use]
pub fn resolve(key: &Key, modifiers: Modifiers, captured: bool) -> Option<Shortcut> {
    if modifiers.command() && !modifiers.alt() {
        if let Key::Named(Named::Enter) = key {
            return Some(Shortcut::Save);
        }
        let Key::Character(character) = key.as_ref() else {
            return None;
        };
        let character = character.to_ascii_lowercase();
        let shift = modifiers.shift();
        return match character.as_str() {
            "n" if shift => Some(Shortcut::NewProject),
            "n" => Some(Shortcut::NewTask),
            "f" if shift => Some(Shortcut::ToggleFilters),
            "f" => Some(Shortcut::FocusSearch),
            "l" => Some(Shortcut::FocusQuickAdd),
            "s" => Some(Shortcut::Save),
            "r" => Some(Shortcut::Sync),
            "," => Some(Shortcut::Settings),
            digit if !shift => digit
                .parse::<usize>()
                .ok()
                .filter(|number| (1..=8).contains(number))
                .map(|number| Shortcut::Navigate(number - 1)),
            _ => None,
        };
    }
    match key {
        Key::Named(Named::Escape) => Some(Shortcut::Close),
        Key::Named(Named::F5) => Some(Shortcut::Sync),
        Key::Named(Named::F1) => Some(Shortcut::Help),
        Key::Character(character) if !captured && !modifiers.command() => {
            match character.as_str() {
                "/" => Some(Shortcut::FocusSearch),
                "?" => Some(Shortcut::Help),
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn character(value: &str) -> Key {
        Key::Character(value.into())
    }

    #[test]
    fn command_shortcuts_work_while_typing() {
        assert_eq!(
            resolve(&character("n"), Modifiers::COMMAND, true),
            Some(Shortcut::NewTask)
        );
        assert_eq!(
            resolve(&character("N"), Modifiers::COMMAND | Modifiers::SHIFT, true),
            Some(Shortcut::NewProject)
        );
        assert_eq!(
            resolve(&character("s"), Modifiers::COMMAND, true),
            Some(Shortcut::Save)
        );
        assert_eq!(
            resolve(&Key::Named(Named::Enter), Modifiers::COMMAND, true),
            Some(Shortcut::Save)
        );
        assert_eq!(
            resolve(&character("3"), Modifiers::COMMAND, false),
            Some(Shortcut::Navigate(2))
        );
        assert_eq!(resolve(&character("9"), Modifiers::COMMAND, false), None);
    }

    #[test]
    fn plain_keys_do_not_interrupt_typing() {
        assert_eq!(
            resolve(&character("/"), Modifiers::empty(), false),
            Some(Shortcut::FocusSearch)
        );
        assert_eq!(resolve(&character("/"), Modifiers::empty(), true), None);
        assert_eq!(resolve(&character("n"), Modifiers::empty(), false), None);
        assert_eq!(
            resolve(&Key::Named(Named::Escape), Modifiers::empty(), true),
            Some(Shortcut::Close)
        );
    }

    #[test]
    fn alt_combinations_are_left_alone() {
        assert_eq!(
            resolve(&character("n"), Modifiers::COMMAND | Modifiers::ALT, false),
            None
        );
    }
}
