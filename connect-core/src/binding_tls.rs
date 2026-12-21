//! TLS для уже подготовленной пары удостоверений. Сертификаты не выпускаются,
//! соединения не открываются. Привязка не реализует первое сопряжение Android.
use crate::{
    pairing::{BoundPeer, PairError, Pairing},
    protocol::{DeviceId, Identity, MAX_PACKET, Packet, WireError, decode, encode_identity},
    trust::{Certificate, Trust},
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::server::{NoServerSessionStorage, WebPkiClientVerifier};
use rustls::{
    ClientConfig, ClientConnection, Connection, RootCertStore, ServerConfig, ServerConnection,
};
use std::io::{self, Read, Write};
use std::num::NonZeroU64;
use std::sync::Arc;

#[derive(Debug)]
pub enum TlsError {
    InvalidCredentials,
    NotAuthenticated,
    WrongCertificate,
    WrongIdentity,
    Closed,
    Io(io::Error),
    Wire(WireError),
    Pair(PairError),
}

impl From<io::Error> for TlsError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<WireError> for TlsError {
    fn from(error: WireError) -> Self {
        Self::Wire(error)
    }
}
impl From<PairError> for TlsError {
    fn from(error: PairError) -> Self {
        Self::Pair(error)
    }
}

/// Только материалы, заранее поставленные через явный доверенный источник.
/// Ни объявление LAN, ни принятие TCP не вправе выбирать эти данные.
pub struct LocalCredentials {
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
}

impl LocalCredentials {
    pub fn new(
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<Self, TlsError> {
        if chain.is_empty()
            || chain.len() > 8
            || chain.iter().any(|c| c.is_empty() || c.len() > 16_384)
        {
            return Err(TlsError::InvalidCredentials);
        }
        Ok(Self { chain, key })
    }
}

/// Возможность подготовить соединение для одной заранее известной цели.
/// Ее ID связывает с leaf DER внешний источник уже проверенной настройки,
/// не строка из сети и не цитата из непроверенного сертификата.
pub struct ProvisionedPeer {
    id: DeviceId,
    der: CertificateDer<'static>,
}

impl ProvisionedPeer {
    pub fn new(id: DeviceId, der: CertificateDer<'static>) -> Result<Self, TlsError> {
        if der.is_empty() || der.len() > 16_384 {
            return Err(TlsError::InvalidCredentials);
        }
        Ok(Self { id, der })
    }
}

struct Link {
    tls: Connection,
    fatal: bool,
}

impl Link {
    fn new(mut tls: Connection) -> Self {
        tls.set_buffer_limit(Some(MAX_PACKET * 2));
        Self { tls, fatal: false }
    }

    fn receive(&mut self, input: &mut dyn Read) -> Result<usize, TlsError> {
        if self.fatal {
            return Err(TlsError::NotAuthenticated);
        }
        let count = self.tls.read_tls(input)?;
        if self.tls.process_new_packets().is_err() {
            self.fatal = true;
            return Err(TlsError::NotAuthenticated);
        }
        Ok(count)
    }

    fn drain(&mut self, output: &mut dyn Write) -> Result<usize, TlsError> {
        if self.fatal {
            return Err(TlsError::NotAuthenticated);
        }
        self.tls.write_tls(output).map_err(TlsError::Io)
    }
}

/// На этой стадии доступны лишь зашифрованные байты, нужные для рукопожатия.
pub struct Handshake {
    link: Link,
    peer: ProvisionedPeer,
    connection: NonZeroU64,
}

impl Handshake {
    pub fn client(
        credentials: LocalCredentials,
        roots: RootCertStore,
        server_name: ServerName<'static>,
        peer: ProvisionedPeer,
        connection: NonZeroU64,
    ) -> Result<Self, TlsError> {
        if roots.is_empty() {
            return Err(TlsError::InvalidCredentials);
        }
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| TlsError::InvalidCredentials)?
            .with_root_certificates(roots)
            .with_client_auth_cert(credentials.chain, credentials.key)
            .map_err(|_| TlsError::InvalidCredentials)?;
        config.resumption = rustls::client::Resumption::disabled();
        config.enable_early_data = false;
        let client = ClientConnection::new(Arc::new(config), server_name)
            .map_err(|_| TlsError::InvalidCredentials)?;
        Ok(Self {
            link: Link::new(Connection::Client(client)),
            peer,
            connection,
        })
    }

    pub fn server(
        credentials: LocalCredentials,
        roots: RootCertStore,
        peer: ProvisionedPeer,
        connection: NonZeroU64,
    ) -> Result<Self, TlsError> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verification =
            WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                .build()
                .map_err(|_| TlsError::InvalidCredentials)?;
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| TlsError::InvalidCredentials)?
            .with_client_cert_verifier(verification)
            .with_single_cert(credentials.chain, credentials.key)
            .map_err(|_| TlsError::InvalidCredentials)?;
        config.send_tls13_tickets = 0;
        config.session_storage = Arc::new(NoServerSessionStorage {});
        config.max_early_data_size = 0;
        let server =
            ServerConnection::new(Arc::new(config)).map_err(|_| TlsError::InvalidCredentials)?;
        Ok(Self {
            link: Link::new(Connection::Server(server)),
            peer,
            connection,
        })
    }

    pub fn receive_tls(&mut self, input: &mut dyn Read) -> Result<usize, TlsError> {
        self.link.receive(input)
    }
    pub fn drain_tls(&mut self, output: &mut dyn Write) -> Result<usize, TlsError> {
        self.link.drain(output)
    }

    pub fn authenticate(self) -> Result<IdentityChannel, TlsError> {
        if self.link.fatal || self.link.tls.is_handshaking() {
            return Err(TlsError::NotAuthenticated);
        }
        let actual = self
            .link
            .tls
            .peer_certificates()
            .and_then(|certs| certs.first())
            .ok_or(TlsError::NotAuthenticated)?;
        if actual.as_ref() != self.peer.der.as_ref() {
            return Err(TlsError::WrongCertificate);
        }
        Ok(IdentityChannel {
            link: self.link,
            peer: self.peer,
            connection: self.connection,
            received: Vec::new(),
            wrote_identity: false,
            peer_seen: false,
        })
    }
}

