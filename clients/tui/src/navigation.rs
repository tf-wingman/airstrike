//! Navigation is local. The server remains authoritative for runnable work and permissions.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Top-level pages available within one Target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Workspace {
    Overview,
    Matrix,
    Cases,
    Campaigns,
    Runs,
    Hosts,
    Agents,
    Programs,
    Incidents,
}

impl Workspace {
    pub const ALL: [Self; 9] = [
        Self::Overview,
        Self::Matrix,
        Self::Cases,
        Self::Campaigns,
        Self::Runs,
        Self::Hosts,
        Self::Agents,
        Self::Programs,
        Self::Incidents,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Matrix => "Spec Matrices",
            Self::Cases => "Test Cases",
            Self::Campaigns => "Campaigns",
            Self::Runs => "Runs",
            Self::Hosts => "Resources",
            Self::Agents => "Agents",
            Self::Programs => "Programs",
            Self::Incidents => "Incidents",
        }
    }

    pub const fn page_key(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Matrix => "matrix",
            Self::Cases => "cases",
            Self::Campaigns => "campaigns",
            Self::Runs => "runs",
            Self::Hosts => "hosts",
            Self::Agents => "agents",
            Self::Programs => "programs",
            Self::Incidents => "incidents",
        }
    }

    pub fn digit(self) -> char {
        // Keep the existing number keys. 7 toggles the chat panel.
        b"123456890"[self as usize] as char
    }

    pub fn shortcut(active: Self, key: KeyEvent) -> Option<Self> {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        match key.code {
            KeyCode::Tab => Some(Self::ALL[(active as usize + 1) % Self::ALL.len()]),
            KeyCode::BackTab => {
                Some(Self::ALL[(active as usize + Self::ALL.len() - 1) % Self::ALL.len()])
            }
            KeyCode::Char('m') => Some(Self::Matrix),
            KeyCode::Char('h') => Some(Self::Hosts),
            KeyCode::Char(c) => Self::ALL.into_iter().find(|page| page.digit() == c),
            _ => None,
        }
    }
}

/// Focus follows the identity of a row across live insertions and reordering.
/// If a row disappears, only explicit navigation can arm another row for action.
#[derive(Debug, Clone, Default)]
pub struct Cursor {
    anchor: Option<String>,
    offset: usize,
}

impl Cursor {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn select(&mut self, key: impl Into<String>) {
        self.anchor = Some(key.into());
    }

    pub fn anchored_on(&self, key: &str) -> bool {
        self.anchor.as_deref() == Some(key)
    }

    pub fn selected(&self, keys: &[&str]) -> Option<usize> {
        match self.anchor.as_deref() {
            Some(key) => keys.iter().position(|k| *k == key),
            None => (!keys.is_empty()).then_some(0),
        }
    }

    pub fn navigate(&mut self, keys: &[&str], page_size: usize, code: KeyCode) -> bool {
        let last = keys.len().saturating_sub(1);
        let index = self.selected(keys).unwrap_or(0);
        let position = match code {
            KeyCode::Up | KeyCode::Char('k') => index.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => (index + 1).min(last),
            KeyCode::PageUp => index.saturating_sub(page_size.max(1)),
            KeyCode::PageDown => index.saturating_add(page_size.max(1)).min(last),
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => return false,
        };
        self.anchor = keys.get(position).map(|key| (*key).to_owned());
        true
    }

    /// Returns the index in the entire filtered list and the visible window.
    pub fn window(
        &mut self,
        keys: &[&str],
        height: usize,
    ) -> (Option<usize>, std::ops::Range<usize>) {
        let selected = self.selected(keys);
        if let Some(i) = selected {
            if self.anchor.is_none() {
                self.select(keys[i]);
            }
            let height = height.max(1);
            self.offset = self.offset.clamp((i + 1).saturating_sub(height), i);
        }
        self.offset = self.offset.min(keys.len().saturating_sub(height));
        (
            selected,
            self.offset..self.offset.saturating_add(height).min(keys.len()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_keys_are_unique_and_wrap() {
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        for page in Workspace::ALL {
            assert_eq!(
                Workspace::shortcut(Workspace::Overview, key(KeyCode::Char(page.digit()))),
                Some(page)
            );
        }
        for c in ['c', '7'] {
            assert_eq!(
                Workspace::shortcut(Workspace::Hosts, key(KeyCode::Char(c))),
                None
            );
        }
        assert_eq!(
            Workspace::shortcut(Workspace::Hosts, key(KeyCode::Tab)),
            Some(Workspace::Agents)
        );
        assert_eq!(Workspace::Agents.digit(), '8');
        assert_eq!(
            Workspace::shortcut(Workspace::Incidents, key(KeyCode::Tab)),
            Some(Workspace::Overview)
        );
        assert_eq!(
            Workspace::shortcut(Workspace::Overview, key(KeyCode::BackTab)),
            Some(Workspace::Incidents)
        );
        assert_eq!(
            Workspace::shortcut(
                Workspace::Hosts,
                KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)
            ),
            None
        );
    }

    #[test]
    fn a_refresh_cannot_redirect_an_action() {
        let mut cursor = Cursor::default();
        assert_eq!(cursor.window(&["run-a", "run-b"], 2), (Some(0), 0..2));
        assert_eq!(
            cursor.window(&["run-c", "run-a", "run-b"], 1),
            (Some(1), 1..2)
        );
        assert_eq!(cursor.selected(&["run-b"]), None);
        assert!(!cursor.navigate(&["run-b"], 1, KeyCode::Enter));
        assert_eq!(cursor.selected(&["run-b"]), None);
        cursor.navigate(&["run-b"], 1, KeyCode::Down);
        assert_eq!(cursor.selected(&["run-b"]), Some(0));
    }

    #[test]
    fn page_and_resize_keep_the_selected_row_visible() {
        let mut cursor = Cursor::default();
        assert_eq!(cursor.window(&[], 0), (None, 0..0));
        let keys = &["a", "b", "c", "d", "e", "f"];
        cursor.navigate(keys, 3, KeyCode::PageDown);
        assert_eq!(cursor.window(keys, 3), (Some(3), 1..4));
        cursor.navigate(keys, 3, KeyCode::End);
        assert_eq!(cursor.window(keys, 2), (Some(5), 4..6));
        assert_eq!(cursor.window(keys, 50), (Some(5), 0..6));
        cursor.navigate(keys, 3, KeyCode::Home);
        assert_eq!(cursor.window(keys, 2), (Some(0), 0..2));
    }
}
