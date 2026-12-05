//! Testy dekodera na syntetycznych liniach z `tests/fixtures/*.irc`.
use poorterm::irc::proto::parse_line;
use poorterm::poorchat::decoder::{ChatLine, Decoder, ServerEvent};
use poorterm::poorchat::tags::{
    Attachment, AttachmentKind, EmoteDef, Gifter, ImageRef, ReplyMeta, Subscription,
};

fn decode(fixture: &str) -> Vec<ServerEvent> {
    let mut decoder = Decoder::new();
    fixture
        .lines()
        .filter_map(parse_line)
        .flat_map(|msg| decoder.feed(msg))
        .collect()
}

fn base_line(nick: &str, text: &str) -> ChatLine {
    ChatLine {
        target: "#kanal".into(),
        msgid: None,
        label: None,
        nick: nick.into(),
        user_id: None,
        color: None,
        subscription: None,
        gifter: None,
        reply_to: None,
        reply: None,
        attachments: Vec::new(),
        text: text.into(),
        is_notice: false,
    }
}

fn messages(events: &[ServerEvent]) -> Vec<&ChatLine> {
    events
        .iter()
        .filter_map(|e| match e {
            ServerEvent::Message(line) => Some(line),
            _ => None,
        })
        .collect()
}

#[test]
fn privmsg_carries_sender_tags() {
    let events = decode(include_str!("fixtures/privmsg.irc"));
    assert_eq!(events.len(), 4);
    assert_eq!(events[0], ServerEvent::Welcome);
    assert_eq!(
        events[1],
        ServerEvent::Message(ChatLine {
            msgid: Some("11111111-f0db-11f1-8de3-e3bdb1d95089".into()),
            user_id: Some(1001),
            color: Some((168, 19, 255)),
            subscription: Some(Subscription {
                months: 7,
                badge: Some(2)
            }),
            gifter: Some(Gifter {
                months: 3,
                badge: None,
                week_position: None
            }),
            ..base_line("nick1", "cześć wszystkim")
        })
    );
    assert_eq!(
        events[2],
        ServerEvent::Message(ChatLine {
            msgid: Some("22222222-f0db-11f1-8de3-e3bdb1d95089".into()),
            label: Some("abc12345".into()),
            ..base_line("nick2", "bez kolorów")
        })
    );
}

#[test]
fn garbage_tags_do_not_panic_or_leak() {
    let events = decode(include_str!("fixtures/privmsg.irc"));
    assert_eq!(
        events[3],
        ServerEvent::Message(base_line("nick3", "śmieciowe znaczniki"))
    );
}

#[test]
fn reply_tags_are_decoded() {
    let events = decode(include_str!("fixtures/reply.irc"));
    assert_eq!(events.len(), 2);
    assert_eq!(
        events[0],
        ServerEvent::Message(ChatLine {
            msgid: Some("33333333-f0db-11f1-8de3-e3bdb1d95089".into()),
            reply_to: Some("44444444-f0db-11f1-8de3-e3bdb1d95089".into()),
            reply: Some(ReplyMeta {
                id: "44444444-f0db-11f1-8de3-e3bdb1d95089".into(),
                user_name: Some("nick1".into()),
                text: "oryginal".into(),
            }),
            ..base_line("nick2", "odpowiedź")
        })
    );
    // uszkodzony replymessage: zostaje sam identyfikator
    assert_eq!(
        events[1],
        ServerEvent::Message(ChatLine {
            msgid: Some("55555555-f0db-11f1-8de3-e3bdb1d95089".into()),
            reply_to: Some("66666666-f0db-11f1-8de3-e3bdb1d95089".into()),
            ..base_line("nick2", "bez cytatu")
        })
    );
}

#[test]
fn multiline_batch_joins_lines() {
    let events = decode(include_str!("fixtures/multiline.irc"));
    assert_eq!(
        events,
        vec![ServerEvent::Message(ChatLine {
            msgid: Some("77777777-f0db-11f1-8de3-e3bdb1d95089".into()),
            label: Some("lbl00001".into()),
            user_id: Some(1003),
            color: Some((0, 255, 0)),
            ..base_line(
                "nick4",
                "linia pierwsza\nlinia druga, a dalej sklejona z poprzednią"
            )
        })]
    );
}

