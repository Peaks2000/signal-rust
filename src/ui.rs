// SPDX-License-Identifier: AGPL-3.0-only

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use async_channel::{Receiver, Sender};
use gtk::{gdk, gio, glib, pango, prelude::*};
use qrcode::{Color, QrCode};
use zeroize::Zeroizing;

use crate::model::{
    Attachment, Command, Conversation, Event, Message, Thread, clock, day, list_date,
};

#[derive(Default)]
struct Draft {
    text: String,
    file: Option<PathBuf>,
}

#[derive(Default)]
struct State {
    existing: bool,
    linking: bool,
    conversations: Vec<Conversation>,
    shown: Vec<Thread>,
    history: Option<Vec<Message>>,
    drafts: HashMap<Thread, Draft>,
    selected: Option<Thread>,
    pending: Option<Thread>,
    notice_number: u32,
}

struct SearchDialog {
    dialog: gtk::Window,
    submit: gtk::Button,
    entry: gtk::Entry,
    error: gtk::Label,
}

struct Ui {
    window: gtk::ApplicationWindow,
    pages: gtk::Stack,
    notice: gtk::Label,
    auth_title: gtk::Label,
    auth_hint: gtk::Label,
    passphrase: gtk::PasswordEntry,
    confirm: gtk::PasswordEntry,
    unlock: gtk::Button,
    device_name: gtk::Entry,
    qr: gtk::Picture,
    pairing: gtk::Button,
    cancel: gtk::Button,
    status: gtk::Label,
    sync_contacts: gtk::Button,
    search: gtk::SearchEntry,
    rows: gtk::ListBox,
    empty_search: gtk::Label,
    new_chat: gtk::Button,
    chat: gtk::Stack,
    header_avatar: gtk::Label,
    header_title: gtk::Label,
    header_hint: gtk::Label,
    timeline: gtk::Box,
    scroll: gtk::ScrolledWindow,
    composer: gtk::TextView,
    compose_placeholder: gtk::Label,
    file: gtk::Button,
    attach: gtk::Button,
    send: gtk::Button,
    commands: Sender<Command>,
    state: RefCell<State>,
    updating: Cell<bool>,
    refresh_scheduled: Cell<bool>,
    search_dialog: RefCell<Option<SearchDialog>>,
}

