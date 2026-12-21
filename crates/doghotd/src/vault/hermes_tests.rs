use super::{decrypt_fernet, HermesVaultProvider};
use crate::vault::{totp, SecretProvider};
use std::{
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const TEST_KEY: &str = "RZXwo7086vwsSgFs2NQncuNoEJv9P04r8NMX0BuyvLg="; // gitleaks:allow
const TEST_TOKEN: &str = "gAAAAABrKDQnaTLbMAZ1sRi_bgTj_WW4VkTi0rINpmPGZsG8eL_3FeJ8qorhhS0nSAlNNj77sm7HFKdqIvE0Et0Sbl2S7vdTVJN9_95KnadaddWMtOnifJrLH9T3oINkX7bsySzWbZ0OuLLa2Yl68i0pCofbsOrrJCEaOWGuQINKyjlS6pPAdz8Bu9weme0eP4kXlQEOKVmUBRdDE9J2JFzmwbTNbdZBnoMKP8gcoRZT4YhXxNzoETPxsTZctXl0UpQ85Wz2harHsOKAav2ivnDNJohuWI-5-DbVAwuvMt0EbmAhAuLRmRK8pYSV4t9C_HdreWmRmQxV_-WAK3jLiKm55mr9v-sUNUShG48ERGShvyPxjiahmMcJbOsH7T45nKgm-itJYYJJrw4rgDByExBrl3qHZ56TzmKxwC9v6Fya_G89Cn8axbp3l7x_wG1v7Y3nPDx7BliQx9OVmuluVYxghU2du1wITT7CZb7vHR20wP_XWsUPuweSFW9fofVHtnYc0EUF9yudPsm4KjP4kkFJDchNmMNB_HgNtgOdYc60bhnX1UCBXxDHG4UvGLgOulhqn0sRhIsxeODxLzon9Mf5FCAExF7yKuXGC7qLnioHqrbZg6ekYrpv4Le_bEMB2C_go615eOMZBKVweC87_r1LO9g4qR5X8R-KcZ_YUa6kvaPOY7AgRLr4wpyKxPFS6XKcKs68kN3RQGQX-oT1gAHAsunrIgFvwL4AkaJCZGzuV1moscYv1HZzDGOJpjYgq9EiP9Xb3jY_IAW2qun8OYqRel4vsbBR3Sfc858iTZi8JfNuMzBXJHo-BVyFOQ810GuA90j2hT0JHMav1i1WMeDtmrOtcTjSz48KgpnnE7Wn61lX2FdtzOo="; // gitleaks:allow
const WRONG_KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="; // gitleaks:allow

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "doghot-hermes-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn hermes_provider_lists_metadata_and_resolves_fields() {
    let dir = temp_dir("ok");
    std::fs::write(dir.join("vault.key"), TEST_KEY).expect("write key");
    std::fs::write(dir.join("vault.json.enc"), TEST_TOKEN).expect("write token");
    let provider = HermesVaultProvider {
        dir: dir.clone(),
        allow: Some(vec!["vault_demo01".into(), "vault_card01".into()]),
    };

    let list = provider.list().expect("list vault");
    assert_eq!(list.len(), 2);
    let list_json = serde_json::to_string(&list).expect("serialize list");
    assert!(!list_json.contains("demo-fixture-value"));
    assert!(!list_json.contains("0000-0000-0000-0000"));

    let card = list
        .iter()
        .find(|m| m.id == "vault_card01")
        .expect("card meta");
    assert!(card.require_approval);
    let login = list
        .iter()
        .find(|m| m.id == "vault_demo01")
        .expect("login meta");
    assert!(!login.require_approval);

    let (_, user) = provider
        .resolve("vault_demo01", "username")
        .unwrap()
        .unwrap();
    assert_eq!(user, "alice@example.com");
    let (_, pass) = provider
        .resolve("vault_demo01", "password")
        .unwrap()
        .unwrap();
    assert_eq!(pass, "demo-fixture-value");
    let (_, otp) = provider.resolve("vault_demo01", "totp").unwrap().unwrap();
    assert_eq!(otp.len(), 8);
    assert!(otp.bytes().all(|b| b.is_ascii_digit()));
    let (_, num) = provider
        .resolve("vault_card01", "card_number")
        .unwrap()
        .unwrap();
    assert_eq!(num, "0000-0000-0000-0000");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hermes_provider_missing_or_empty_returns_empty() {
    let dir = temp_dir("empty");
    let provider = HermesVaultProvider {
        dir: dir.clone(),
        allow: Some(Vec::new()),
    };
    assert!(provider.list().expect("missing files").is_empty());

    std::fs::write(dir.join("vault.key"), TEST_KEY).expect("write key");
    std::fs::write(dir.join("vault.json.enc"), "  \n").expect("write empty");
    assert!(provider.list().expect("empty vault").is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hermes_items_are_hidden_without_allowlist() {
    let dir = temp_dir("allowlist");
    std::fs::write(dir.join("vault.key"), TEST_KEY).expect("write key");
    std::fs::write(dir.join("vault.json.enc"), TEST_TOKEN).expect("write token");
    let provider = HermesVaultProvider {
        dir: dir.clone(),
        allow: Some(Vec::new()),
    };
    assert!(provider.list().expect("list vault").is_empty());
    assert!(provider
        .resolve("vault_card01", "card_number")
        .expect("resolve")
        .is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hermes_wildcard_allows_all_items_and_keeps_payment_approval() {
    let dir = temp_dir("wildcard");
    std::fs::write(dir.join("vault.key"), TEST_KEY).expect("write key");
    std::fs::write(dir.join("vault.json.enc"), TEST_TOKEN).expect("write token");
    let provider = HermesVaultProvider {
        dir: dir.clone(),
        allow: Some(vec!["*".into()]),
    };
    let list = provider.list().expect("list vault");
    assert!(list
        .iter()
        .any(|m| m.id == "vault_demo01" && !m.require_approval));
    assert!(list
        .iter()
        .any(|m| m.id == "vault_card01" && m.require_approval));
    assert!(provider
        .resolve("vault_demo01", "password")
        .expect("resolve")
        .is_some());

    let empty_entry = HermesVaultProvider {
        dir: dir.clone(),
        allow: Some(vec![String::new()]),
    };
    assert!(empty_entry.list().expect("list vault").is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hermes_decrypt_rejects_tampered_token_and_wrong_key() {
    let mut raw = TEST_TOKEN.as_bytes().to_vec();
    raw[40] = if raw[40] == b'a' { b'b' } else { b'a' };
    let tampered = String::from_utf8(raw).expect("ascii token");

    let err_tampered = decrypt_fernet(TEST_KEY, &tampered).unwrap_err();
    assert!(!err_tampered.contains("demo-fixture-value"));

    let err_key = decrypt_fernet(WRONG_KEY, TEST_TOKEN).unwrap_err();
    assert!(!err_key.contains("demo-fixture-value"));
}

#[test]
fn totp_supports_extended_sha256_and_sha512() {
    let code_256 = totp::generate("JBSWY3DPEHPK3PXP|8|60|SHA256", 1_700_000_000).unwrap();
    assert_eq!(code_256.len(), 8);
    assert!(code_256.bytes().all(|b| b.is_ascii_digit()));

    let code_512 = totp::generate("JBSWY3DPEHPK3PXP|7|30|SHA512", 1_700_000_000).unwrap();
    assert_eq!(code_512.len(), 7);
    assert!(code_512.bytes().all(|b| b.is_ascii_digit()));

    let plain = totp::generate("JBSWY3DPEHPK3PXP", 1_700_000_000).unwrap();
    assert_eq!(plain.len(), 6);
    assert!(plain.bytes().all(|b| b.is_ascii_digit()));

    assert!(totp::generate("JBSWY3DPEHPK3PXP|5|30|SHA1", 1_700_000_000).is_err());
    assert!(totp::generate("JBSWY3DPEHPK3PXP|6|0|SHA1", 1_700_000_000).is_err());
    assert!(totp::generate("JBSWY3DPEHPK3PXP|6|30|MD5", 1_700_000_000).is_err());
}
