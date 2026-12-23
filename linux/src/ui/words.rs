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

    add_vocabulary_section(app, &page);

    let add = adw::PreferencesGroup::builder()
        .title("Exact replacements")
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

fn add_vocabulary_section(app: &Rc<App>, page: &adw::PreferencesPage) {
    let vocab_group = adw::PreferencesGroup::builder()
        .title("Personal vocabulary")
        .description(
            "Names, places, and terms you use often. Parakeet listens for them, and Auto-clean \
             spells them right. Separate multiple entries with commas.",
        )
        .build();
    let vocab_entry = adw::EntryRow::builder().title("Names or terms").build();
    let vocab_add = gtk::Button::builder()
        .label("Add")
        .halign(gtk::Align::End)
        .margin_top(12)
        .sensitive(false)
        .build();
    vocab_add.add_css_class("line");
    vocab_group.add(&vocab_entry);
    vocab_group.add(&vocab_add);
    page.add(&vocab_group);

    let vocab_list = adw::PreferencesGroup::new();
    page.add(&vocab_list);
    let shown_vocab: Rc<RefCell<Vec<adw::ActionRow>>> = Rc::default();
    fill_vocab(app, &vocab_list, &shown_vocab);

    let empty_vocab = vocab_add.clone();
    vocab_entry
        .connect_changed(move |entry| empty_vocab.set_sensitive(!entry.text().trim().is_empty()));
    let weak = Rc::downgrade(app);
    let entry_ref = vocab_entry.clone();
    let submit_vocab = move || {
        let Some(app) = weak.upgrade() else { return };
        let terms: Vec<String> = entry_ref
            .text()
            .split([',', '\n'])
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        if terms.is_empty() {
            return;
        }
        app.update_settings(|s| {
            for term in terms {
                if !s
                    .vocabulary
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(&term))
                {
                    s.vocabulary.push(term);
                }
            }
        });
        entry_ref.set_text("");
        entry_ref.grab_focus();
        fill_vocab(&app, &vocab_list, &shown_vocab);
    };
    let on_vocab_click = submit_vocab.clone();
    vocab_add.connect_clicked(move |_| on_vocab_click());
    vocab_entry.connect_entry_activated(move |_| submit_vocab());
}

/// Shows the saved personal vocabulary, newest first, each with a remove button.
fn fill_vocab(
    app: &Rc<App>,
    list: &adw::PreferencesGroup,
    shown: &Rc<RefCell<Vec<adw::ActionRow>>>,
) {
    for row in shown.borrow_mut().drain(..) {
        list.remove(&row);
    }
    let vocabulary = app.settings().vocabulary;
    list.set_title(if vocabulary.is_empty() {
        ""
    } else {
        "Your vocabulary"
    });
    for term in vocabulary.iter().rev() {
        let row = adw::ActionRow::builder()
            .title(term)
            .use_markup(false)
            .build();
        let remove = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text("Remove")
            .valign(gtk::Align::Center)
            .build();
        remove.add_css_class("flat");
        remove.add_css_class("trash");
        remove.update_property(&[gtk::accessible::Property::Label(&format!("Remove {term}"))]);
        row.add_suffix(&remove);
        let weak = Rc::downgrade(app);
        let (target, group, rows) = (term.clone(), list.clone(), Rc::clone(shown));
        remove.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            app.update_settings(|s| s.vocabulary.retain(|v| v != &target));
            fill_vocab(&app, &group, &rows);
        });
        list.add(&row);
        shown.borrow_mut().push(row);
    }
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