pub fn build(app: &gtk::Application, commands: Sender<Command>, events: Receiver<Event>) {
    let display = gdk::Display::default().expect("GTK display");
    let provider = gtk::CssProvider::new();
    provider.load_from_data(include_str!("style.css"));
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Signal Rust")
        .default_width(1050)
        .default_height(720)
        .width_request(665)
        .height_request(535)
        .build();
    window.add_css_class("signal-rust");
    window.set_icon_name(Some(crate::APP_ID));
    let titlebar = gtk::HeaderBar::new();
    titlebar.set_title_widget(Some(&label("Signal Rust", &["app-name"])));
    let sync_contacts = icon("view-refresh-symbolic", "Sync contacts");
    sync_contacts.set_visible(false);
    titlebar.pack_end(&sync_contacts);
    window.set_titlebar(Some(&titlebar));

    let base = vertical(0);
    let notice = label("", &["notice"]);
    notice.set_visible(false);
    notice.set_wrap(true);
    notice.set_margin_top(8);
    notice.set_margin_bottom(4);
    notice.set_margin_start(12);
    notice.set_margin_end(12);
    base.append(&notice);
    let pages = gtk::Stack::new();
    pages.set_vexpand(true);
    pages.set_hhomogeneous(false);
    pages.set_vhomogeneous(false);
    base.append(&pages);
    window.set_child(Some(&base));

    let auth = vertical(11);
    auth.set_size_request(385, -1);
    auth.set_halign(gtk::Align::Center);
    auth.set_valign(gtk::Align::Center);
    auth.add_css_class("auth-card");
    let logo = gdk::Texture::from_bytes(&glib::Bytes::from_static(include_bytes!(
        "../assets/signal-64.png"
    )))
    .expect("bundled Signal logo");
    let mark = gtk::Image::from_paintable(Some(&logo));
    mark.set_pixel_size(64);
    mark.set_halign(gtk::Align::Center);
    auth.append(&mark);
    let auth_title = label("Signal Rust", &["title"]);
    auth.append(&auth_title);
    let auth_hint = label("", &["muted"]);
    auth_hint.set_max_width_chars(42);
    auth_hint.set_wrap(true);
    auth_hint.set_justify(gtk::Justification::Center);
    auth.append(&auth_hint);
    let passphrase = gtk::PasswordEntry::new();
    passphrase.set_placeholder_text(Some("Profile passphrase"));
    passphrase.set_show_peek_icon(true);
    auth.append(&passphrase);
    let confirm = gtk::PasswordEntry::new();
    confirm.set_placeholder_text(Some("Confirm passphrase"));
    auth.append(&confirm);
    let unlock = button("Create encrypted profile", &["primary"]);
    auth.append(&unlock);
    let device_name = gtk::Entry::new();
    device_name.set_text("Signal Rust");
    device_name.set_placeholder_text(Some("Device name"));
    device_name.set_max_length(40);
    device_name.set_activates_default(true);
    auth.append(&device_name);
    let qr = gtk::Picture::new();
    qr.set_can_shrink(true);
    qr.set_size_request(232, 232);
    qr.set_halign(gtk::Align::Center);
    qr.set_alternative_text(Some(
        "Scan this QR code from the Linked Devices screen on your phone",
    ));
    auth.append(&qr);
    let pairing = button("Generate QR code", &["primary"]);
    auth.append(&pairing);
    let cancel = button("Cancel pairing", &["quiet"]);
    auth.append(&cancel);
    let auth_scroll = gtk::ScrolledWindow::new();
    auth_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    auth_scroll.set_child(Some(&auth));
    pages.add_named(&auth_scroll, Some("setup"));

    let layout = gtk::Paned::new(gtk::Orientation::Horizontal);
    layout.set_position(313);
    layout.set_resize_start_child(false);
    layout.set_shrink_start_child(false);
    layout.set_shrink_end_child(false);
    pages.add_named(&layout, Some("inbox"));

    let sidebar = vertical(0);
    sidebar.set_size_request(220, -1);
    sidebar.add_css_class("sidebar");
    let sidebar_head = horizontal(8);
    sidebar_head.add_css_class("sidebar-heading");
    let title = left_label("Chats", &["sidebar-title"]);
    title.set_hexpand(true);
    sidebar_head.append(&title);
    let new_chat = icon("document-edit-symbolic", "New chat");
    sidebar_head.append(&new_chat);
    sidebar.append(&sidebar_head);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search conversations"));
    search.add_css_class("chat-search");
    sidebar.append(&search);
    let rows = gtk::ListBox::new();
    rows.set_selection_mode(gtk::SelectionMode::Single);
    rows.add_css_class("conversations");
    let empty_search = label("No conversations", &["muted", "small"]);
    empty_search.set_margin_top(18);
    rows.set_placeholder(Some(&empty_search));
    let sidebar_scroll = gtk::ScrolledWindow::new();
    sidebar_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    sidebar_scroll.set_vexpand(true);
    sidebar_scroll.set_child(Some(&rows));
    sidebar.append(&sidebar_scroll);
    let footer = horizontal(5);
    footer.add_css_class("sidebar-footer");
    let status = left_label("", &["small", "status"]);
    status.set_hexpand(true);
    footer.append(&status);
    sidebar.append(&footer);
    layout.set_start_child(Some(&sidebar));

    let chat = gtk::Stack::new();
    chat.set_hexpand(true);
    chat.set_size_request(350, -1);
    let no_chat = centered(
        "Select a conversation",
        "Open a chat from the sidebar or start a new one.",
    );
    chat.add_named(&no_chat, Some("unselected"));
    let open_chat = vertical(0);
    let header = horizontal(11);
    header.add_css_class("chat-head");
    let header_avatar = avatar("", 42);
    header.append(&header_avatar);
    let header_text = vertical(2);
    header_text.set_hexpand(true);
    let header_title = left_label("", &["chat-title"]);
    header_title.set_ellipsize(pango::EllipsizeMode::End);
    header_text.append(&header_title);
    let header_hint = left_label("", &["muted", "small"]);
    header_text.append(&header_hint);
    header.append(&header_text);
    open_chat.append(&header);
    let timeline = vertical(8);
    timeline.add_css_class("timeline");
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&timeline));
    open_chat.append(&scroll);

    let compose = vertical(6);
    compose.add_css_class("compose");
    let file = button("", &["quiet"]);
    file.set_halign(gtk::Align::Start);
    file.set_visible(false);
    compose.append(&file);
    let actions = horizontal(8);
    let attach = icon("mail-attachment-symbolic", "Attach a file (up to 25 MiB)");
    attach.set_valign(gtk::Align::End);
    actions.append(&attach);
    let composer = gtk::TextView::new();
    composer.set_wrap_mode(gtk::WrapMode::WordChar);
    composer.set_top_margin(8);
    composer.set_bottom_margin(8);
    composer.set_left_margin(10);
    composer.set_right_margin(10);
    composer.set_tooltip_text(Some("Enter sends. Shift+Enter inserts a line break."));
    composer.update_property(&[gtk::accessible::Property::Label("Message")]);
    let field = gtk::ScrolledWindow::new();
    field.add_css_class("compose-field");
    field.set_hexpand(true);
    field.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    field.set_min_content_height(40);
    field.set_max_content_height(110);
    field.set_propagate_natural_height(true);
    field.set_child(Some(&composer));
    let compose_placeholder = left_label("Send a message", &["muted"]);
    compose_placeholder.set_can_target(false);
    compose_placeholder.set_halign(gtk::Align::Start);
    compose_placeholder.set_valign(gtk::Align::Center);
    compose_placeholder.set_margin_start(12);
    let compose_wrapper = gtk::Overlay::new();
    compose_wrapper.set_hexpand(true);
    compose_wrapper.set_child(Some(&field));
    compose_wrapper.add_overlay(&compose_placeholder);
    actions.append(&compose_wrapper);
    let send = button("Send", &["primary"]);
    send.set_valign(gtk::Align::End);
    send.set_tooltip_text(Some("Send (Enter)"));
    actions.append(&send);
    compose.append(&actions);
    open_chat.append(&compose);
    chat.add_named(&open_chat, Some("open"));
    layout.set_end_child(Some(&chat));

    let ui = Rc::new(Ui {
        window,
        pages,
        notice,
        auth_title,
        auth_hint,
        passphrase,
        confirm,
        unlock,
        device_name,
        qr,
        pairing,
        cancel,
        status,
        sync_contacts,
        search,
        rows,
        empty_search,
        new_chat,
        chat,
        header_avatar,
        header_title,
        header_hint,
        timeline,
        scroll,
        composer,
        compose_placeholder,
        file,
        attach,
        send,
        commands,
        state: RefCell::new(State::default()),
        updating: Cell::new(false),
        refresh_scheduled: Cell::new(false),
        search_dialog: RefCell::new(None),
    });
    ui.connect();
    ui.auth_locked(false);
    ui.status.set_text("Connecting");
    ui.unlock.set_sensitive(false);
    ui.window.present();
    glib::spawn_future_local(async move {
        while let Ok(event) = events.recv().await {
            ui.handle(event);
        }
    });
}

