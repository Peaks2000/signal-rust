// SPDX-License-Identifier: AGPL-3.0-only

use std::{
    env,
    fs::{self, DirBuilder, OpenOptions},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use async_channel::{Receiver, Sender};
use fs2::FileExt;
use futures::{StreamExt, channel::oneshot, pin_mut};
use presage::{
    Manager,
    libsignal_service::{
        configuration::SignalServers,
        content::{Content, ContentBody, DataMessage},
        protocol::{Aci, ServiceId},
        sender::AttachmentSpec,
    },
    manager::Registered,
    model::messages::Received,
    proto::sync_message::Content as SyncContent,
    store::{ContentExt, ContentsStore, MessagesQueryParams, StateStore, Store},
};
use presage_store_sqlite::{OnNewIdentity, SqliteConnectOptions, SqliteStore};
use tokio::{io::AsyncReadExt, task::LocalSet, time::timeout};

use crate::model::{Attachment, Command, Conversation, Event, Message, Thread, now};

const FILE_LIMIT: u64 = 25 * 1024 * 1024;
const STORE_FILENAME: &str = "profile.sqlite3";
const HISTORY_LIMIT: u64 = 150;
const MESSAGE_LIMIT: usize = 64 * 1024;
type Client = Manager<SqliteStore, Registered>;

pub struct Worker {
    pub commands: Sender<Command>,
    pub events: Receiver<Event>,
    stop: Sender<()>,
    thread: JoinHandle<()>,
}

impl Worker {
    pub fn start() -> Result<Self> {
        let (commands, requests) = async_channel::unbounded();
        let (notify, events) = async_channel::unbounded();
        let (stop, stopped) = async_channel::bounded(1);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let thread = std::thread::Builder::new()
            .name("signal-service".into())
            .spawn(move || {
                runtime.block_on(LocalSet::new().run_until(async {
                    let (database, _lock) = match lock_profile() {
                        Ok(profile) => profile,
                        Err(error) => {
                            emit(&notify, Event::Fatal(error.to_string()));
                            return;
                        }
                    };
                    let mut open_store = None;
                    tokio::select! {
                        _ = stopped.recv() => {}
                        result = run(&database, &requests, &notify, &mut open_store) => {
                            if let Err(error) = result {
                                emit(&notify, Event::Fatal(error.to_string()));
                            }
                        }
                    }
                    if let Some(store) = open_store {
                        let _ = store.close().await;
                    }
                }));
            })?;
        Ok(Self {
            commands,
            events,
            stop,
            thread,
        })
    }

    pub fn stop(self) {
        let _ = self.stop.try_send(());
        let _ = self.thread.join();
    }
}

fn emit(events: &Sender<Event>, event: Event) {
    let _ = events.try_send(event);
}

fn lock_profile() -> Result<(PathBuf, fs::File)> {
    let profile = profile_dir()?;
    let lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(profile.join("session.lock"))?;
    FileExt::try_lock_exclusive(&lock_file).context("This Signal Rust profile is already open.")?;
    Ok((profile.join(STORE_FILENAME), lock_file))
}

async fn open_profile(
    database: &Path,
    passphrase: zeroize::Zeroizing<String>,
    create: bool,
) -> Result<SqliteStore> {
    let mut key = zeroize::Zeroizing::new(String::with_capacity(passphrase.len() + 2));
    key.push('\'');
    for char in passphrase.chars() {
        key.push(char);
        if char == '\'' {
            key.push(char);
        }
    }
    key.push('\'');
    let options = SqliteConnectOptions::new()
        .filename(database)
        .create_if_missing(create)
        .foreign_keys(true)
        .pragma("key", key.as_str().to_owned());
    drop(passphrase);
    drop(key);
    Ok(SqliteStore::open_with_options(options, OnNewIdentity::Reject).await?)
}

async fn run(
    database: &Path,
    requests: &Receiver<Command>,
    events: &Sender<Event>,
    open_store: &mut Option<SqliteStore>,
) -> Result<()> {
    let mut existing = database.exists();
    emit(events, Event::Locked { existing });

    let store = loop {
        let Command::Unlock(passphrase) = requests.recv().await? else {
            continue;
        };
        match open_profile(database, passphrase, !existing).await {
            Ok(store) => break store,
            Err(_) => {
                existing = database.exists();
                emit(events, Event::Locked { existing });
                emit(events, Event::Notice("Couldn't open the profile. Check your passphrase and the profile directory.".into()));
            }
        }
    };
    *open_store = Some(store.clone());

    let mut client = loop {
        if store.load_registration_data().await?.is_some() {
            break Manager::load_registered(store.clone()).await?;
        }
        emit(events, Event::Unlinked);
        let Command::Link(device_name) = requests.recv().await? else {
            continue;
        };
        match link(store.clone(), device_name, requests, events).await {
            Ok(Some(client)) => break client,
            Ok(None) => emit(events, Event::LinkEnded("Pairing cancelled.".into())),
            Err(error) => emit(events, Event::LinkEnded(error.to_string())),
        }
    };

    emit(events, Event::Linked);
    let receive = tokio::task::spawn_local(receive(client.clone(), events.clone()));
    let _receiver = ReceiveTask(receive);
    let mut syncing = start_contact_sync(client.clone(), events.clone(), false);
    let mut last_send = 0_u64;
    while let Ok(request) = requests.recv().await {
        match request {
            Command::SyncContacts => {
                if syncing.0.is_finished() {
                    syncing = start_contact_sync(client.clone(), events.clone(), true);
                }
            }
            Command::Overview => match overview(&client).await {
                Ok(items) => emit(events, Event::Overview(items)),
                Err(_) => emit(events, Event::Notice("Couldn't load conversations.".into())),
            },
            Command::History(thread) => match history(&client, &thread).await {
                Ok(messages) => emit(events, Event::History(thread, messages)),
                Err(_) => emit(
                    events,
                    Event::Notice("Couldn't load this conversation.".into()),
                ),
            },
            Command::Find(query) => {
                match timeout(Duration::from_secs(25), find(&mut client, &query)).await {
                    Ok(Ok(found)) => {
                        emit(events, Event::Found(found));
                    }
                    Ok(Err(error)) => emit(events, Event::FindFailed(error.to_string())),
                    Err(_) => emit(
                        events,
                        Event::FindFailed("Contact lookup timed out.".into()),
                    ),
                }
            }
            Command::Send { thread, text, file } => {
                let timestamp = now().max(last_send.saturating_add(1));
                last_send = timestamp;
                let result = send(&mut client, &thread, text, file, timestamp)
                    .await
                    .map_err(|error| error.to_string());
                let refresh = result.is_ok();
                emit(events, Event::Sent(thread.clone(), result));
                if refresh {
                    emit(events, Event::Changed(Some(thread)));
                }
            }
            Command::Save {
                thread,
                timestamp,
                index,
                path,
            } => {
                let result = timeout(
                    Duration::from_secs(90),
                    download(&client, &thread, timestamp, index, &path),
                )
                .await;
                let notice = match result {
                    Ok(Ok(())) => "Attachment saved.".into(),
                    Ok(Err(error)) => error.to_string(),
                    Err(_) => "Saving the attachment timed out.".into(),
                };
                emit(events, Event::Notice(notice));
            }
            Command::Link(_) | Command::CancelLink | Command::Unlock(_) => {}
        }
    }
    Ok(())
}

fn start_contact_sync(client: Client, events: Sender<Event>, manual: bool) -> ReceiveTask {
    emit(&events, Event::SyncingContacts);
    ReceiveTask(tokio::task::spawn_local(async move {
        let status = match timeout(
            Duration::from_secs(60),
            client.sync_contacts_from_storage_service(),
        )
        .await
        {
            Ok(Ok(report)) if report.failed_batches == 0 && report.failed_contacts == 0 => {
                if report.contacts_applied == 1 {
                    "Synced 1 contact.".into()
                } else {
                    format!("Synced {} contacts.", report.contacts_applied)
                }
            }
            Ok(Ok(report)) => format!(
                "Synced {} contacts. Some contacts could not be loaded.",
                report.contacts_applied
            ),
            Ok(Err(_)) => "Couldn't sync contacts from Signal.".into(),
            Err(_) => "Contact sync timed out.".into(),
        };
        emit(&events, Event::Changed(None));
        emit(
            &events,
            Event::ContactsSynced {
                status,
                show_notice: manual,
            },
        );
    }))
}

struct ReceiveTask(tokio::task::JoinHandle<()>);

impl Drop for ReceiveTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn profile_dir() -> Result<PathBuf> {
    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .context("Couldn't locate the desktop data directory.")?;
    fs::create_dir_all(&base)?;
    let dir = base.join("signal-native");
    match DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let metadata = fs::symlink_metadata(&dir)?;
    if !metadata.is_dir() || metadata.permissions().mode() & 0o077 != 0 {
        bail!("The Signal Rust profile directory must be a private directory (mode 0700).");
    }
    Ok(dir)
}

async fn link(
    store: SqliteStore,
    name: String,
    requests: &Receiver<Command>,
    events: &Sender<Event>,
) -> Result<Option<Client>> {
    let (give_code, mut code) = oneshot::channel();
    let linking = timeout(
        Duration::from_secs(180),
        Manager::link_secondary_device(store, SignalServers::Production, name, give_code),
    );
    pin_mut!(linking);
    let mut waiting_for_code = true;
    loop {
        tokio::select! {
            result = &mut linking => {
                return Ok(Some(result
                    .context("Pairing timed out. Generate a fresh QR code.")?
                    .context("Signal pairing failed")?));
            }
            url = &mut code, if waiting_for_code => {
                waiting_for_code = false;
                if let Ok(url) = url {
                    emit(events, Event::LinkCode(url.into()));
                }
            }
            request = requests.recv() => {
                if matches!(request?, Command::CancelLink) {
                    return Ok(None);
                }
            }
        }
    }
}

async fn receive(mut client: Client, events: Sender<Event>) {
    let mut delay = 2_u64;
    loop {
        emit(&events, Event::Status("Connecting"));
        if let Ok(Ok(stream)) = timeout(Duration::from_secs(25), client.receive_messages()).await {
            emit(&events, Event::Status("Connected"));
            pin_mut!(stream);
            while let Some(item) = stream.next().await {
                delay = 2;
                match item {
                    Received::QueueEmpty => emit(&events, Event::Changed(None)),
                    Received::Content(content) => {
                        emit(&events, Event::Changed(Thread::try_from(content.as_ref()).ok()));
                    }
                    Received::DecryptionError(_) => emit(&events, Event::Notice(
                        "A message couldn't be decrypted. Check the conversation on your phone.".into(),
                    )),
                }
            }
        }
        emit(&events, Event::Status("Reconnecting"));
        tokio::time::sleep(Duration::from_secs(delay)).await;
        delay = (delay * 2).min(60);
    }
}

async fn overview(client: &Client) -> Result<Vec<Conversation>> {
    let store = client.store();
    let me = ServiceId::from(client.registration_data().service_ids.aci());
    let mut items = vec![(Thread::Contact(me), "Note to Self".into(), false)];
    for contact in store.contacts().await? {
        let contact = contact?;
        let id = ServiceId::from(Aci::from(contact.uuid));
        if id != me {
            let title = if !contact.name.trim().is_empty() {
                contact.name
            } else if let Some(number) = contact.phone_number {
                number.to_string()
            } else {
                id.service_id_string()
            };
            items.push((Thread::Contact(id), title, contact.expire_timer > 0));
        }
    }
    for group in store.groups().await? {
        let (key, group) = group?;
        let name = if group.title.trim().is_empty() {
            "Unnamed group".into()
        } else {
            group.title
        };
        let disappearing = group
            .disappearing_messages_timer
            .is_some_and(|timer| timer.duration > 0);
        items.push((Thread::Group(key), name, disappearing));
    }
    for (thread, name) in store.remembered_chats().await? {
        if !items.iter().any(|(existing, _, _)| *existing == thread) {
            let disappearing = store
                .expire_timer(&thread)
                .await?
                .is_some_and(|(timer, _)| timer > 0);
            items.push((thread, name, disappearing));
        }
    }
    for thread in store.message_threads().await? {
        if !items.iter().any(|(existing, _, _)| *existing == thread) {
            let name = match &thread {
                Thread::Contact(id) => id.service_id_string(),
                Thread::Group(_) => "Unnamed group".into(),
            };
            let disappearing = store
                .expire_timer(&thread)
                .await?
                .is_some_and(|(timer, _)| timer > 0);
            items.push((thread, name, disappearing));
        }
    }

    let mut output = Vec::with_capacity(items.len());
    for (thread, title, disappearing) in items {
        let mut timestamp = None;
        let mut preview = String::new();
        if let Some(message) = store
            .messages(&thread, MessagesQueryParams::default().limit(1))
            .await?
            .next()
        {
            let message = message?;
            timestamp = Some(message.timestamp());
            preview = message_data(&message).map_or_else(String::new, |(data, _)| {
                if transient(data) {
                    "Disappearing message".into()
                } else if let Some(body) =
                    data.body.as_deref().filter(|body| !body.trim().is_empty())
                {
                    let body = body.chars().take(160).collect::<String>();
                    body.split_whitespace()
                        .take(24)
                        .collect::<Vec<_>>()
                        .join(" ")
                } else if !data.attachments.is_empty() {
                    "Attachment".into()
                } else {
                    String::new()
                }
            });
        }
        output.push(Conversation {
            thread,
            title: display_text(&title, 512),
            preview: display_text(&preview, 512),
            timestamp,
            disappearing,
        });
    }
    output.sort_by(|a, b| {
        b.timestamp
            .cmp(&a.timestamp)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    Ok(output)
}

async fn history(client: &Client, thread: &Thread) -> Result<Vec<Message>> {
    let store = client.store();
    let me = ServiceId::from(client.registration_data().service_ids.aci());
    let messages = store
        .messages(thread, MessagesQueryParams::default().limit(HISTORY_LIMIT))
        .await?;
    let mut output = Vec::new();
    let mut authors = std::collections::HashMap::<ServiceId, String>::new();
    for content in messages.rev() {
        let content = content?;
        let Some((data, synced)) = message_data(&content) else {
            continue;
        };
        let outgoing = synced || content.metadata.sender == me;
        let author = if matches!(thread, Thread::Group(_)) && !outgoing {
            let sender = content.metadata.sender;
            match authors.entry(sender) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let name: String = store
                        .contact_by_id(&sender)
                        .await?
                        .map(|c| c.name)
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or_else(|| "Group member".into());
                    entry.insert(name).clone()
                }
            }
        } else {
            String::new()
        };
        let (text, attachments) = if transient(data) {
            (
                "Disappearing message unavailable in this client.".into(),
                Vec::new(),
            )
        } else {
            let attachments = data
                .attachments
                .iter()
                .enumerate()
                .filter_map(|(index, file)| {
                    if file.content_type.as_deref() == Some("text/x-signal-plain") {
                        return None;
                    }
                    Some(Attachment {
                        index,
                        name: file
                            .file_name
                            .as_deref()
                            .filter(|name| !name.is_empty())
                            .map(|name| display_text(name, 512))
                            .unwrap_or_else(|| format!("Attachment {}", index + 1)),
                        size: file.size,
                    })
                })
                .collect();
            let text = data.body.as_deref().unwrap_or_default();
            (display_text(text, MESSAGE_LIMIT), attachments)
        };
        if !text.is_empty() || !attachments.is_empty() {
            output.push(Message {
                timestamp: content.timestamp(),
                outgoing,
                author: display_text(&author, 512),
                text,
                attachments,
            });
        }
    }
    Ok(output)
}

fn display_text(text: &str, limit: usize) -> String {
    let end = text.floor_char_boundary(text.len().min(limit));
    text[..end].replace('\0', "�")
}

fn message_data(content: &Content) -> Option<(&DataMessage, bool)> {
    match &content.body {
        ContentBody::DataMessage(data) => Some((data, false)),
        ContentBody::EditMessage(edit) => edit.data_message.as_ref().map(|data| (data, false)),
        ContentBody::SynchronizeMessage(sync) => match &sync.content {
            Some(SyncContent::Sent(sent)) => sent
                .message
                .as_ref()
                .or_else(|| sent.edit_message.as_ref()?.data_message.as_ref())
                .map(|data| (data, true)),
            _ => None,
        },
        _ => None,
    }
}

fn transient(data: &DataMessage) -> bool {
    data.expire_timer.unwrap_or_default() > 0 || data.is_view_once.unwrap_or_default()
}

async fn find(client: &mut Client, query: &str) -> Result<Conversation> {
    let query = query.trim().trim_start_matches('@');
    let id: ServiceId = if query.starts_with('+') {
        let number: presage::libsignal_service::prelude::phonenumber::PhoneNumber =
            query
                .parse()
                .map_err(|_| anyhow::anyhow!("Enter a valid international phone number."))?;
        client
            .discover_contacts_by_phone_number([number])
            .await
            .context("Couldn't look up that phone number")?
            .into_iter()
            .find_map(|(_, id)| id)
            .context("No discoverable Signal account uses that phone number.")?
    } else {
        client
            .lookup_username(query)
            .await
            .context("Couldn't look up that username")?
            .context("Signal couldn't find that username.")?
            .into()
    };
    let title = client
        .store()
        .contact_by_id(&id)
        .await?
        .map(|contact| contact.name)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| query.to_owned());
    let title = display_text(&title, 512);
    client.store().remember_chat(id, &title).await?;
    let disappearing = client
        .store()
        .expire_timer(&Thread::Contact(id))
        .await?
        .is_some_and(|(timer, _)| timer > 0);
    Ok(Conversation {
        thread: Thread::Contact(id),
        title,
        preview: String::new(),
        timestamp: None,
        disappearing,
    })
}