/// Прикладные данные до проверки отпечатка и открытой identity не выдаются.
pub struct IdentityChannel {
    link: Link,
    peer: ProvisionedPeer,
    connection: NonZeroU64,
    received: Vec<u8>,
    wrote_identity: bool,
    peer_seen: bool,
}

impl IdentityChannel {
    pub fn write_identity(&mut self, id: u64, identity: &Identity) -> Result<(), TlsError> {
        if self.link.fatal || self.wrote_identity {
            return Err(TlsError::NotAuthenticated);
        }
        let frame = encode_identity(id, identity)?;
        if let Err(e) = self.link.tls.writer().write_all(&frame) {
            self.link.fatal = true;
            return Err(e.into());
        }
        self.wrote_identity = true;
        Ok(())
    }

    pub fn receive_tls(&mut self, input: &mut dyn Read) -> Result<usize, TlsError> {
        self.link.receive(input)
    }
    pub fn drain_tls(&mut self, output: &mut dyn Write) -> Result<usize, TlsError> {
        self.link.drain(output)
    }

    /// Проверяет только первую identity, полученную из этого TLS-соединения.
    /// Возвращённый автомат не получает команд до явного локального решения.
    pub fn bind_identity(&mut self, trust: &Trust) -> Result<Option<Pairing>, TlsError> {
        if self.link.fatal || self.peer_seen {
            return Err(TlsError::NotAuthenticated);
        }
        let mut byte = [0];
        let frame = loop {
            match self.link.tls.reader().read(&mut byte) {
                Ok(0) => break Err(TlsError::Closed),
                Ok(_) => {
                    self.received.push(byte[0]);
                    if self.received.len() > MAX_PACKET {
                        break Err(TlsError::Wire(WireError::TooLong));
                    }
                    if byte[0] == b'\n' {
                        break Ok(decode(&self.received));
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => break Err(e.into()),
            }
        };
        let result = (|| {
            let Packet::Identity(identity) = frame?? else {
                return Err(TlsError::WrongIdentity);
            };
            if identity.device_id() != &self.peer.id {
                return Err(TlsError::WrongIdentity);
            }
            let cert = Certificate::try_from(self.peer.der.as_ref().to_vec())
                .map_err(|_| TlsError::InvalidCredentials)?;
            let bound = BoundPeer::from_authenticated_transport(
                &identity,
                &self.peer.id,
                self.connection,
                cert,
            )?;
            Ok(Some(Pairing::new(bound, trust)?))
        })();
        self.peer_seen = true;
        self.received.clear();
        if result.is_err() {
            self.link.fatal = true;
        }
        result
    }
}
