//! Choosing, naming and deleting the folders pages are kept in. A folder is a
//! real directory, one level deep, and a page need not be in any (DECISIONS.md D63).

use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::pango;

use crate::{app::App, pages};

/// Told the folder that was chosen, or `None` for no folder.
type Choose = Rc<dyn Fn(Option<&str>)>;

/// Makes `button` open the list of folders. The one named by `current` is left
/// out, and "No folder" offered when there is one; `choose` gets the answer.
pub fn offer(
    button: &gtk::MenuButton,
    app: &Weak<App>,
    current: impl Fn() -> Option<String> + 'static,
    choose: impl Fn(Option<&str>) + 'static,
) {
    let app = app.clone();
    let choose: Choose = Rc::new(choose);
    // Built each time it opens, as folders come and go in other programs too.
    button.set_create_popup_func(move |button| {
        let Some(app) = app.upgrade() else { return };
        let folders = match app.pages_root().and_then(|root| pages::folders(&root)) {
            Ok(folders) => folders,
            Err(e) => {
                app.toast(&format!("Your folders could not be read: {e}"));
                Vec::new()
            }
        };
        let current = current();
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let popover = gtk::Popover::builder().has_arrow(false).build();
        popover.add_css_class("menu");
        popover.add_css_class("folders");
        let add = |label: &str, run: Box<dyn Fn()>| {
            let text = gtk::Label::builder()
                .label(label)
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::End)
                .max_width_chars(32)
                .build();
            let item = gtk::Button::builder().child(&text).build();
            item.add_css_class("flat");
            let popover = popover.downgrade();
            item.connect_clicked(move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
                run();
            });
            list.append(&item);
        };
        if current.is_some() {
            let choose = Rc::clone(&choose);
            add("No folder", Box::new(move || choose(None)));
        }
        for folder in folders {
            if current.as_ref() != Some(&folder) {
                let choose = Rc::clone(&choose);
                add(&folder.clone(), Box::new(move || choose(Some(&folder))));
            }
        }
        if list.first_child().is_some() {
            list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        let choose = Rc::clone(&choose);
        let weak = Rc::downgrade(&app);
        let near = button.downgrade();
        add(
            "New folder…",
            Box::new(move || {
                let Some(near) = near.upgrade() else { return };
                let choose = Rc::clone(&choose);
                create(&near, &weak, move |name| choose(Some(name)));
            }),
        );
        popover.set_child(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .propagate_natural_width(true)
                .max_content_height(360)
                .child(&list)
                .build(),
        ));
        button.set_popover(Some(&popover));
    });
}

/// Asks for a new folder's name, makes it, and tells `done`.
pub fn create(near: &impl IsA<gtk::Widget>, app: &Weak<App>, done: impl Fn(&str) + 'static) {
    let app = app.clone();
    ask_name(near, "New folder", "", "Create", move |name| {
        let Some(app) = app.upgrade() else { return };
        match app
            .pages_root()
            .and_then(|root| pages::create_folder(&root, name))
        {
            Ok(made) => done(&made),
            Err(e) => app.toast(&format!("Could not make the folder: {e}")),
        }
    });
}

/// Asks for a new name for `folder`, gives it, and tells `done`.
pub fn rename(
    near: &impl IsA<gtk::Widget>,
    app: &Weak<App>,
    folder: &str,
    done: impl Fn(&str) + 'static,
) {
    let app = app.clone();
    let from = folder.to_owned();
    ask_name(near, "Rename folder", folder, "Rename", move |name| {
        let Some(app) = app.upgrade() else { return };
        match app
            .pages_root()
            .and_then(|root| pages::rename_folder(&root, &from, name))
        {
            Ok(now) => done(&now),
            Err(e) => app.toast(&format!("Could not rename the folder: {e}")),
        }
    });
}

/// Asks before deleting `folder`; its pages stay, without one.
pub fn delete(
    near: &impl IsA<gtk::Widget>,
    app: &Weak<App>,
    folder: &str,
    done: impl Fn() + 'static,
) {
    let confirm = adw::AlertDialog::builder()
        .heading(format!("Delete the folder “{folder}”?"))
        .body("Its pages are kept, without a folder.")
        .close_response("cancel")
        .default_response("cancel")
        .build();
    confirm.add_responses(&[("cancel", "Cancel"), ("delete", "Delete folder")]);
    confirm.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    let app = app.clone();
    let folder = folder.to_owned();
    confirm.connect_response(Some("delete"), move |_, _| {
        let Some(app) = app.upgrade() else { return };
        if let Err(e) = app
            .pages_root()
            .and_then(|root| pages::delete_folder(&root, &folder))
        {
            app.toast(&format!("Could not delete the folder: {e}"));
        }
        done();
    });
    confirm.present(Some(near));
}

fn ask_name(
    near: &impl IsA<gtk::Widget>,
    heading: &str,
    name: &str,
    action: &str,
    done: impl Fn(&str) + 'static,
) {
    let entry = gtk::Entry::builder()
        .text(name)
        .activates_default(true)
        .build();
    entry.update_property(&[gtk::accessible::Property::Label("Folder name")]);
    let ask = adw::AlertDialog::builder()
        .heading(heading)
        .extra_child(&entry)
        .close_response("cancel")
        .default_response("ok")
        .build();
    ask.add_responses(&[("cancel", "Cancel"), ("ok", action)]);
    ask.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    ask.set_response_enabled("ok", false);
    let before = name.to_owned();
    let dialog = ask.downgrade();
    entry.connect_changed(move |entry| {
        if let Some(dialog) = dialog.upgrade() {
            let named = pages::file_title(&entry.text()).is_some_and(|name| name != before);
            dialog.set_response_enabled("ok", named);
        }
    });
    let typed = entry.clone();
    ask.connect_response(Some("ok"), move |_, _| done(&typed.text()));
    ask.present(Some(near));
    entry.grab_focus();
}