async fn send(
    client: &mut Client,
    thread: &Thread,
    text: String,
    file: Option<PathBuf>,
    timestamp: u64,
) -> Result<Option<&'static str>> {
    if client.store().is_blocked(thread).await? {
        bail!("This conversation is blocked.");
    }
    if text.len() > MESSAGE_LIMIT {
        bail!("This message is too long. Use 64 KiB of text or fewer.");
    }
    if text.trim().is_empty() && file.is_none() {
        bail!("Write a message or attach a file.");
    }
    if client
        .store()
        .expire_timer(thread)
        .await?
        .is_some_and(|(timer, _)| timer > 0)
    {
        bail!("Use your phone to send to a chat with disappearing messages.");
    }
    let mut message = DataMessage {
        body: (!text.trim().is_empty()).then_some(text),
        ..Default::default()
    };
    if let Some(path) = file {
        let source = tokio::fs::File::open(&path)
            .await
            .context("Couldn't open the attachment")?;
        let metadata = source.metadata().await?;
        if !metadata.is_file() || metadata.len() > FILE_LIMIT {
            bail!("Choose a regular file of 25 MiB or less.");
        }
        let mut contents = Vec::new();
        source
            .take(FILE_LIMIT + 1)
            .read_to_end(&mut contents)
            .await?;
        if contents.len() as u64 > FILE_LIMIT {
            bail!("Choose a file of 25 MiB or less.");
        }
        let spec = AttachmentSpec {
            content_type: mime_guess::from_path(&path)
                .first_or_octet_stream()
                .to_string(),
            file_name: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
            length: contents.len(),
            ..Default::default()
        };
        let attachment = timeout(
            Duration::from_secs(90),
            client.upload_attachment(spec, contents),
        )
        .await
        .context("The attachment upload timed out before sending")???;
        message.attachments.push(attachment);
    }

    let result = match thread {
        Thread::Contact(id) => client.send_message(*id, message, timestamp).await,
        Thread::Group(key) => client.send_message_to_group(key, message, timestamp).await,
    };
    send_status(result)
}

