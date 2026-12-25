//! Preferences › Words: names and terms with what they are misheard as, and other
//! replacements. Applied to every dictation as it finishes.

use std::{cell::RefCell, rc::Rc};

use adw::prelude::*;

use crate::app::App;

pub fn page(app: &Rc<App>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title("Words")
        .icon_name("accessories-dictionary-symbolic")
        .name("words")
        .build();
    let lists = Rc::new(Lists::default());
    add_vocabulary_section(app, &page, &lists);
    add_replacement_section(app, &page, &lists);
    lists.fill(app);
    page
}

/// The names and terms, each with an optional list of what yawp hears instead.
fn add_vocabulary_section(app: &Rc<App>, page: &adw::PreferencesPage, lists: &Rc<Lists>) {
    let group = adw::PreferencesGroup::builder()
        .title("Personal vocabulary")
        .description(
            "Names, places, and terms you use often. Parakeet listens for them, and Auto-clean \
             spells them right. If yawp still hears one as something else, say what: it then \
             writes your word instead. Separate several with commas.",
        )
        .build();
    let word = adw::EntryRow::builder().title("Name or term").build();
    let heard = adw::EntryRow::builder()
        .title("Also heard as (optional)")
        .build();
    let button = add_button();
    group.add(&word);
    group.add(&heard);
    group.add(&button);
    page.add(&group);
    page.add(&lists.words.group);

    let (add, mishearings) = (button.clone(), heard.clone());
    word.connect_changed(move |entry| {
        let words = separated(&entry.text());
        add.set_sensitive(!words.is_empty());
        // With several, it would be unclear whose mishearings these are.
        mishearings.set_sensitive(words.len() <= 1);
    });
    let weak = Rc::downgrade(app);
    let (word_entry, heard_entry) = (word.clone(), heard.clone());
    let lists = Rc::clone(lists);
    let submit = move || {
        let Some(app) = weak.upgrade() else { return };
        let words = separated(&word_entry.text());
        let mishearings = separated(&heard_entry.text());
        match words.as_slice() {
            [] => return,
            [word] => app.update_settings(|s| s.remember(word, &mishearings)),
            several => app.update_settings(|s| {
                for word in several {
                    s.remember(word, &[]);
                }
            }),
        }
        word_entry.set_text("");
        heard_entry.set_text("");
        word_entry.grab_focus();
        lists.fill(&app);
    };
    on_submit(&button, [&word, &heard], submit);
}

fn add_replacement_section(app: &Rc<App>, page: &adw::PreferencesPage, lists: &Rc<Lists>) {
    let group = adw::PreferencesGroup::builder()
        .title("Exact replacements")
        .description(
            "For anything else: when yawp hears the words on the left, it writes the ones on the \
             right. Case and punctuation around them don't matter. Leave the right empty to drop \
             a word.",
        )
        .build();
    let heard = adw::EntryRow::builder().title("Heard as").build();
    let write = adw::EntryRow::builder().title("Write instead").build();
    let button = add_button();
    group.add(&heard);
    group.add(&write);
    group.add(&button);
    page.add(&group);
    page.add(&lists.replacements.group);

    let add = button.clone();
    heard.connect_changed(move |entry| add.set_sensitive(!entry.text().trim().is_empty()));
    let weak = Rc::downgrade(app);
    let (from, to) = (heard.clone(), write.clone());
    let lists = Rc::clone(lists);
    let submit = move || {
        let Some(app) = weak.upgrade() else { return };
        let (heard, written) = (from.text(), to.text());
        if heard.trim().is_empty() {
            return;
        }
        app.update_settings(|s| s.replace_with(heard.trim(), written.trim()));
        from.set_text("");
        to.set_text("");
        from.grab_focus();
        lists.fill(&app);
    };
    on_submit(&button, [&heard, &write], submit);
}

fn add_button() -> gtk::Button {
    let button = gtk::Button::builder()
        .label("Add")
        .halign(gtk::Align::End)
        .margin_top(12)
        .sensitive(false)
        .build();
    button.add_css_class("line");
    button
}

