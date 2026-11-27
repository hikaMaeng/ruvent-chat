//! The client's identity, kept on the client.
//!
//! On the first run the TUI asks for a nickname, makes a random uuid and saves
//! both here. Later runs read the file and connect at once. The uuid is what the
//! server knows the client by; the nickname never leaves the client except
//! inside cards. Nobody checks that nicknames are unique.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub client: Uuid,
    pub nickname: String,
}

/// Longest nickname, in characters.
pub const NICKNAME_CHARS: usize = 32;

impl Profile {
    /// A new identity for `nickname` (trimmed). `Err` when it is empty, too long or has control characters.
    pub fn create(nickname: &str) -> Result<Profile, String> {
        let nickname = check_nickname(nickname)?;
        Ok(Profile { client: Uuid::new_v4(), nickname })
    }
}

pub fn check_nickname(raw: &str) -> Result<String, String> {
    let nickname = raw.trim();
    if nickname.is_empty() {
        return Err("닉네임이 비어 있다".into());
    }
    if nickname.chars().count() > NICKNAME_CHARS {
        return Err(format!("닉네임은 {NICKNAME_CHARS}자까지다"));
    }
    if nickname.chars().any(char::is_control) {
        return Err("닉네임에 제어 문자가 있다".into());
    }
    Ok(nickname.to_owned())
}

/// The default profile file: `<config dir>/ruvent-chat/profile.json`.
pub fn default_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("ruvent-chat").join("profile.json")
}

/// `Ok(None)`: no profile yet (first run).
pub fn load(path: &Path) -> io::Result<Option<Profile>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Writes the profile (UTF-8 JSON), creating the directory; replaces the file through a rename.
pub fn save(path: &Path, profile: &Profile) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_vec_pretty(profile).map_err(io::Error::other)?;
    let partial = path.with_extension("json.partial");
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("chat-profile-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("nested").join("profile.json")
    }

    #[test]
    fn a_saved_profile_loads_back_unchanged() {
        let path = scratch("roundtrip");
        assert_eq!(load(&path).unwrap(), None, "first run: no profile");
        let profile = Profile::create("  앨리스 ").unwrap();
        assert_eq!(profile.nickname, "앨리스");
        save(&path, &profile).unwrap();
        assert_eq!(load(&path).unwrap(), Some(profile));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("앨리스"), "stored as UTF-8 text: {text}");
    }

    #[test]
    fn every_new_profile_has_its_own_uuid_even_with_the_same_nickname() {
        let a = Profile::create("bob").unwrap();
        let b = Profile::create("bob").unwrap();
        assert_ne!(a.client, b.client);
    }

    #[test]
    fn bad_nicknames_are_refused() {
        assert!(Profile::create("   ").is_err());
        assert!(Profile::create(&"가".repeat(NICKNAME_CHARS + 1)).is_err());
        assert!(Profile::create("a\tb").is_err());
        assert!(Profile::create(&"가".repeat(NICKNAME_CHARS)).is_ok());
    }

    #[test]
    fn a_broken_file_is_an_error_not_a_silent_new_identity() {
        let path = scratch("broken");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{not json").unwrap();
        assert!(load(&path).is_err());
    }
}
