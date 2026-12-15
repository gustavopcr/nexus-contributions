//! A queued row's Send now or take back (`code_dock.rs`). While its request is out, the row dims and a second press
//! does nothing (`Dock::acting`). Any answer lets the rows take presses again. A failure passes over the composer
//! (`ComposerFrame::pass_note`): it is about a row that has moved on, not about what the person is writing.

use super::{View, Workspace};

impl Workspace {
    /// A command answered: the queued rows take presses again.
    pub(super) fn queue_actions_answered(&mut self) {
        if let View::Code(view) = &mut self.view {
            view.dock.acting.clear();
        }
    }
}

#[cfg(test)]
#[path = "queue_actions_tests.rs"]
mod tests;
