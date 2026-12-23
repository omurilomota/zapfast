//! Fills a new account folder with an invented archive, encrypted as the
//! application does it, for `backend-window` in validate.sh.

use zapfast::archive::Archive;
use zapfast::model::{AccountId, Chat, Content, Delivery, Message};
use zapfast::paths::AccountDirs;

const START: i64 = 1_700_000_000;

fn main() -> anyhow::Result<()> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("an account folder"));
    let dirs = AccountDirs {
        id: AccountId::first(),
        state: dir.join("state"),
        cache: dir.join("cache"),
    };
    dirs.ensure()?;
    let archive = Archive::open(&dirs.archive_db())?;
    for (at, (id, name, count)) in [
        ("15550100@s.whatsapp.net", "Alice Example", 12),
        ("15550101@s.whatsapp.net", "Bob Example", 3),
        ("120363000000000001@g.us", "Team Project", 5),
        ("15550199@s.whatsapp.net", "Locked Example", 4),
    ]
    .into_iter()
    .enumerate()
    {
        let mut chat = Chat::new(id.to_owned(), name.to_owned());
        chat.last_activity = START - at as i64 * 1000;
        chat.unread = if name == "Bob Example" { 2 } else { 0 };
        archive.upsert_chat(&chat)?;
        for n in 0..count {
            archive.insert_message(
                &Message {
                    id: format!("SEED-{at}-{n}"),
                    chat: id.to_owned(),
                    sender: id.to_owned(),
                    sender_name: Some(name.to_owned()),
                    from_me: n % 3 == 2,
                    timestamp: chat.last_activity - (count - 1 - n),
                    history_order: None,
                    content: Content::text(format!("Archived message {} of {count}", n + 1)),
                    status: if n % 3 == 2 {
                        Delivery::Read
                    } else {
                        Delivery::None
                    },
                    delivered_at: None,
                    read_at: None,
                    quoted: None,
                    reactions: vec![],
                    edited: false,
                    mentions: vec![],
                    forwarded: false,
                    thumbnail: None,
                },
                None,
            )?;
        }
    }
    archive.set_locked("15550199@s.whatsapp.net", true)?;
    // The mark of an archive whose locks are known; without it nothing private
    // is shown until a phone has confirmed them.
    archive.set_meta("chat_privacy_ready_v1", "complete")?;
    Ok(())
}
