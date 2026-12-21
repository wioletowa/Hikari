//! Чистое ядро для совместимости Hikari с пакетами KDE Connect.
//! Не запускает слушатели, не генерирует сертификаты и не изменяет настройки.
pub mod discovery;
pub mod pairing;
pub mod lan_preface;
pub mod protocol;
pub mod trust;
pub mod transport;

#[cfg(feature = "provisioned-tls")]
pub mod binding_tls;