impl Ui {
    fn connect(self: &Rc<Self>) {
        let ui = self.clone();
        self.sync_contacts
            .connect_clicked(move |_| ui.dispatch(Command::SyncContacts));
        let ui = self.clone();
        self.unlock.connect_clicked(move |_| ui.unlock_profile());
        let ui = self.clone();
        self.passphrase.connect_activate(move |_| {
            if ui.confirm.is_visible() {
                ui.confirm.grab_focus();
            } else {
                ui.unlock_profile();
            }
        });
        let ui = self.clone();
        self.confirm.connect_activate(move |_| ui.unlock_profile());
        let ui = self.clone();
        self.pairing.connect_clicked(move |_| ui.begin_link());
        let ui = self.clone();
        self.cancel.connect_clicked(move |_| {
            ui.cancel.set_sensitive(false);
            ui.qr.set_paintable(gdk::Paintable::NONE);
            ui.dispatch(Command::CancelLink);
        });
        let ui = self.clone();
        self.search
            .connect_search_changed(move |_| ui.render_rows());
        let ui = self.clone();
        self.rows.connect_row_selected(move |_, row| {
            if ui.updating.get() {
                return;
            }
            let thread =
                row.and_then(|row| ui.state.borrow().shown.get(row.index() as usize).cloned());
            if let Some(thread) = thread {
                ui.open(thread);
            }
        });
        let ui = self.clone();
        self.new_chat.connect_clicked(move |_| ui.find_dialog());
        let ui = self.clone();
        self.composer.buffer().connect_changed(move |buffer| {
            if ui.updating.get() {
                return;
            }
            let mut state = ui.state.borrow_mut();
            if let Some(thread) = state.selected.clone() {
                let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
                state.drafts.entry(thread).or_default().text = text.into();
            }
            drop(state);
            ui.update_compose();
        });
        let ui = self.clone();
        self.send.connect_clicked(move |_| ui.send_draft());
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                && !mods.intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::ALT_MASK)
            {
                ui.send_draft();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.composer.add_controller(keys);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let ui = self.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            if ui.pages.visible_child_name().as_deref() != Some("inbox")
                || !modifiers.contains(gdk::ModifierType::CONTROL_MASK)
            {
                return glib::Propagation::Proceed;
            }
            match key {
                gdk::Key::f => {
                    ui.search.grab_focus();
                }
                gdk::Key::n => ui.find_dialog(),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.window.add_controller(keys);
        let ui = self.clone();
        self.attach.connect_clicked(move |_| ui.pick_file());
        let ui = self.clone();
        self.file.connect_clicked(move |_| {
            let mut state = ui.state.borrow_mut();
            if let Some(thread) = state.selected.clone() {
                state.drafts.entry(thread).or_default().file = None;
            }
            drop(state);
            ui.update_compose();
        });
    }

    fn dispatch(&self, command: Command) {
        if self.commands.try_send(command).is_err() {
            self.flash("The Signal service worker is unavailable.");
        }
    }

    fn flash(&self, text: &str) {
        self.notice.set_text(text);
        self.notice.set_visible(true);
        let id = {
            let mut state = self.state.borrow_mut();
            state.notice_number = state.notice_number.wrapping_add(1);
            state.notice_number
        };
        let notice = self.notice.clone();
        glib::timeout_add_local_once(Duration::from_secs(8), move || {
            if notice.widget_name() == format!("notice-{id}") {
                notice.set_visible(false);
            }
        });
        self.notice.set_widget_name(&format!("notice-{id}"));
    }

    fn auth_locked(&self, existing: bool) {
        self.state.borrow_mut().existing = existing;
        self.pages.set_visible_child_name("setup");
        self.auth_title.set_text(if existing {
            "Unlock profile"
        } else {
            "Set up Signal Rust"
        });
        self.auth_hint.set_text(if existing {
            "Enter the passphrase for your local encrypted profile."
        } else {
            "Choose a passphrase to protect your messages and device keys on this computer."
        });
        self.passphrase.set_visible(true);
        self.confirm.set_visible(!existing);
        self.unlock.set_visible(true);
        self.unlock.set_sensitive(true);
        self.window.set_default_widget(Some(&self.unlock));
        self.unlock.set_label(if existing {
            "Unlock"
        } else {
            "Create encrypted profile"
        });
        self.device_name.set_visible(false);
        self.pairing.set_visible(false);
        self.cancel.set_visible(false);
        self.qr.set_visible(false);
        self.qr.set_paintable(gdk::Paintable::NONE);
        self.passphrase.grab_focus();
    }

    fn unlock_profile(&self) {
        if !self.unlock.is_sensitive() {
            return;
        }
        let passphrase = Zeroizing::new(String::from(self.passphrase.text()));
        if passphrase.is_empty() {
            self.flash("Enter a profile passphrase.");
            return;
        }
        if !self.state.borrow().existing {
            if passphrase.chars().count() < 12 {
                self.flash("Use a passphrase of at least 12 characters.");
                return;
            }
            let confirmation = Zeroizing::new(String::from(self.confirm.text()));
            if *passphrase != *confirmation {
                self.flash("The two passphrases differ.");
                return;
            }
        }
        self.passphrase.set_text("");
        self.confirm.set_text("");
        self.unlock.set_sensitive(false);
        self.dispatch(Command::Unlock(passphrase));
    }

    fn auth_unlinked(&self) {
        if self.unlock.is_visible() {
            self.notice.set_visible(false);
        }
        {
            let mut state = self.state.borrow_mut();
            state.existing = true;
            state.linking = false;
        }
        self.pages.set_visible_child_name("setup");
        self.auth_title.set_text("Link this computer");
        self.auth_hint
            .set_text("On your phone, open Signal and go to Settings → Linked devices.");
        self.passphrase.set_visible(false);
        self.confirm.set_visible(false);
        self.unlock.set_visible(false);
        self.device_name.set_visible(true);
        self.device_name.set_sensitive(true);
        self.pairing.set_label("Generate QR code");
        self.pairing.set_visible(true);
        self.pairing.set_sensitive(true);
        self.window.set_default_widget(Some(&self.pairing));
        self.device_name.grab_focus();
        self.cancel.set_visible(false);
        self.qr.set_visible(false);
        self.qr.set_paintable(gdk::Paintable::NONE);
    }

    fn begin_link(&self) {
        let name = self.device_name.text().trim().to_owned();
        if name.is_empty() {
            self.flash("Enter a name for this linked device.");
            return;
        }
        self.state.borrow_mut().linking = true;
        self.device_name.set_sensitive(false);
        self.pairing.set_sensitive(false);
        self.pairing.set_label("Connecting…");
        self.cancel.set_sensitive(true);
        self.cancel.set_visible(true);
        self.dispatch(Command::Link(name));
    }

    fn handle(self: &Rc<Self>, event: Event) {
        match event {
            Event::Locked { existing } => self.auth_locked(existing),
            Event::Unlinked => self.auth_unlinked(),
            Event::LinkCode(url) => {
                if self.state.borrow().linking && self.cancel.is_sensitive() {
                    match qr_texture(&Zeroizing::new(url)) {
                        Ok(texture) => {
                            self.qr.set_paintable(Some(&texture));
                            self.qr.set_visible(true);
                            self.pairing.set_visible(false);
                            self.auth_title.set_text("Scan this code");
                            self.auth_hint.set_text("Open Signal on your phone.\nGo to Settings → Linked devices.\nTap Link New Device and scan the QR code.");
                        }
                        Err(_) => {
                            self.dispatch(Command::CancelLink);
                            self.flash("Couldn't render the pairing code.");
                        }
                    }
                }
            }
            Event::LinkEnded(reason) => {
                self.auth_unlinked();
                self.flash(&reason);
            }
            Event::Linked => {
                self.notice.set_visible(false);
                self.qr.set_paintable(gdk::Paintable::NONE);
                self.qr.set_visible(false);
                self.status.set_text("Connecting");
                self.sync_contacts.set_visible(true);
                self.pages.set_visible_child_name("inbox");
                self.chat.set_visible_child_name("unselected");
                self.dispatch(Command::Overview);
            }
            Event::Status(status) => self.status.set_text(status),
            Event::SyncingContacts => {
                self.sync_contacts.set_sensitive(false);
                self.sync_contacts
                    .set_tooltip_text(Some("Syncing contacts…"));
            }
            Event::ContactsSynced {
                status,
                show_notice,
            } => {
                self.sync_contacts.set_sensitive(true);
                self.sync_contacts
                    .set_tooltip_text(Some(&format!("Sync contacts • {status}")));
                if show_notice {
                    self.flash(&status);
                }
            }
            Event::Overview(conversations) => {
                self.state.borrow_mut().conversations = conversations;
                self.render_rows();
                self.render_header();
            }
            Event::History(thread, messages) => {
                let visible = {
                    let mut state = self.state.borrow_mut();
                    let visible = state.selected.as_ref() == Some(&thread);
                    if visible {
                        state.history = Some(messages);
                    }
                    visible
                };
                if visible {
                    self.render_history(false);
                }
            }
            Event::Changed(thread) => self.schedule_refresh(thread),
            Event::Found(found) => {
                let dialog = self.search_dialog.borrow_mut().take();
                if let Some(dialog) = dialog {
                    dialog.dialog.close();
                }
                let thread = found.thread.clone();
                {
                    let mut state = self.state.borrow_mut();
                    if !state.conversations.iter().any(|item| item.thread == thread) {
                        state.conversations.insert(0, found);
                    }
                }
                self.search.set_text("");
                self.open(thread);
                self.render_rows();
                self.dispatch(Command::Overview);
            }
            Event::FindFailed(reason) => {
                if let Some(dialog) = self.search_dialog.borrow().as_ref() {
                    dialog.submit.set_sensitive(true);
                    dialog.error.set_text(&reason);
                }
            }
            Event::Sent(thread, result) => {
                {
                    let mut state = self.state.borrow_mut();
                    state.pending = None;
                    if result.is_ok() {
                        state.drafts.remove(&thread);
                    }
                }
                if self.state.borrow().selected.as_ref() == Some(&thread) {
                    self.load_draft();
                } else {
                    self.update_compose();
                }
                match result {
                    Ok(Some(warning)) => self.flash(warning),
                    Err(reason) => self.flash(&reason),
                    Ok(None) => self.notice.set_visible(false),
                }
            }
            Event::Notice(notice) => self.flash(&notice),
            Event::Fatal(error) => {
                self.unlock.set_sensitive(false);
                self.pairing.set_sensitive(false);
                self.auth_title.set_text("Couldn't open Signal Rust");
                self.auth_hint.set_text(&error);
            }
        }
    }

    fn schedule_refresh(self: &Rc<Self>, _thread: Option<Thread>) {
        if self.refresh_scheduled.replace(true) {
            return;
        }
        let ui = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(220), move || {
            ui.refresh_scheduled.set(false);
            ui.dispatch(Command::Overview);
            if let Some(thread) = ui.state.borrow().selected.clone() {
                ui.dispatch(Command::History(thread));
            }
        });
    }

