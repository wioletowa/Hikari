#![cfg(feature = "provisioned-tls")]

use hikari_connect_core::{
    binding_tls::{Handshake, LocalCredentials, ProvisionedPeer, TlsError},
    protocol::{DeviceId, DeviceType, Identity, Pair},
    trust::Trust,
};
use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, PrivateKeyDer, ServerName},
};
use std::{io::Cursor, num::NonZeroU64, path::PathBuf, time::Instant};

fn fixture(file: &str) -> Vec<u8> {
    let path = PathBuf::from(
        std::env::var_os("HIKARI_TLS_QA_FIXTURES").expect("synthetic QA fixture directory"),
    );
    std::fs::read(path.join(file)).unwrap()
}

fn cert(name: &str) -> CertificateDer<'static> {
    CertificateDer::from(fixture(&format!("{name}.cert.der")))
}
fn credentials(name: &str) -> LocalCredentials {
    let key = PrivateKeyDer::try_from(fixture(&format!("{name}.key.der"))).unwrap();
    LocalCredentials::new(vec![cert(name)], key).unwrap()
}
fn roots() -> RootCertStore {
    let mut store = RootCertStore::empty();
    store.add(cert("trusted")).unwrap();
    store
}
fn id(n: u32) -> DeviceId {
    DeviceId::parse(&format!("{n:032x}")).unwrap()
}
fn conn(n: u64) -> NonZeroU64 {
    NonZeroU64::new(n).unwrap()
}

fn setup(peer_name: &'static str, expected_peer: &str) -> (Handshake, Handshake) {
    let client = Handshake::client(
        credentials("expected.test"),
        roots(),
        ServerName::try_from(peer_name).unwrap(),
        ProvisionedPeer::new(id(1), cert(expected_peer)).unwrap(),
        conn(11),
    )
    .unwrap();
    let server = Handshake::server(
        credentials("primary.test"),
        roots(),
        ProvisionedPeer::new(id(2), cert("expected.test")).unwrap(),
        conn(12),
    )
    .unwrap();
    (client, server)
}

fn pump(c: &mut Handshake, s: &mut Handshake) -> Result<(), TlsError> {
    for _ in 0..10 {
        let mut a = Vec::new();
        let mut b = Vec::new();
        c.drain_tls(&mut a)?;
        s.drain_tls(&mut b)?;
        if a.is_empty() && b.is_empty() {
            break;
        }
        for (one, bytes) in [(&mut *s, a), (&mut *c, b)] {
            let mut cursor = Cursor::new(bytes);
            while cursor.position() < cursor.get_ref().len() as u64 {
                assert_ne!(one.receive_tls(&mut cursor)?, 0);
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires fresh, synthetic HIKARI_TLS_QA_FIXTURES keys, never use production keys"]
fn authenticated_identity_still_needs_two_explicit_pairing_decisions() {
    let (mut client, mut server) = setup("primary.test", "primary.test");
    pump(&mut client, &mut server).unwrap();
    let mut client = client.authenticate().unwrap();
    let mut server = server.authenticate().unwrap();
    let identity = Identity::new(id(1), "Synthetic", DeviceType::Desktop, Some(1716)).unwrap();
    server.write_identity(0, &identity).unwrap();
    let mut encrypted = Vec::new();
    server.drain_tls(&mut encrypted).unwrap();
    let mut encrypted = Cursor::new(encrypted);
    while encrypted.position() < encrypted.get_ref().len() as u64 {
        assert_ne!(client.receive_tls(&mut encrypted).unwrap(), 0);
    }
    let mut trust = Trust::default();
    let mut pairing = client.bind_identity(&trust).unwrap().unwrap();
    let now = Instant::now();
    let (request, _) = pairing.request(now, 10, &trust).unwrap();
    pairing
        .receive(
            now,
            Pair {
                pair: true,
                timestamp: None,
            },
            &mut trust,
        )
        .unwrap();
    assert!(!pairing.is_trusted(&trust));
    pairing.confirm(now, request, true, &mut trust).unwrap();
    assert!(pairing.is_trusted(&trust));
    assert!(matches!(
        client.bind_identity(&trust),
        Err(TlsError::NotAuthenticated)
    ));
}

#[test]
#[ignore = "requires fresh, synthetic HIKARI_TLS_QA_FIXTURES keys, never use production keys"]
fn handshake_and_expected_leaf_are_both_required() {
    let (c, _) = setup("primary.test", "primary.test");
    assert!(matches!(c.authenticate(), Err(TlsError::NotAuthenticated)));
    let (mut c, mut s) = setup("primary.test", "other.test");
    pump(&mut c, &mut s).unwrap();
    assert!(matches!(c.authenticate(), Err(TlsError::WrongCertificate)));
    let (mut c, mut s) = setup("other.test", "primary.test");
    assert!(matches!(
        pump(&mut c, &mut s),
        Err(TlsError::NotAuthenticated)
    ));
}

#[test]
#[ignore = "requires fresh, synthetic HIKARI_TLS_QA_FIXTURES keys, never use production keys"]
fn identity_from_the_channel_must_match_preprovisioned_id() {
    let (mut c, mut s) = setup("primary.test", "primary.test");
    pump(&mut c, &mut s).unwrap();
    let mut c = c.authenticate().unwrap();
    let mut s = s.authenticate().unwrap();
    assert!(c.bind_identity(&Trust::default()).unwrap().is_none());
    let wrong = Identity::new(
        id(99),
        "Other synthetic ID",
        DeviceType::Desktop,
        Some(1716),
    )
    .unwrap();
    s.write_identity(0, &wrong).unwrap();
    let mut encrypted = Vec::new();
    s.drain_tls(&mut encrypted).unwrap();
    let mut encrypted = Cursor::new(encrypted);
    while encrypted.position() < encrypted.get_ref().len() as u64 {
        assert_ne!(c.receive_tls(&mut encrypted).unwrap(), 0);
    }
    assert!(matches!(
        c.bind_identity(&Trust::default()),
        Err(TlsError::WrongIdentity)
    ));
    assert!(matches!(
        c.bind_identity(&Trust::default()),
        Err(TlsError::NotAuthenticated)
    ));
}
