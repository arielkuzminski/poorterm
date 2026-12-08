//! Maskowanie sekretów w liniach IRC przed zapisem do logu.

/// Zastępuje hasło w `LOGIN` i token w `AUTHORIZATION` gwiazdkami.
///
/// Obsługuje linię wychodzącą (`PRIVMSG Poorchat :LOGIN user haslo`), echo z prefiksem
/// i znacznikami (`@label=… :nick!… PRIVMSG Poorchat :LOGIN user haslo`) oraz
/// `AUTHORIZATION <token>` z dwukropkiem lub bez.
pub fn redact(line: &str) -> String {
    let mut out = line.to_string();
    // LOGIN <user> <hasło> — wszystko po loginie to hasło.
    if let Some(pos) = find_login(&out) {
        let (head, rest) = out.split_at(pos);
        let after_cmd = &rest["LOGIN".len()..];
        let after_cmd = after_cmd.trim_start_matches(' ');
        let user_end = after_cmd.find(' ').unwrap_or(after_cmd.len());
        let user = &after_cmd[..user_end];
        out = if user.is_empty() {
            format!("{head}LOGIN ***")
        } else {
            format!("{head}LOGIN {user} ***")
        };
    }
    // AUTHORIZATION <token> — token zawsze po spacji (z opcjonalnym ':').
    if let Some(pos) = find_word(&out, "AUTHORIZATION") {
        let head = &out[..pos + "AUTHORIZATION".len()];
        out = format!("{head} ***");
    }
    out
}

/// Pozycja słowa `LOGIN` poprzedzonego `:LOGIN` lub spacją, z numerem bajtu początku.
fn find_login(s: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(rel) = s[from..].find("LOGIN") {
        let pos = from + rel;
        let before_ok = pos == 0 || matches!(s.as_bytes()[pos - 1], b' ' | b':');
        let after = s[pos + 5..].chars().next();
        let after_ok = matches!(after, Some(' ') | None);
        if before_ok && after_ok {
            // Sprawdzamy, czy to na pewno PRIVMSG do Poorchat (nie np. nick "LOGIN").
            if s[..pos].contains("Poorchat") || s[..pos].contains("PRIVMSG") {
                return Some(pos);
            }
        }
        from = pos + 5;
    }
    None
}

fn find_word(s: &str, word: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(rel) = s[from..].find(word) {
        let pos = from + rel;
        let before_ok = pos == 0 || matches!(s.as_bytes()[pos - 1], b' ' | b':');
        if before_ok {
            return Some(pos);
        }
        from = pos + word.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_password_in_login() {
        assert_eq!(
            redact("PRIVMSG Poorchat :LOGIN Wotan91 tajne"),
            "PRIVMSG Poorchat :LOGIN Wotan91 ***"
        );
    }

    #[test]
    fn masks_echo_login_with_prefix_and_tags() {
        let line = "@label=abc :Wotan91!u@h PRIVMSG Poorchat :LOGIN Wotan91 tajne haslo";
        let out = redact(line);
        assert!(!out.contains("tajne"), "{out}");
        assert!(out.contains("LOGIN Wotan91 ***"), "{out}");
    }

    #[test]
    fn masks_authorization_token() {
        assert_eq!(redact("AUTHORIZATION abc123"), "AUTHORIZATION ***");
        assert_eq!(redact("AUTHORIZATION :abc123"), "AUTHORIZATION ***");
    }

    #[test]
    fn leaves_other_lines_alone() {
        assert_eq!(redact("JOIN #pancernik"), "JOIN #pancernik");
    }
}