    fn render_rows(&self) {
        self.updating.set(true);
        clear_list(&self.rows);
        let query = self.search.text().trim().to_lowercase();
        let mut state = self.state.borrow_mut();
        let filtered: Vec<_> = state
            .conversations
            .iter()
            .filter(|item| {
                query.is_empty()
                    || item.title.to_lowercase().contains(&query)
                    || item.preview.to_lowercase().contains(&query)
            })
            .cloned()
            .collect();
        state.shown.clear();
        for item in filtered {
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&conversation_row(&item)));
            self.rows.append(&row);
            if state.selected.as_ref() == Some(&item.thread) {
                self.rows.select_row(Some(&row));
            }
            state.shown.push(item.thread);
        }
        self.empty_search.set_text(if query.is_empty() {
            "Your conversations will appear here"
        } else {
            "No matches"
        });
        self.updating.set(false);
    }

    fn open(self: &Rc<Self>, thread: Thread) {
        {
            let mut state = self.state.borrow_mut();
            state.history = None;
            state.selected = Some(thread.clone());
        }
        self.chat.set_visible_child_name("open");
        self.render_header();
        self.load_draft();
        self.render_history(true);
        self.dispatch(Command::History(thread));
        self.composer.grab_focus();
    }

    fn render_header(&self) {
        let state = self.state.borrow();
        if let Some(item) = state
            .conversations
            .iter()
            .find(|item| Some(&item.thread) == state.selected.as_ref())
        {
            self.header_title.set_text(&item.title);
            self.header_avatar.set_text(&initials(&item.title));
            tint(&self.header_avatar, &item.title);
            let hint = if item.disappearing {
                "Disappearing messages · use your phone"
            } else if item.title == "Note to Self" {
                "Personal notes"
            } else if matches!(item.thread, Thread::Group(_)) {
                "Group conversation"
            } else {
                "Direct conversation"
            };
            self.header_hint.set_text(hint);
        }
        drop(state);
        self.update_compose();
    }

    fn render_history(self: &Rc<Self>, force_bottom: bool) {
        let adjustment = self.scroll.vadjustment();
        let near_bottom = adjustment.upper() - adjustment.page_size() - adjustment.value() < 64.0;
        clear_box(&self.timeline);
        let state = self.state.borrow();
        let Some(messages) = state.history.as_ref() else {
            self.timeline
                .append(&label("Loading conversation…", &["muted"]));
            return;
        };
        if messages.is_empty() {
            self.timeline.append(&centered(
                "No messages yet",
                "Send a message to start the conversation.",
            ));
            return;
        }
        let thread = state.selected.clone().expect("selected conversation");
        let mut previous_day = None;
        for message in messages {
            let date = day(message.timestamp);
            if previous_day.as_ref() != Some(&date) {
                let badge = label(&date, &["day"]);
                badge.set_halign(gtk::Align::Center);
                self.timeline.append(&badge);
                previous_day = Some(date);
            }
            let bubble = vertical(4);
            bubble.add_css_class("bubble");
            bubble.set_halign(if message.outgoing {
                gtk::Align::End
            } else {
                gtk::Align::Start
            });
            if message.outgoing {
                bubble.add_css_class("outgoing");
            }
            if !message.author.is_empty() {
                let author = left_label(&message.author, &["author"]);
                author.set_ellipsize(pango::EllipsizeMode::End);
                author.set_max_width_chars(32);
                bubble.append(&author);
            }
            if !message.text.is_empty() {
                let text = left_label(&message.text, &[]);
                text.set_wrap(true);
                text.set_wrap_mode(pango::WrapMode::WordChar);
                text.set_max_width_chars(49);
                text.set_selectable(true);
                bubble.append(&text);
            }
            for attachment in &message.attachments {
                bubble.append(&self.attachment_button(&thread, message.timestamp, attachment));
            }
            let time = label(&clock(message.timestamp), &["time"]);
            time.set_halign(gtk::Align::End);
            bubble.append(&time);
            self.timeline.append(&bubble);
        }
        if force_bottom || near_bottom {
            self.timeline.add_tick_callback(move |_, _| {
                adjustment.set_value((adjustment.upper() - adjustment.page_size()).max(0.0));
                glib::ControlFlow::Break
            });
        }
    }

    fn load_draft(&self) {
        self.updating.set(true);
        let state = self.state.borrow();
        let text = state
            .selected
            .as_ref()
            .and_then(|thread| state.drafts.get(thread))
            .map_or("", |draft| draft.text.as_str());
        self.composer.buffer().set_text(text);
        self.updating.set(false);
        drop(state);
        self.update_compose();
    }

    fn update_compose(&self) {
        let state = self.state.borrow();
        let active = state.selected.as_ref();
        let busy = state.pending.is_some() && state.pending.as_ref() == active;
        let disappearing = state
            .conversations
            .iter()
            .any(|item| Some(&item.thread) == active && item.disappearing);
        let draft = active.and_then(|thread| state.drafts.get(thread));
        let file = draft
            .and_then(|draft| draft.file.as_ref())
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy());
        self.file.set_visible(file.is_some());
        if let Some(file) = file {
            self.file.set_label(&format!("{}   ×", shorten(&file, 44)));
        }
        self.file.set_sensitive(!busy);
        self.composer.set_editable(!busy && !disappearing);
        self.compose_placeholder.set_text(if disappearing {
            "Continue on your phone"
        } else {
            "Send a message"
        });
        self.compose_placeholder
            .set_visible(draft.is_none_or(|draft| draft.text.is_empty()));
        self.attach.set_sensitive(!busy && !disappearing);
        self.send.set_label(if busy { "Sending…" } else { "Send" });
        self.send.set_sensitive(
            !disappearing
                && state.pending.is_none()
                && draft.is_some_and(|draft| !draft.text.trim().is_empty() || draft.file.is_some()),
        );
    }

    fn send_draft(self: &Rc<Self>) {
        if !self.send.is_sensitive() {
            return;
        }
        let mut state = self.state.borrow_mut();
        let Some(thread) = state.selected.clone() else {
            return;
        };
        let Some(draft) = state.drafts.get(&thread) else {
            return;
        };
        let text = draft.text.clone();
        let file = draft.file.clone();
        state.pending = Some(thread.clone());
        drop(state);
        self.update_compose();
        self.dispatch(Command::Send { thread, text, file });
    }

    fn pick_file(self: &Rc<Self>) {
        let Some(thread) = self.state.borrow().selected.clone() else {
            return;
        };
        let picker = gtk::FileDialog::builder().title("Attach a file").build();
        let ui = self.clone();
        picker.open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if let Ok(file) = result {
                if let Some(path) = file.path() {
                    ui.state.borrow_mut().drafts.entry(thread).or_default().file = Some(path);
                    ui.update_compose();
                } else {
                    ui.flash("Choose a file stored on this computer.");
                }
            }
        });
    }

    fn attachment_button(
        self: &Rc<Self>,
        thread: &Thread,
        timestamp: u64,
        attachment: &Attachment,
    ) -> gtk::Button {
        let title = shorten(&attachment.name, 35);
        let size = attachment.size.map_or_else(String::new, |size| {
            if size >= 1024 * 1024 {
                format!(" · {:.1} MiB", f64::from(size) / (1024.0 * 1024.0))
            } else {
                format!(" · {} KiB", size.div_ceil(1024))
            }
        });
        let button = gtk::Button::with_label(&format!("{title}{size}  ↓"));
        button.set_tooltip_text(Some(&format!("Save {}", attachment.name)));
        let suggested = attachment
            .name
            .rsplit(['/', '\\'])
            .next()
            .filter(|name| !matches!(*name, "" | "." | ".."))
            .unwrap_or("attachment");
        let suggested = shorten(suggested, 100);
        let thread = thread.clone();
        let index = attachment.index;
        let ui = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(ui) = ui.upgrade() {
                let picker = gtk::FileDialog::builder()
                    .title("Save attachment")
                    .initial_name(&suggested)
                    .build();
                let thread = thread.clone();
                let target = ui.clone();
                picker.save(Some(&ui.window), gio::Cancellable::NONE, move |result| {
                    if let Ok(file) = result {
                        if let Some(path) = file.path() {
                            target.dispatch(Command::Save {
                                thread,
                                timestamp,
                                index,
                                path,
                            });
                        } else {
                            target.flash("Choose a destination on this computer.");
                        }
                    }
                });
            }
        });
        button
    }

    fn find_dialog(self: &Rc<Self>) {
        if let Some(search) = self.search_dialog.borrow().as_ref() {
            search.dialog.present();
            return;
        }
        let dialog = gtk::Window::builder()
            .title("New chat")
            .transient_for(&self.window)
            .modal(true)
            .destroy_with_parent(true)
            .default_width(410)
            .build();
        dialog.add_css_class("signal-rust");
        let content = vertical(9);
        content.set_margin_top(18);
        content.set_margin_bottom(14);
        content.set_margin_start(18);
        content.set_margin_end(18);
        content.append(&left_label(
            "Signal username or international phone number",
            &["muted"],
        ));
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some("username.42 or +44…"));
        entry.set_activates_default(true);
        content.append(&entry);
        let error = left_label("", &["muted", "small"]);
        error.set_wrap(true);
        content.append(&error);
        let actions = horizontal(8);
        actions.set_halign(gtk::Align::End);
        let cancel = button("Cancel", &["quiet"]);
        let submit = button("Find", &["primary"]);
        actions.append(&cancel);
        actions.append(&submit);
        content.append(&actions);
        dialog.set_child(Some(&content));
        dialog.set_default_widget(Some(&submit));
        let ui = self.clone();
        submit.connect_clicked(move |submit| {
            if let Some(search) = ui.search_dialog.borrow().as_ref() {
                let query = search.entry.text().trim().to_owned();
                if query.is_empty() {
                    search
                        .error
                        .set_text("Enter a username or international phone number.");
                    return;
                }
                search.error.set_text("Looking up…");
                submit.set_sensitive(false);
                ui.dispatch(Command::Find(query));
            }
        });
        let window = dialog.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        });
        let ui = self.clone();
        dialog.connect_close_request(move |_| {
            ui.search_dialog.borrow_mut().take();
            glib::Propagation::Proceed
        });
        dialog.present();
        entry.grab_focus();
        *self.search_dialog.borrow_mut() = Some(SearchDialog {
            dialog,
            submit,
            entry,
            error,
        });
    }
}