/// Runs `submit` for the button, and for Enter in either entry.
fn on_submit(
    button: &gtk::Button,
    entries: [&adw::EntryRow; 2],
    submit: impl Fn() + Clone + 'static,
) {
    for entry in entries {
        let submit = submit.clone();
        entry.connect_entry_activated(move |_| submit());
    }
    button.connect_clicked(move |_| submit());
}

/// What is between the commas of `text`.
fn separated(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The two lists of what is saved. They are filled together: a replacement that
/// writes a word of the vocabulary is shown with that word.
#[derive(Default)]
struct Lists {
    words: List,
    replacements: List,
}

#[derive(Default)]
struct List {
    group: adw::PreferencesGroup,
    rows: RefCell<Vec<gtk::Widget>>,
}

impl List {
    fn clear(&self, title: &str) {
        for row in self.rows.borrow_mut().drain(..) {
            self.group.remove(&row);
        }
        self.group.set_title(title);
    }

    fn add(&self, row: &impl IsA<gtk::Widget>) {
        self.group.add(row);
        self.rows.borrow_mut().push(row.clone().upcast());
    }
}

impl Lists {
    /// Shows what is saved, newest first, each with a remove button.
    fn fill(self: &Rc<Self>, app: &Rc<App>) {
        let settings = app.settings();
        self.words.clear(if settings.vocabulary.is_empty() {
            ""
        } else {
            "Your vocabulary"
        });
        for word in settings.vocabulary.iter().rev() {
            let heard: Vec<&str> = settings.heard_as(word).collect();
            let target = word.clone();
            let remove = self.remove_button(app, word, move |s| s.forget(&target));
            if heard.is_empty() {
                let row = plain_row(word);
                row.add_suffix(&remove);
                self.words.add(&row);
                continue;
            }
            let row = adw::ExpanderRow::builder()
                .use_markup(false)
                .title(word)
                .subtitle(format!("Also heard as {}", heard.join(", ")))
                .build();
            row.add_suffix(&remove);
            for from in heard {
                let inner = plain_row(from);
                let target = from.to_owned();
                inner.add_suffix(&self.remove_button(app, from, move |s| {
                    s.replacements.retain(|r| r.from != target);
                }));
                row.add_row(&inner);
            }
            self.words.add(&row);
        }

        let loose: Vec<_> = settings.loose_replacements().collect();
        self.replacements.clear(if loose.is_empty() {
            ""
        } else {
            "Your replacements"
        });
        for replacement in loose.into_iter().rev() {
            let row = plain_row(&replacement.from);
            row.set_subtitle(if replacement.to.is_empty() {
                "(removed)"
            } else {
                &replacement.to
            });
            let from = replacement.from.clone();
            row.add_suffix(&self.remove_button(app, &replacement.from, move |s| {
                s.replacements.retain(|r| r.from != from);
            }));
            self.replacements.add(&row);
        }
    }

    /// A bin that takes `name` out of the settings with `change`.
    fn remove_button(
        self: &Rc<Self>,
        app: &Rc<App>,
        name: &str,
        change: impl Fn(&mut crate::settings::Settings) + 'static,
    ) -> gtk::Button {
        let remove = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text("Remove")
            .valign(gtk::Align::Center)
            .build();
        remove.add_css_class("flat");
        remove.add_css_class("trash");
        remove.update_property(&[gtk::accessible::Property::Label(&format!("Remove {name}"))]);
        let (app, lists) = (Rc::downgrade(app), Rc::downgrade(self));
        remove.connect_clicked(move |_| {
            if let (Some(app), Some(lists)) = (app.upgrade(), lists.upgrade()) {
                app.update_settings(&change);
                lists.fill(&app);
            }
        });
        remove
    }
}

fn plain_row(title: &str) -> adw::ActionRow {
    adw::ActionRow::builder()
        .use_markup(false)
        .title(title)
        .build()
}
