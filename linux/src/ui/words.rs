//! Preferences › Words: names and terms the model gets wrong, and what to
//! write instead. Applied to every dictation as it finishes.

use std::{cell::RefCell, rc::Rc};

use adw::prelude::*;

use crate::{app::App, settings::Replacement};

pub fn page(app: &Rc<App>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title("Words")
        .icon_name("accessories-dictionary-symbolic")
        .name("words")
        .build();

    let add = adw::PreferencesGroup::builder()
        .title("Words")
        .description(
            "When yawp hears the words on the left, it writes the ones on the right. \
             Case and punctuation around them don't matter. Leave the right empty to drop a word.",
        )
        .build();
    let heard = adw::EntryRow::builder().title("Heard as").build();
    let write = adw::EntryRow::builder().title("Write instead").build();
    let button = gtk::Button::builder()
        .label("Add")
        .halign(gtk::Align::End)
        .margin_top(12)
        .sensitive(false)
        .build();
    button.add_css_class("line");
    add.add(&heard);
    add.add(&write);
    add.add(&button);
    page.add(&add);

    let list = adw::PreferencesGroup::new();
    page.add(&list);
    let shown: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::default();
    fill(app, &list, &shown);

    let empty = button.clone();
    heard.connect_changed(move |entry| empty.set_sensitive(!entry.text().trim().is_empty()));
    let weak = Rc::downgrade(app);
    let (from, to) = (heard.clone(), write.clone());
    let submit = move || {
        let Some(app) = weak.upgrade() else { return };
        let replacement = Replacement {
            from: from.text().trim().to_owned(),
            to: to.text().trim().to_owned(),
        };
        if replacement.from.is_empty() {
            return;
        }
        app.update_settings(|s| {
            s.replacements
                .retain(|r| !r.from.eq_ignore_ascii_case(&replacement.from));
            s.replacements.push(replacement);
        });
        from.set_text("");
        to.set_text("");
        from.grab_focus();
        fill(&app, &list, &shown);
    };
    let on_click = submit.clone();
    button.connect_clicked(move |_| on_click());
    let on_enter = submit.clone();
    heard.connect_entry_activated(move |_| on_enter());
    write.connect_entry_activated(move |_| submit());
    page
}

/// Shows the saved replacements, newest first, each with a remove button.
fn fill(app: &Rc<App>, list: &adw::PreferencesGroup, shown: &Rc<RefCell<Vec<adw::ActionRow>>>) {
    for row in shown.borrow_mut().drain(..) {
        list.remove(&row);
    }
    let replacements = app.settings().replacements;
    list.set_title(if replacements.is_empty() {
        ""
    } else {
        "Your words"
    });
    for replacement in replacements.iter().rev() {
        let to = if replacement.to.is_empty() {
            "(removed)"
        } else {
            replacement.to.as_str()
        };
        let row = adw::ActionRow::builder()
            .title(&replacement.from)
            .subtitle(to)
            .use_markup(false)
            .build();
        let remove = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text("Remove")
            .valign(gtk::Align::Center)
            .build();
        remove.add_css_class("flat");
        remove.add_css_class("trash");
        remove.update_property(&[gtk::accessible::Property::Label(&format!(
            "Remove {}",
            replacement.from
        ))]);
        row.add_suffix(&remove);
        let weak = Rc::downgrade(app);
        let (from, group, rows) = (replacement.from.clone(), list.clone(), Rc::clone(shown));
        remove.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            app.update_settings(|s| s.replacements.retain(|r| r.from != from));
            fill(&app, &group, &rows);
        });
        list.add(&row);
        shown.borrow_mut().push(row);
    }
}
