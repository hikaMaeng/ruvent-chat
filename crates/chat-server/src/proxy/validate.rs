//! Field checks at the protocol boundary. The directory trusts what passes here.

use crate::config::Limits;
use chat_protocol::Uuid;

/// A room title: trimmed, not empty, at most `title_chars` characters, no control characters.
pub fn title(raw: &str, limits: &Limits) -> Result<String, String> {
    let title = raw.trim();
    if title.is_empty() {
        return Err("the room title is empty".into());
    }
    if title.chars().count() > limits.title_chars {
        return Err(format!("the room title is longer than {} characters", limits.title_chars));
    }
    if title.chars().any(char::is_control) {
        return Err("the room title has a control character".into());
    }
    Ok(title.to_owned())
}

/// A card is the client's own; only its size is checked.
pub fn card(raw: &str, limits: &Limits) -> Result<(), String> {
    if raw.len() > limits.card_bytes {
        return Err(format!("the card is longer than {} bytes", limits.card_bytes));
    }
    Ok(())
}

pub fn text(raw: &str, limits: &Limits) -> Result<(), String> {
    if raw.trim().is_empty() {
        return Err("the message is empty".into());
    }
    if raw.len() > limits.text_bytes {
        return Err(format!("the message is longer than {} bytes", limits.text_bytes));
    }
    Ok(())
}

/// A room id is a ruvent channel: a UUIDv7.
pub fn room(id: Uuid) -> Result<(), String> {
    if id.get_version_num() != 7 {
        return Err("a room id is a UUIDv7".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_trimmed_and_bounded_in_characters_not_bytes() {
        let limits = Limits { title_chars: 3, ..Limits::default() };
        assert_eq!(title("  가나다 ", &limits), Ok("가나다".into()));
        assert!(title("가나다라", &limits).is_err());
        assert!(title("   ", &limits).is_err());
        assert!(title("a\u{7}", &limits).is_err());
    }

    #[test]
    fn cards_and_texts_are_bounded_in_bytes() {
        let limits = Limits { card_bytes: 4, text_bytes: 4, ..Limits::default() };
        assert!(card("abcd", &limits).is_ok());
        assert!(card("abcde", &limits).is_err());
        assert!(card("", &limits).is_ok(), "an empty card is the client's business");
        assert!(text("abcd", &limits).is_ok());
        assert!(text("가나", &limits).is_err(), "6 bytes");
        assert!(text(" \n", &limits).is_err());
    }

    #[test]
    fn only_v7_room_ids_pass() {
        assert!(room(Uuid::now_v7()).is_ok());
        assert!(room(Uuid::new_v4()).is_err());
    }
}
