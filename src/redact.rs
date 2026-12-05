//! Maskowanie haseł i tokenów w logach linii IRC.

/// Maskuje hasło w `PRIVMSG Poorchat :LOGIN <user> <hasło>` i token w `AUTHORIZATION <token>`,
/// także w echu serwera (z prefiksem i znacznikami).
pub fn redact(line: &str) -> String {
    redact_authorization(&redact_login(line))
}

const LOGIN_MARKER: &str = "PRIVMSG Poorchat :LOGIN ";
const AUTH_MARKER: &str = "AUTHORIZATION";
const MASK: &str = "***";

/// `PRIVMSG Poorchat :LOGIN <user> <reszta>` → `… :LOGIN <user> ***` (pierwsze wystąpienie,
/// reszta linii znika w całości jak w `scripts/irc_capture.py`).
fn redact_login(line: &str) -> String {
    let Some(start) = line.find(LOGIN_MARKER) else {
        return line.to_string();
    };
    let after = start + LOGIN_MARKER.len();
    let user_len = line[after..]
        .find(char::is_whitespace)
        .unwrap_or(line.len() - after);
    let user_end = after + user_len;
    if user_len == 0 || user_end == line.len() {
        // brak hasła po nazwie użytkownika — nie ma czego ukrywać
        return line.to_string();
    }
    format!("{} {MASK}", &line[..user_end])
}

/// `AUTHORIZATION <token>` / `AUTHORIZATION :<token>` → `AUTHORIZATION ***` (każde wystąpienie
/// zaczynające słowo).
fn redact_authorization(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(pos) = rest.find(AUTH_MARKER) {
        let is_word_start = rest[..pos]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let after = pos + AUTH_MARKER.len();
        let tail = &rest[after..];
        let token_len = tail
            .strip_prefix(' ')
            .map(|t| t.find(char::is_whitespace).unwrap_or(t.len()))
            .unwrap_or(0);
        if is_word_start && token_len > 0 {
            out.push_str(&rest[..after]);
            out.push(' ');
            out.push_str(MASK);
            rest = &tail[1 + token_len..];
        } else {
            out.push_str(&rest[..after]);
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn hides_login_password() {
        assert_eq!(
            redact("PRIVMSG Poorchat :LOGIN nick1 s3cr3t pass"),
            "PRIVMSG Poorchat :LOGIN nick1 ***"
        );
    }

    #[test]
    fn hides_password_in_server_echo() {
        // echo-message odsyła naszą linię LOGIN z prefiksem i znacznikami
        let line = "@msgid=e1 :Guest!Guest@Guest.poorchat.net PRIVMSG Poorchat :LOGIN nick1 s3cr3t";
        assert_eq!(
            redact(line),
            "@msgid=e1 :Guest!Guest@Guest.poorchat.net PRIVMSG Poorchat :LOGIN nick1 ***"
        );
    }

    #[test]
    fn hides_authorization_token() {
        assert_eq!(redact("AUTHORIZATION abc.def-ghi"), "AUTHORIZATION ***");
    }

    #[test]
    fn hides_authorization_token_in_server_echo() {
        assert_eq!(
            redact("@msgid=e1 :Guest!G@G AUTHORIZATION :abc.def"),
            "@msgid=e1 :Guest!G@G AUTHORIZATION ***"
        );
    }

    #[test]
    fn leaves_other_lines_untouched() {
        assert_eq!(redact("JOIN #pancernik"), "JOIN #pancernik");
        assert_eq!(
            redact("PRIVMSG Poorchat :LOGIN nick1"),
            "PRIVMSG Poorchat :LOGIN nick1"
        );
        // słowo zawierające AUTHORIZATION w środku nie jest komendą
        assert_eq!(redact("PREAUTHORIZATION x"), "PREAUTHORIZATION x");
        assert_eq!(redact("AUTHORIZATION"), "AUTHORIZATION");
    }

    #[test]
    fn hides_every_authorization_and_keeps_unicode() {
        assert_eq!(
            redact("PRIVMSG #a :zażółć AUTHORIZATION t1 i AUTHORIZATION t2 koniec"),
            "PRIVMSG #a :zażółć AUTHORIZATION *** i AUTHORIZATION *** koniec"
        );
    }
}
