//! The signature of an update. The update server says what the latest release
//! is and what its digest should be; the signature shows that this project
//! made the installer, even if the server or the GitHub account does not
//! tell the truth. The release workflow signs with `tauri signer`, whose
//! format is minisign's, wrapped in base64.

use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};

/// The private half is `UPDATE_SIGNING_KEY` in the repository's secrets.
/// Installed copies refuse updates signed with any other key.
const PUBLIC_KEY: &str = "RWQOBgQ/BAKd0fefymDd/QuTjO2me5otiGJzkCAQq1B2OSHNptP10Ey4";

/// Checks that `file` was signed as `version` (`0.7.0`).
pub(super) fn verify(file: &[u8], signature: &[u8], version: &str) -> Result<(), String> {
    is_signed(file, signature, version)
        .then_some(())
        .ok_or_else(|| "the update's signature is not valid".into())
}

fn is_signed(file: &[u8], signature: &[u8], version: &str) -> bool {
    let Some(signature) = STANDARD
        .decode(signature.trim_ascii())
        .ok()
        .and_then(|text| String::from_utf8(text).ok())
        .and_then(|text| Signature::decode(&text).ok())
    else {
        return false;
    };
    PublicKey::from_base64(PUBLIC_KEY)
        .is_ok_and(|key| key.verify(file, &signature, false).is_ok())
        // The signature covers this comment too, so an older release cannot
        // be passed off as a newer one.
        && signature
            .trusted_comment()
            .split('\t')
            .any(|part| part.strip_prefix("version:") == Some(version))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `abc`, signed as 0.7.0 with the real key.
    const SIGNED: &[u8] = b"dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVRT0JnUS9CQUtkMFphTFhUUmRQejVyd1NudDdzRGJCRGFkMXdEYzd1NnhWOUhEcE5kdVExMWtUejJZNTN3YWx3bEJQZTY5R0dQdUxPREM3aXczeXEvV0tRSHhCZlA5cXdnPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3OTY3NzI0CWZpbGU6cHJvYmUuYmluCXZlcnNpb246MC43LjAKWnNYZ3RDRWp0dm9WWllSajZidHcxL0lBa3BwLzFxMVFYOHBWMThzWWpVTjFuZDM0ZGJ6SXJYWk9ha0JjOFArZFJxOUMvOW9iYkd2OTgvbDlWQzZhQlE9PQo=";

    #[test]
    fn only_the_signed_file_and_version_pass() {
        assert!(verify(b"abc", SIGNED, "0.7.0").is_ok());
        assert!(verify(b"abd", SIGNED, "0.7.0").is_err());
        assert!(verify(b"abc", SIGNED, "0.8.0").is_err());
        assert!(verify(b"abc", b"", "0.7.0").is_err());
        assert!(verify(b"abc", b"not a signature", "0.7.0").is_err());
    }

    /// Run by the release workflow on the installer it is about to publish:
    /// one signed with another key would strand every installed copy.
    #[test]
    #[ignore = "needs a signed installer in SIGNED_INSTALLER"]
    fn the_installer_to_publish_is_signed() {
        let path = std::env::var("SIGNED_INSTALLER").unwrap();
        let file = std::fs::read(&path).unwrap();
        let signature = std::fs::read(format!("{path}.sig")).unwrap();
        verify(&file, &signature, env!("CARGO_PKG_VERSION")).unwrap();
    }
}
