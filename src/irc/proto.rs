//! Parser i serializer linii IRC ze znacznikami IRCv3 (message-tags).

use std::collections::BTreeMap;

/// Surowa linia IRC po rozbiciu na części.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct RawMessage {
    pub tags: BTreeMap<String, String>,
    pub prefix: Option<String>,
    pub command: String,
    pub params: Vec<String>,
}

/// Rozbija linię na znaczniki, prefiks, komendę i parametry. `None` dla pustej linii.
pub fn parse_line(line: &str) -> Option<RawMessage> {
    let mut rest = line.trim_end_matches(['\r', '\n']);
    if rest.trim().is_empty() {
        return None;
    }
    let mut msg = RawMessage::default();
    if let Some(stripped) = rest.strip_prefix('@') {
        let (raw_tags, after) = stripped.split_once(' ').unwrap_or((stripped, ""));
        for item in raw_tags.split(';').filter(|s| !s.is_empty()) {
            let (key, value) = item.split_once('=').unwrap_or((item, ""));
            msg.tags.insert(key.to_string(), unescape_tag_value(value));
        }
        rest = after.trim_start_matches(' ');
    }
    if let Some(stripped) = rest.strip_prefix(':') {
        let (prefix, after) = stripped.split_once(' ').unwrap_or((stripped, ""));
        msg.prefix = Some(prefix.to_string());
        rest = after.trim_start_matches(' ');
    }
    let (head, trailing) = match rest.find(" :") {
        Some(pos) => (&rest[..pos], Some(&rest[pos + 2..])),
        None => match rest.strip_prefix(':') {
            Some(t) => ("", Some(t)),
            None => (rest, None),
        },
    };
    let mut parts = head.split_whitespace();
    msg.command = parts.next().unwrap_or("").to_ascii_uppercase();
    msg.params = parts.map(str::to_string).collect();
    if let Some(t) = trailing {
        msg.params.push(t.to_string());
    }
    if msg.command.is_empty() && msg.params.is_empty() {
        return None;
    }
    Some(msg)
}

/// Escapowanie wartości znacznika (IRCv3): `;` → `\:`, spacja → `\s`, `\` → `\\`, CR/LF.
pub fn escape_tag_value(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for ch in v.chars() {
        match ch {
            ';' => out.push_str("\\:"),
            ' ' => out.push_str("\\s"),
            '\\' => out.push_str("\\\\"),
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

/// Odwrotność `escape_tag_value`. Nieznane `\x` → `x`, samotny `\` na końcu jest pomijany.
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
            Some('\\') => out.push('\\'),
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

impl RawMessage {
    /// Wartość znacznika; znacznik bez wartości daje `""`.
    pub fn tag(&self, key: &str) -> Option<&str> {
        self.tags.get(key).map(String::as_str)
    }

    /// Nick z prefiksu (część przed `!`), jeśli prefiks to `nick!user@host`.
    pub fn nick(&self) -> Option<&str> {
        let prefix = self.prefix.as_deref()?;
        Some(prefix.split('!').next().unwrap_or(prefix))
    }

    /// Składa linię z powrotem; ostatni parametr dostaje `:`, gdy jest pusty, zawiera spację
    /// albo zaczyna się od `:`.
    pub fn to_line(&self) -> String {
        let mut out = String::new();
        if !self.tags.is_empty() {
            out.push('@');
            let tags: Vec<String> = self
                .tags
                .iter()
                .map(|(k, v)| {
                    if v.is_empty() { k.clone() } else { format!("{k}={}", escape_tag_value(v)) }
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
        let last = self.params.len().saturating_sub(1);
        for (i, p) in self.params.iter().enumerate() {
            out.push(' ');
            let needs_colon = i == last && (p.is_empty() || p.contains(' ') || p.starts_with(':'));
            if needs_colon {
                out.push(':');
            }
            out.push_str(p);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simple_privmsg() {
        let m = parse_line(":nick1!u@h PRIVMSG #pancernik :cześć wszystkim").unwrap();
        assert_eq!(m.prefix.as_deref(), Some("nick1!u@h"));
        assert_eq!(m.command, "PRIVMSG");
        assert_eq!(m.params, vec!["#pancernik", "cześć wszystkim"]);
        assert_eq!(m.nick(), Some("nick1"));
    }

    #[test]
    fn parses_ping_and_empty_trailing() {
        let m = parse_line("PING :abc def").unwrap();
        assert_eq!(m.command, "PING");
        assert_eq!(m.params, vec!["abc def"]);
        let m = parse_line("PRIVMSG #k :").unwrap();
        assert_eq!(m.params, vec!["#k", ""]);
    }

    #[test]
    fn empty_line_is_none() {
        assert!(parse_line("").is_none());
        assert!(parse_line("\r\n").is_none());
        assert!(parse_line("   ").is_none());
    }

    #[test]
    fn command_is_uppercased() {
        assert_eq!(parse_line("ping :x").unwrap().command, "PING");
    }

    #[test]
    fn parses_tags_with_escapes() {
        let m = parse_line(r"@a=1;b=x\sy\:z;c :s PRIVMSG #k :t").unwrap();
        assert_eq!(m.tag("a"), Some("1"));
        assert_eq!(m.tag("b"), Some("x y;z"));
        assert_eq!(m.tag("c"), Some(""));
    }

    #[test]
    fn tag_without_value_is_empty() {
        let m = parse_line("@multiline-concat PRIVMSG #k :x").unwrap();
        assert_eq!(m.tag("multiline-concat"), Some(""));
    }

    #[test]
    fn parses_poorchat_privmsg_with_reply_tags() {
        let line = r##"@reply=f0e7-aa;replymessage={"id":\s"f0e7-aa",\s"message":"aGk="} :nick2!u@h PRIVMSG #pancernik :odpowiedź"##;
        let m = parse_line(line).unwrap();
        assert_eq!(m.tag("reply"), Some("f0e7-aa"));
        assert_eq!(m.tag("replymessage"), Some(r#"{"id": "f0e7-aa", "message":"aGk="}"#));
        assert_eq!(m.params, vec!["#pancernik", "odpowiedź"]);
    }

    #[test]
    fn unescape_handles_trailing_backslash() {
        assert_eq!(unescape_tag_value("a\\"), "a");
        assert_eq!(unescape_tag_value("\\q"), "q");
    }

    #[test]
    fn escape_roundtrip() {
        let v = "a; b\\c\r\nd";
        assert_eq!(unescape_tag_value(&escape_tag_value(v)), v);
    }

    #[test]
    fn roundtrip_parse_to_line() {
        let lines = [
            "PRIVMSG #pancernik :hej tam",
            "BATCH +x multiline #k",
            "@batch=x;multiline-concat PRIVMSG #k :ciąg dalszy",
            "CLEARMESSAGE #k :abc",
            ":srv 353 me = #k :@nick1 nick2",
        ];
        for line in lines {
            let parsed = parse_line(line).unwrap();
            let again = parse_line(&parsed.to_line()).unwrap();
            assert_eq!(parsed, again, "linia: {line}");
        }
    }

    #[test]
    fn to_line_colons_last_param_with_space() {
        let m = RawMessage {
            command: "PRIVMSG".into(),
            params: vec!["#k".into(), "a b".into()],
            ..Default::default()
        };
        assert_eq!(m.to_line(), "PRIVMSG #k :a b");
    }
}