#[test]
fn server_split_long_line_is_one_message() {
    let events = decode(include_str!("fixtures/longline.irc"));
    let lines = messages(&events);
    assert_eq!(events.len(), 1);
    assert_eq!(
        lines[0].text,
        "bardzo długa linia, część pierwsza, część druga"
    );
    assert_eq!(
        lines[0].msgid.as_deref(),
        Some("88888888-f0db-11f1-8de3-e3bdb1d95089")
    );
}

#[test]
fn unclosed_batch_does_not_leak() {
    let events = decode(include_str!("fixtures/unclosed_batch.irc"));
    assert_eq!(
        events,
        vec![ServerEvent::Message(ChatLine {
            msgid: Some("aaaaaaaa-f0db-11f1-8de3-e3bdb1d95089".into()),
            ..base_line("nick5", "zwykła wiadomość po otwartym batchu")
        })]
    );
}

#[test]
fn embed_event_carries_msgid() {
    let events = decode(include_str!("fixtures/embed.irc"));
    // druga linia to śmieciowy JSON, trzecia nie ma msgid: obie nie dają Embed
    let embeds: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            ServerEvent::Embed {
                channel,
                msgid,
                embed,
            } => Some((channel, msgid, embed)),
            _ => None,
        })
        .collect();
    assert_eq!(embeds.len(), 1);
    let (channel, msgid, embed) = embeds[0];
    assert_eq!(channel, "#kanal");
    assert_eq!(msgid, "bbbbbbbb-f0db-11f1-8de3-e3bdb1d95089");
    assert_eq!(embed.kind, "link");
    assert_eq!(embed.url, "https://example.com/strona");
    assert_eq!(embed.title.as_deref(), Some("Tytuł"));
    assert_eq!(embed.color, Some((0x11, 0x22, 0x33)));
    assert_eq!(
        embed.image.as_ref().map(ImageRef::best_url),
        Some("https://cdn.poorchat.net/embeds/1/a.png")
    );
    assert!(matches!(events[1], ServerEvent::Other(_)));
    assert!(matches!(events[2], ServerEvent::Other(_)));
}

#[test]
fn attachment_only_message_has_empty_text() {
    let events = decode(include_str!("fixtures/attachment.irc"));
    assert_eq!(events.len(), 3);
    let ServerEvent::Message(line) = &events[0] else {
        panic!("oczekiwano Message, jest {:?}", events[0]);
    };
    assert_eq!(line.text, "");
    assert_eq!(line.attachments.len(), 1);
    let att = &line.attachments[0];
    assert_eq!(att.id, "att1");
    assert_eq!(att.kind, AttachmentKind::Image);
    assert_eq!(att.name, "image.png");
    assert_eq!(att.size, 435072);

    assert_eq!(
        events[1],
        ServerEvent::Attachment {
            channel: "#kanal".into(),
            msgid: "eeeeeeee-f0db-11f1-8de3-e3bdb1d95089".into(),
            attachment: Attachment {
                id: "att2".into(),
                kind: AttachmentKind::File,
                name: "notatki.txt".into(),
                size: 12,
                url: "https://cdn.poorchat.net/attachments/24/u2/notatki.txt".into(),
                image: None,
            },
        }
    );
    // śmieciowy znacznik: wiadomość bez załączników
    let ServerEvent::Message(garbage) = &events[2] else {
        panic!("oczekiwano Message");
    };
    assert!(garbage.attachments.is_empty());
    assert_eq!(garbage.text, "");
}

#[test]
fn clear_events() {
    let events = decode(include_str!("fixtures/clear.irc"));
    assert_eq!(events.len(), 3);
    assert_eq!(
        events[0],
        ServerEvent::ClearMessage {
            channel: "#kanal".into(),
            msgid: "11111111-f0db-11f1-8de3-e3bdb1d95089".into()
        }
    );
    assert_eq!(
        events[1],
        ServerEvent::ClearUser {
            channel: "#kanal".into(),
            nick: "nick3".into()
        }
    );
    // brak msgid: nie panikujemy
    assert!(matches!(events[2], ServerEvent::Other(_)));
}