fn send_status<T>(
    result: Result<T, presage::Error<presage_store_sqlite::SqliteStoreError>>,
) -> Result<Option<&'static str>> {
    match result {
        Ok(_) => Ok(None),
        Err(presage::Error::SentWithoutLocalHistory) => Ok(Some(
            "Sent. The message could not be saved to local history.",
        )),
        Err(presage::Error::PartialGroupSend) => Ok(Some(
            "Sent to some group members. Signal could not confirm every recipient.",
        )),
        Err(error) => Err(error)
            .context("Signal couldn't confirm the send. Check your phone before retrying."),
    }
}

async fn download(
    client: &Client,
    thread: &Thread,
    timestamp: u64,
    index: usize,
    path: &Path,
) -> Result<()> {
    let content = client
        .store()
        .message(thread, timestamp)
        .await?
        .context("This message is no longer available.")?;
    let (data, _) = message_data(&content).context("This message has no downloadable files.")?;
    if transient(data) {
        bail!("Disappearing attachments are unavailable.");
    }
    let attachment = data
        .attachments
        .get(index)
        .context("The attachment is no longer available.")?;
    if attachment
        .size
        .is_none_or(|size| u64::from(size) > FILE_LIMIT)
    {
        bail!("Attachments larger than 25 MiB or without a reported size are unavailable.");
    }
    let contents = client
        .get_attachment(attachment)
        .await
        .context("Couldn't download the attachment")?;
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .context("Couldn't create the destination file. Choose an unused filename.")?;
    let result = std::io::Write::write_all(&mut file, &contents).and_then(|_| file.sync_all());
    if let Err(error) = result {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error).context("Couldn't save the attachment.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use presage::libsignal_service::{content::Metadata, prelude::Uuid, protocol::DeviceId};
    use zeroize::Zeroizing;

    #[test]
    fn an_accepted_send_stays_successful_when_follow_up_work_fails() {
        assert_eq!(send_status::<()>(Ok(())).unwrap(), None);
        assert!(
            send_status::<()>(Err(presage::Error::SentWithoutLocalHistory))
                .unwrap()
                .is_some()
        );
        assert!(
            send_status::<()>(Err(presage::Error::PartialGroupSend))
                .unwrap()
                .is_some()
        );
        assert!(send_status::<()>(Err(presage::Error::UnknownRecipient)).is_err());
    }

    #[tokio::test]
    async fn contact_sync_imports_a_name_without_overwriting_an_identity_pin() -> Result<()> {
        use presage::{
            libsignal_service::protocol::{
                IdentityKey, IdentityKeyStore, PrivateKey, ProtocolAddress,
            },
            manager::apply_storage_contact_record,
            proto::ContactRecord,
        };

        let mut store = SqliteStore::open(":memory:", OnNewIdentity::Reject).await?;
        let aci = Aci::from(Uuid::from_u128(5));
        let service_id = ServiceId::from(aci);
        let address =
            ProtocolAddress::new(service_id.service_id_string(), DeviceId::try_from(1_u8)?);
        let pinned = IdentityKey::new(PrivateKey::deserialize(&[7; 32])?.public_key()?);
        let replacement = IdentityKey::new(PrivateKey::deserialize(&[9; 32])?.public_key()?);
        store
            .aci_protocol_store()
            .save_identity(&address, &pinned)
            .await?;

        let record = ContactRecord {
            aci_binary: Uuid::from_u128(5).into_bytes().to_vec(),
            system_given_name: "Contact from phone".into(),
            identity_key: replacement.serialize().to_vec(),
            ..Default::default()
        };
        assert!(apply_storage_contact_record(&mut store, &record).await?);
        let contact = store.contact_by_id(&service_id).await?.unwrap();
        assert_eq!(contact.name, "Contact from phone");
        assert_eq!(
            store.aci_protocol_store().get_identity(&address).await?,
            Some(pinned)
        );
        store.close().await?;
        Ok(())
    }

    #[tokio::test]
    async fn encrypted_profile_keeps_regular_messages_and_drops_transient_content() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let database = temp.path().join("test-profile.sqlite3");
        let passphrase = || Zeroizing::new("test passphrase 'with quotes'".to_owned());
        let store = open_profile(&database, passphrase(), true).await?;
        let sender = ServiceId::from(Aci::from(Uuid::from_u128(1)));
        let self_id = ServiceId::from(Aci::from(Uuid::from_u128(2)));
        let thread = Thread::Contact(sender);
        store.remember_chat(sender, "Example contact").await?;
        for (timestamp, expiry, view_once) in
            [(1, None, None), (2, Some(60), None), (3, None, Some(true))]
        {
            let date = chrono::DateTime::from_timestamp_millis(timestamp).unwrap();
            store
                .save_message(
                    &thread,
                    Content {
                        metadata: Metadata {
                            sender,
                            destination: self_id,
                            sender_device: DeviceId::try_from(1_u8)?,
                            server_guid: None,
                            client_timestamp: date,
                            server_timestamp: date,
                            needs_receipt: false,
                            unidentified_sender: false,
                            was_plaintext: false,
                            pni_verified: None,
                        },
                        body: DataMessage {
                            body: Some("example message".to_owned()),
                            expire_timer: expiry,
                            is_view_once: view_once,
                            ..Default::default()
                        }
                        .into(),
                    },
                )
                .await?;
        }
        store.close().await?;
        assert!(!fs::read(&database)?.starts_with(b"SQLite format 3\0"));
        assert!(
            open_profile(
                &database,
                Zeroizing::new("different phrase".to_owned()),
                false
            )
            .await
            .is_err()
        );
        let reopened = open_profile(&database, passphrase(), false).await?;
        assert_eq!(
            reopened.remembered_chats().await?,
            [(thread.clone(), "Example contact".into())]
        );
        assert_eq!(reopened.message_threads().await?, [thread.clone()]);
        assert!(reopened.message(&thread, 1).await?.is_some());
        assert!(reopened.message(&thread, 2).await?.is_none());
        assert!(reopened.message(&thread, 3).await?.is_none());
        reopened.close().await?;
        Ok(())
    }
}
