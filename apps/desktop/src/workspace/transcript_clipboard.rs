//! Orders transcript Copy actions across workspace windows.

use std::rc::{Rc, Weak};

use gpui_kit::{App, ClipboardItem, Context, Global, SharedString, Window, component::menu::PopupMenu};

struct Pending(Weak<()>);

impl Global for Pending {}

pub(super) struct Intent(Rc<()>);

impl Intent {
    pub(super) fn begin(cx: &mut App) -> Self {
        let intent = Rc::new(());
        cx.set_global(Pending(Rc::downgrade(&intent)));
        Self(intent)
    }

    pub(super) fn finish(self, text: SharedString, cx: &mut App) {
        if cx
            .try_global::<Pending>()
            .is_some_and(|pending| pending.0.ptr_eq(&Rc::downgrade(&self.0)))
        {
            write(text.to_string(), cx);
        }
    }
}

pub(super) fn cancel(cx: &mut App) {
    if cx.has_global::<Pending>() {
        cx.global_mut::<Pending>().0 = Weak::new();
    }
}

pub(super) fn write(text: String, cx: &mut App) {
    cancel(cx);
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

pub(super) fn selection_menu(menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    crate::ui::message_text::selection_menu_with(menu, window, cx, write)
}