fn conversation_row(item: &Conversation) -> gtk::Box {
    let row = horizontal(9);
    row.append(&avatar(&item.title, 40));
    let body = vertical(5);
    body.set_hexpand(true);
    let heading = horizontal(5);
    let name = left_label(&item.title, &["app-name"]);
    name.set_hexpand(true);
    name.set_ellipsize(pango::EllipsizeMode::End);
    heading.append(&name);
    if let Some(time) = item.timestamp {
        heading.append(&label(&list_date(time), &["small", "muted"]));
    }
    body.append(&heading);
    let preview = left_label(&item.preview, &["small", "muted"]);
    preview.set_ellipsize(pango::EllipsizeMode::End);
    preview.set_single_line_mode(true);
    body.append(&preview);
    row.append(&body);
    row
}

fn qr_texture(value: &str) -> anyhow::Result<gdk::MemoryTexture> {
    let qr = QrCode::new(value.as_bytes())?;
    let modules = qr.width();
    let padding = 4;
    let scale = 5;
    let width = (modules + padding * 2) * scale;
    let mut rgb = vec![255; width * width * 3];
    for y in 0..modules {
        for x in 0..modules {
            if qr[(x, y)] == Color::Dark {
                for dy in 0..scale {
                    let offset =
                        ((((y + padding) * scale + dy) * width) + (x + padding) * scale) * 3;
                    rgb[offset..offset + scale * 3].fill(0);
                }
            }
        }
    }
    Ok(gdk::MemoryTexture::new(
        width as i32,
        width as i32,
        gdk::MemoryFormat::R8g8b8,
        &glib::Bytes::from_owned(rgb),
        width * 3,
    ))
}

