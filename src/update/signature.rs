//! The signature of `checksums.txt` (spec UP1 "Signature"): a minisign
//! signature, checked against the public keys compiled in from
//! `trusted-keys.txt`.
//!
//! The check is the only place that knows the signature format. A key is a
//! line of the file and a signature is a text; which algorithm they use
//! (Ed25519 today; `minisign-verify` also reads SLH-DSA keys, so a
//! post-quantum key can be added to the list without changing this code) is
//! decided by the key and the signature themselves.

use minisign_verify::{PublicKey, Signature};

/// The keys the release is allowed to be signed with.
const TRUSTED_KEYS: &str = include_str!("trusted-keys.txt");

/// The public keys compiled into this build, as minisign base64 strings.
pub fn trusted_keys() -> Vec<&'static str> {
    parse_keys(TRUSTED_KEYS)
}

fn parse_keys(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// Checks that `signature` (the text of a `.minisig` file) is a valid
/// signature of `data` by one of `keys`. Which key does not matter, so a key
/// can be replaced while old releases still verify.
pub fn verify(keys: &[&str], data: &[u8], signature: &[u8]) -> Result<(), String> {
    let text =
        std::str::from_utf8(signature).map_err(|_| "the signature is not text".to_owned())?;
    let signature = Signature::decode(text).map_err(|e| format!("unreadable signature: {e}"))?;
    let mut last = "no trusted key".to_owned();
    for key in keys {
        let key =
            PublicKey::from_base64(key).map_err(|e| format!("a built-in key is invalid: {e}"))?;
        // Legacy (not pre-hashed) Ed25519 signatures are accepted: the
        // signed text is small, and older minisign versions write them.
        match key.verify(data, &signature, true) {
            Ok(()) => return Ok(()),
            Err(e) => last = e.to_string(),
        }
    }
    Err(format!("not signed by a trusted key ({last})"))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Test key, made with the minisign crate; its secret half was dropped.
    pub(crate) const KEY: &str = "RWQMbeE8oEPet7bHUQgpTgjLOu0Cl8MUFsYJVETa8lOppUOcZzivmoVG";
    /// Another key, never used for signing.
    const OTHER: &str = "RWTSssWIn4LLFhXU3lfMECp8XaP0vVmkxy5LvXjYSGa3SRil0upBduJl";
    pub(crate) const DATA: &[u8] = b"aaaa  kaltstellen-2.0.0-windows-x86_64.exe\n";
    pub(crate) const SIG: &str = "untrusted comment: signature from rsign secret key
RUQMbeE8oEPet6K1Ghgyfx1d0xcbzA2a7YWagh7kuEoZuyhkrwJGdIhoEAKAJXPi2xg1MAIDjtQ36tVGV/eWcRj3kQ+8I0N+YgA=
trusted comment: timestamp:1 file:checksums.txt
fZlkldgb8mQyJaOWJwiLWm4xqgE5grHzs0z773K8nxYTF5H2Ar6s3Yxoqvn/UpEmukVTbEqUs5e7lj3EEvkeAQ==
";

    #[test]
    fn up1_accepts_a_signature_of_a_trusted_key() {
        verify(&[KEY], DATA, SIG.as_bytes()).unwrap();
        // Any listed key may be the one.
        verify(&[OTHER, KEY], DATA, SIG.as_bytes()).unwrap();
    }

    #[test]
    fn up1_refuses_other_data_other_keys_and_garbage() {
        assert!(verify(&[KEY], b"changed", SIG.as_bytes()).is_err());
        assert!(verify(&[OTHER], DATA, SIG.as_bytes()).is_err());
        assert!(verify(&[], DATA, SIG.as_bytes()).is_err());
        assert!(verify(&[KEY], DATA, b"junk").is_err());
        assert!(verify(&[KEY], DATA, &[0xff, 0xfe]).is_err());
        // A changed trusted comment breaks the second signature.
        let forged = SIG.replace("file:checksums.txt", "file:other.txt");
        assert!(verify(&[KEY], DATA, forged.as_bytes()).is_err());
    }

    #[test]
    fn up1_key_list_ignores_comments_and_blank_lines() {
        assert_eq!(
            parse_keys("# c\n\n  RWabc  \n#x\nRWdef\n"),
            ["RWabc", "RWdef"]
        );
        assert!(parse_keys("# nothing\n").is_empty());
    }

    #[test]
    fn up1_the_built_in_list_parses() {
        for key in trusted_keys() {
            PublicKey::from_base64(key).expect("a built-in key must be a valid minisign key");
        }
    }
}
