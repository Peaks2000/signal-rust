// SPDX-License-Identifier: AGPL-3.0-only

use std::path::PathBuf;

pub use presage::store::Thread;
use zeroize::Zeroizing;

#[derive(Clone, Debug)]
pub struct Conversation {
    pub thread: Thread,
    pub title: String,
    pub preview: String,
    pub timestamp: Option<u64>,
    pub disappearing: bool,
}

#[derive(Clone, Debug)]
pub struct Message {
    pub timestamp: u64,
    pub outgoing: bool,
    pub author: String,
    pub text: String,
    pub attachments: Vec<Attachment>,
}

#[derive(Clone, Debug)]
pub struct Attachment {
    pub index: usize,
    pub name: String,
    pub size: Option<u32>,
}

pub enum Command {
    Unlock(Zeroizing<String>),
    Link(String),
    CancelLink,
    Overview,
    SyncContacts,
    History(Thread),
    Find(String),
    Send {
        thread: Thread,
        text: String,
        file: Option<PathBuf>,
    },
    Save {
        thread: Thread,
        timestamp: u64,
        index: usize,
        path: PathBuf,
    },
}

pub enum Event {
    Locked { existing: bool },
    Unlinked,
    LinkCode(String),
    LinkEnded(String),
    Linked,
    Status(&'static str),
    SyncingContacts,
    ContactsSynced { status: String, show_notice: bool },
    Overview(Vec<Conversation>),
    History(Thread, Vec<Message>),
    Changed(Option<Thread>),
    Found(Conversation),
    FindFailed(String),
    Sent(Thread, Result<Option<&'static str>, String>),
    Notice(String),
    Fatal(String),
}

pub fn now() -> u64 {
    u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or_default()
}

pub fn clock(millis: u64) -> String {
    local_time(millis).map_or_else(String::new, |time| time.format("%H:%M").to_string())
}

pub fn list_date(millis: u64) -> String {
    local_time(millis).map_or_else(String::new, |time| {
        if time.date_naive() == chrono::Local::now().date_naive() {
            time.format("%H:%M").to_string()
        } else {
            time.format("%e %b").to_string()
        }
    })
}

pub fn day(millis: u64) -> String {
    local_time(millis).map_or_else(String::new, |time| {
        if time.date_naive() == chrono::Local::now().date_naive() {
            "Today".into()
        } else {
            time.format("%A, %-d %B %Y").to_string()
        }
    })
}

fn local_time(millis: u64) -> Option<chrono::DateTime<chrono::Local>> {
    chrono::DateTime::from_timestamp_millis(i64::try_from(millis).ok()?)
        .map(|time| time.with_timezone(&chrono::Local))
}