#[test]
fn login_notice_is_login_ok() {
    let events = decode(include_str!("fixtures/names.irc"));
    assert!(events.contains(&ServerEvent::LoginOk));
    assert!(messages(&events).is_empty());
}

#[test]
fn session_flow_events() {
    let events = decode(include_str!("fixtures/names.irc"));
    assert_eq!(
        events,
        vec![
            ServerEvent::Welcome,
            ServerEvent::NickChanged {
                old: "Guest".into(),
                new: "nick9".into()
            },
            ServerEvent::LoginOk,
            ServerEvent::Joined {
                channel: "#kanal".into(),
                nick: "nick9".into(),
                channel_id: Some(24)
            },
            ServerEvent::Names {
                channel: "#kanal".into(),
                entries: vec![
                    ("nick1".into(), "+".into()),
                    ("nick2".into(), "%".into()),
                    ("nick3".into(), "@+".into()),
                    ("nick4".into(), "".into()),
                ]
            },
            ServerEvent::Mode {
                channel: "#kanal".into(),
                change: "+v".into(),
                nick: Some("nick4".into())
            },
            ServerEvent::Mode {
                channel: "#kanal".into(),
                change: "+s".into(),
                nick: Some("30".into())
            },
            ServerEvent::Parted {
                channel: "#kanal".into(),
                nick: "nick4".into()
            },
            ServerEvent::Ping("abc123".into()),
        ]
    );
}

#[test]
fn unknown_command_is_other() {
    let events = decode(include_str!("fixtures/other.irc"));
    let ServerEvent::Other(raw) = &events[0] else {
        panic!("005 powinno być Other");
    };
    assert_eq!(raw.command, "005");
    let ServerEvent::Other(raw) = &events[1] else {
        panic!("DZIWNA powinno być Other");
    };
    assert_eq!(raw.command, "DZIWNA");
}

#[test]
fn json_commands_and_garbage() {
    let events = decode(include_str!("fixtures/other.irc"));
    assert_eq!(
        events[2],
        ServerEvent::Emoticon {
            channel: "#kanal".into(),
            action: "add".into(),
            emote: EmoteDef {
                name: "kekw".into(),
                file: "kekw1".into(),
                subscribers_only: false
            }
        }
    );
    assert!(matches!(events[3], ServerEvent::Other(_)));
    assert_eq!(
        events[4],
        ServerEvent::Settings(serde_json::json!({"hide_blocked_lines": true}))
    );
    assert_eq!(
        events[5],
        ServerEvent::Blocks(vec!["nick7".into(), "nick8".into()])
    );
    assert!(matches!(events[6], ServerEvent::Other(_)));
    assert_eq!(events[9], ServerEvent::Error("Closing Link".into()));
}

#[test]
fn login_echo_never_leaks_password() {
    let plain = ":Tester!u@h PRIVMSG Poorchat :LOGIN Tester zmyslone-haslo\n\
                 :Tester!u@h PRIVMSG Poorchat :AUTHORIZATION zmyslone-haslo\n\
                 :Tester!u@h PRIVMSG #kanal :login Tester zmyslone-haslo";
    let batch = ":Tester!u@h BATCH +lg1 multiline Poorchat\n\
                 @batch=lg1 :Tester!u@h PRIVMSG Poorchat :LOGIN Tester zmyslone-haslo\n\
                 :srv BATCH -lg1";
    for fixture in [plain, batch] {
        let events = decode(fixture);
        let dump = format!("{events:?}");
        assert!(!dump.contains("zmyslone-haslo"), "{dump}");
        assert!(messages(&events).iter().all(|l| l.target.starts_with('#')));
    }
}

#[test]
fn notices_become_messages() {
    let events = decode(include_str!("fixtures/other.irc"));
    let ServerEvent::Message(i18n) = &events[7] else {
        panic!("i18n NOTICE powinno być Message");
    };
    assert!(i18n.is_notice);
    assert_eq!(i18n.target, "#kanal");
    assert_eq!(i18n.text, "gift_subscription months=3 user=nick1");
    let ServerEvent::Message(plain) = &events[8] else {
        panic!("NOTICE powinno być Message");
    };
    assert!(plain.is_notice);
    assert_eq!(plain.text, "ogłoszenie bez znacznika");
}