fn centered(title: &str, hint: &str) -> gtk::Box {
    let block = vertical(7);
    block.set_halign(gtk::Align::Center);
    block.set_valign(gtk::Align::Center);
    block.append(&label(title, &["title"]));
    let note = label(hint, &["muted"]);
    note.set_wrap(true);
    note.set_justify(gtk::Justification::Center);
    note.set_max_width_chars(37);
    block.append(&note);
    block
}

fn avatar(name: &str, size: i32) -> gtk::Label {
    let avatar = label(&initials(name), &["avatar"]);
    avatar.set_size_request(size, size);
    avatar.set_valign(gtk::Align::Center);
    tint(&avatar, name);
    avatar
}

fn tint(avatar: &gtk::Label, name: &str) {
    let shade = name.chars().map(|char| char as u32).sum::<u32>() % 6;
    for index in 0..6 {
        avatar.remove_css_class(&format!("tone-{index}"));
    }
    avatar.add_css_class(&format!("tone-{shade}"));
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .take(2)
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .take(3)
        .collect()
}

fn shorten(text: &str, length: usize) -> String {
    let mut chars = text.chars();
    let mut prefix: String = chars.by_ref().take(length).collect();
    if chars.next().is_some() {
        prefix.push('…');
    }
    prefix
}

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    for class in classes {
        label.add_css_class(class);
    }
    label
}

fn left_label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = label(text, classes);
    label.set_xalign(0.0);
    label
}

fn button(text: &str, classes: &[&str]) -> gtk::Button {
    let button = gtk::Button::with_label(text);
    for class in classes {
        button.add_css_class(class);
    }
    button
}

fn icon(name: &str, description: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(name);
    button.add_css_class("icon");
    button.set_tooltip_text(Some(description));
    button.update_property(&[gtk::accessible::Property::Label(description)]);
    button
}

fn clear_box(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn clear_list(list: &gtk::ListBox) {
    while let Some(child) = list.row_at_index(0) {
        list.remove(&child);
    }
}

fn vertical(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

fn horizontal(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}
