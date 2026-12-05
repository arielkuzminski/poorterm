//! Parser i serializer linii IRC ze znacznikami IRCv3.

use std::collections::BTreeMap;

/// Surowa wiadomość IRC rozłożona na części.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RawMessage {
    pub tags: BTreeMap<String, String>,
    pub prefix: Option<String>,
    pub command: String,
    pub params: Vec<String>,
}

/// Escapuje wartość znacznika wg IRCv3 message-tags.
pub fn escape_tag_value(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for ch in v.chars() {
        match ch {
            ';' => out.push_str("\\:"),
            ' ' => out.push_str("\\s"),
            '\\' => out.push_str("\\\\"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out
}

/// Odwraca escapowanie wartości znacznika; samotny ukośnik na końcu jest pomijany.
pub fn unescape_tag_value(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some(':') => out.push(';'),
            Some('s') => out.push(' '),
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            // `\\` oraz nieznane `\x` dają sam znak po ukośniku
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Parsuje jedną linię IRC. `None` dla linii pustej (lub bez komendy).
pub fn parse_line(line: &str) -> Option<RawMessage> {
    let mut rest = line.trim_end_matches(['\r', '\n']);
    let mut msg = RawMessage::default();

    if let Some(after) = rest.strip_prefix('@') {
        let (raw_tags, tail) = after.split_once(' ').unwrap_or((after, ""));
        for item in raw_tags.split(';').filter(|item| !item.is_empty()) {
            let (key, value) = item.split_once('=').unwrap_or((item, ""));
            msg.tags.insert(key.to_string(), unescape_tag_value(value));
        }
        rest = tail.trim_start_matches(' ');
    }
    if let Some(after) = rest.strip_prefix(':') {
        let (prefix, tail) = after.split_once(' ').unwrap_or((after, ""));
        msg.prefix = Some(prefix.to_string());
        rest = tail.trim_start_matches(' ');
    }

    let (head, trailing) = match rest.strip_prefix(':') {
        Some(_) => ("", Some(rest)),
        None => match rest.split_once(" :") {
            Some((head, trailing)) => (head, Some(trailing)),
            None => (rest, None),
        },
    };
    let mut parts = head.split_whitespace();
    msg.command = parts.next()?.to_ascii_uppercase();
    msg.params = parts.map(str::to_string).collect();
    if let Some(trailing) = trailing {
        msg.params.push(trailing.to_string());
    }
    Some(msg)
}

impl RawMessage {
    /// Wartość znacznika (pusta dla znacznika bez wartości).
    pub fn tag(&self, key: &str) -> Option<&str> {
        self.tags.get(key).map(String::as_str)
    }

    /// Nick nadawcy, czyli część prefiksu przed `!`.
    pub fn nick(&self) -> Option<&str> {
        self.prefix
            .as_deref()
            .map(|prefix| prefix.split('!').next().unwrap_or(prefix))
    }

    /// Serializuje wiadomość do linii (bez CRLF).
    pub fn to_line(&self) -> String {
        let mut out = String::new();
        if !self.tags.is_empty() {
            out.push('@');
            let tags: Vec<String> = self
                .tags
                .iter()
                .map(|(key, value)| {
                    if value.is_empty() {
                        key.clone()
                    } else {
                        format!("{key}={}", escape_tag_value(value))
                    }
                })
                .collect();
            out.push_str(&tags.join(";"));
            out.push(' ');
        }
        if let Some(prefix) = &self.prefix {
            out.push(':');
            out.push_str(prefix);
            out.push(' ');
        }
        out.push_str(&self.command);
        for (index, param) in self.params.iter().enumerate() {
            out.push(' ');
            let is_last = index + 1 == self.params.len();
            if is_last && (param.is_empty() || param.contains(' ') || param.starts_with(':')) {
                out.push(':');
            }
            out.push_str(param);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_all_ircv3_escapes() {
        assert_eq!(unescape_tag_value(r"a\sb\:c\\d\re\nf"), "a b;c\\d\re\nf");
    }

    #[test]
    fn drops_backslash_before_unknown_char() {
        assert_eq!(unescape_tag_value(r"a\xb"), "axb");
    }

    #[test]
    fn drops_trailing_lone_backslash() {
        assert_eq!(unescape_tag_value("ab\\"), "ab");
    }

    #[test]
    fn unescape_handles_trailing_backslash() {
        assert_eq!(unescape_tag_value("a\\"), "a");
    }

    #[test]
    fn escape_is_inverse_of_unescape() {
        let raw = "a b;c\\d\re\nf";
        assert_eq!(escape_tag_value(raw), r"a\sb\:c\\d\re\nf");
        assert_eq!(unescape_tag_value(&escape_tag_value(raw)), raw);
    }

    #[test]
    fn parses_tags_prefix_command_and_trailing() {
        let msg = parse_line(
            "@msgid=abc;time=2026-12-04T10:00:00.000Z :nick!u@h PRIVMSG #pancernik :hej ChairStare",
        )
        .unwrap();
        assert_eq!(msg.tag("msgid"), Some("abc"));
        assert_eq!(msg.tag("time"), Some("2026-12-04T10:00:00.000Z"));
        assert_eq!(msg.tags.len(), 2);
        assert_eq!(msg.prefix.as_deref(), Some("nick!u@h"));
        assert_eq!(msg.nick(), Some("nick"));
        assert_eq!(msg.command, "PRIVMSG");
        assert_eq!(msg.params, ["#pancernik", "hej ChairStare"]);
    }

    #[test]
    fn tag_without_value_is_empty() {
        let msg = parse_line("@flag :s PING :x").unwrap();
        assert_eq!(msg.tag("flag"), Some(""));
        assert_eq!(msg.tag("absent"), None);
    }

    #[test]
    fn line_without_tags_or_prefix() {
        let msg = parse_line("PING :akita.poorchat.net").unwrap();
        assert!(msg.tags.is_empty());
        assert_eq!(msg.prefix, None);
        assert_eq!(msg.command, "PING");
        assert_eq!(msg.params, ["akita.poorchat.net"]);
    }

    #[test]
    fn middle_params_without_trailing() {
        let msg = parse_line(":s 005 Wotan91 NICKLEN=32 CHANTYPES=#&").unwrap();
        assert_eq!(msg.params, ["Wotan91", "NICKLEN=32", "CHANTYPES=#&"]);
    }

    #[test]
    fn strips_crlf() {
        assert_eq!(parse_line("PING :x\r\n").unwrap().params, ["x"]);
    }

    #[test]
    fn tag_values_are_unescaped() {
        let msg = parse_line(r"@a=x\sy :s PRIVMSG #c :t").unwrap();
        assert_eq!(msg.tag("a"), Some("x y"));
    }

    #[test]
    fn empty_line_is_none() {
        assert_eq!(parse_line(""), None);
        assert_eq!(parse_line("\r\n"), None);
    }

    #[test]
    fn command_is_uppercased() {
        assert_eq!(parse_line("ping :x").unwrap().command, "PING");
    }

    #[test]
    fn parses_poorchat_privmsg_with_reply_tags() {
        let line = "@poorchat.net/user-id=7;msgid=f1b18504;reply=f0e77e2d;replymessage={\"id\":\\s\"f0e77e2d\",\\s\"user_name\":\\s\"nick1\",\\s\"message\":\\s\"aGVq\"} :nick2!nick2@nick2.poorchat.net PRIVMSG #pancernik :odp";
        let msg = parse_line(line).unwrap();
        assert_eq!(msg.tag("reply"), Some("f0e77e2d"));
        assert_eq!(
            msg.tag("replymessage"),
            Some(r#"{"id": "f0e77e2d", "user_name": "nick1", "message": "aGVq"}"#)
        );
        assert_eq!(msg.tag("poorchat.net/user-id"), Some("7"));
        assert_eq!(msg.nick(), Some("nick2"));
        assert_eq!(msg.params, ["#pancernik", "odp"]);
    }

    #[test]
    fn to_line_adds_colon_for_empty_spaced_or_colon_trailing() {
        let mk = |last: &str| RawMessage {
            command: "PRIVMSG".into(),
            params: vec!["#k".into(), last.into()],
            ..Default::default()
        };
        assert_eq!(mk("").to_line(), "PRIVMSG #k :");
        assert_eq!(mk("a b").to_line(), "PRIVMSG #k :a b");
        assert_eq!(mk(":x").to_line(), "PRIVMSG #k ::x");
        assert_eq!(mk("abc").to_line(), "PRIVMSG #k abc");
    }

    #[test]
    fn roundtrip_parse_to_line() {
        let lines = [
            "@msgid=11392997;poorchat.net/color=#A813FF :nick3!n@h PRIVMSG #pancernik :hej ChairStare",
            "@msgid=iip;poorchat.net/user-id=7 :nick5!n@h BATCH +iipiJv3ls multiline #pancernik3",
            "@batch=iipiJv3ls;multiline-concat :nick5!n@h PRIVMSG #pancernik3 :dalsza część",
            ":beagle.poorchat.net CLEARMESSAGE #pancernik d6761ef2-f0db-11f1-aea7-a34dd02e3d5c",
            ":beagle.poorchat.net 353 me = #pancernik :+nick1 %nick2 @+nick3 %+nick4",
        ];
        for line in lines {
            let msg = parse_line(line).unwrap();
            assert_eq!(msg.to_line(), line);
            assert_eq!(parse_line(&msg.to_line()).unwrap(), msg);
        }
    }
}
