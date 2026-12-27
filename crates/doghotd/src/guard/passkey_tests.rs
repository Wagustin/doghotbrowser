use super::*;
use ring::{
    rand::SystemRandom,
    signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
};

const ORIGIN: &str = "https://help.example";

/// What a phone would answer, so each part can be spoiled on its own.
#[derive(Clone)]
pub(crate) struct Phone {
    pkcs8: Vec<u8>,
    pub id: Vec<u8>,
    pub rp_id: &'static str,
    pub origin: &'static str,
    pub flags: u8,
}

impl Phone {
    pub fn new(seed: u8) -> Self {
        Self {
            pkcs8: EcdsaKeyPair::generate_pkcs8(
                &ECDSA_P256_SHA256_ASN1_SIGNING,
                &SystemRandom::new(),
            )
            .unwrap()
            .as_ref()
            .to_vec(),
            id: vec![seed; 20],
            rp_id: "help.example",
            origin: ORIGIN,
            flags: PRESENT | VERIFIED,
        }
    }

    fn key(&self) -> EcdsaKeyPair {
        let random = SystemRandom::new();
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &self.pkcs8, &random).unwrap()
    }

    fn client(&self, kind: &str, challenge: &str) -> Vec<u8> {
        let challenge = URL_SAFE_NO_PAD.encode(challenge);
        serde_json::json!({"type": kind, "challenge": challenge, "origin": self.origin})
            .to_string()
            .into_bytes()
    }

    fn data(&self, flags: u8) -> Vec<u8> {
        let mut data = Sha256::digest(self.rp_id).to_vec();
        data.push(flags);
        data.extend([0; 4]);
        data
    }

    fn reply(&self, client: &[u8], data: &[u8]) -> Reply {
        Reply {
            id: URL_SAFE_NO_PAD.encode(&self.id),
            client_data: URL_SAFE_NO_PAD.encode(client),
            auth_data: URL_SAFE_NO_PAD.encode(data),
            signature: String::new(),
            public_key: String::new(),
        }
    }

    pub fn create(&self, challenge: &str) -> Reply {
        let mut data = self.data(self.flags | HAS_CREDENTIAL);
        data.extend([0; 16]);
        data.extend(u16::try_from(self.id.len()).unwrap().to_be_bytes());
        data.extend(&self.id);
        let mut reply = self.reply(&self.client("webauthn.create", challenge), &data);
        let key = self.key();
        reply.public_key = URL_SAFE_NO_PAD.encode([&SPKI[..], key.public_key().as_ref()].concat());
        reply
    }

    pub fn get(&self, challenge: &str) -> Reply {
        let client = self.client("webauthn.get", challenge);
        let data = self.data(self.flags);
        let mut reply = self.reply(&client, &data);
        let signed = [data, Sha256::digest(&client).to_vec()].concat();
        let signature = self.key().sign(&SystemRandom::new(), &signed).unwrap();
        reply.signature = URL_SAFE_NO_PAD.encode(signature.as_ref());
        reply
    }
}

pub(crate) fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("doghot-key-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_key_is_kept_and_signs_in() {
    let dir = folder("signs");
    let store = Store::new(&dir, ORIGIN).unwrap();
    let phone = Phone::new(7);
    assert_eq!(store.registered(), Registered::None);
    store.register(&phone.create("one"), "one").unwrap();
    assert!(matches!(store.registered(), Registered::Keys(_)));
    assert!(store.verify(&phone.get("two"), "two"));
    // A reply to an earlier question is worth nothing.
    assert!(!store.verify(&phone.get("two"), "three"));
    std::fs::remove_file(dir.join(FILE)).unwrap();
    assert!(!store.verify(&phone.get("two"), "two"));
}

#[test]
fn anything_altered_is_refused() {
    let dir = folder("altered");
    let store = Store::new(&dir, ORIGIN).unwrap();
    let phone = Phone::new(7);
    store.register(&phone.create("c"), "c").unwrap();
    // Another key using the same id.
    let mut thief = Phone::new(9);
    thief.id = phone.id.clone();
    assert!(!store.verify(&thief.get("c"), "c"));
    for spoil in [
        |p: &mut Phone| p.origin = "https://help.example.evil",
        |p: &mut Phone| p.rp_id = "example",
        |p: &mut Phone| p.flags = PRESENT,
        |p: &mut Phone| p.flags = VERIFIED,
    ] {
        let mut other = phone.clone();
        spoil(&mut other);
        assert!(!store.verify(&other.get("c"), "c"));
        assert!(store.register(&other.create("c"), "c").is_err());
    }
    // A registration reply does not sign in, nor the other way round.
    assert!(!store.verify(&phone.create("c"), "c"));
    assert!(store.register(&phone.get("c"), "c").is_err());
    let mut broken = phone.get("c");
    broken.signature = URL_SAFE_NO_PAD.encode([1, 2, 3]);
    assert!(!store.verify(&broken, "c"));
}

#[test]
fn a_broken_file_and_a_moved_address() {
    let dir = folder("broken");
    let store = Store::new(&dir, ORIGIN).unwrap();
    store.register(&Phone::new(7).create("c"), "c").unwrap();
    let moved = Store::new(&dir, "https://other.example").unwrap();
    assert_eq!(moved.registered(), Registered::None);
    std::fs::write(dir.join(FILE), "{").unwrap();
    assert_eq!(store.registered(), Registered::Broken);
}

#[test]
fn only_a_lasting_name_can_hold_a_key() {
    let dir = folder("names");
    for origin in [
        "http://127.0.0.1:7999",
        "https://10.0.0.1",
        "https://[::1]:7310",
        "https://some-words.trycloudflare.com",
    ] {
        assert!(Store::new(&dir, origin).is_none(), "{origin}");
    }
    let local = Store::new(&dir, "http://localhost:7999").unwrap();
    assert_eq!(local.rp_id(), "localhost");
}

#[test]
fn keys_add_up_to_a_limit_and_a_broken_file_stays() {
    let dir = folder("many");
    let store = Store::new(&dir, ORIGIN).unwrap();
    for seed in 0..10 {
        store.register(&Phone::new(seed).create("c"), "c").unwrap();
    }
    assert!(store.register(&Phone::new(10).create("c"), "c").is_err());
    assert!(store.register(&Phone::new(1).create("c"), "c").is_err());
    assert!(store.newest().is_some());
    std::fs::write(dir.join(FILE), "[").unwrap();
    assert!(store.register(&Phone::new(1).create("c"), "c").is_err());
    assert_eq!(std::fs::read(dir.join(FILE)).unwrap(), b"[");
}
