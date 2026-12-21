#![cfg(all(target_os = "linux", feature = "linux-lan"))]
use hikari_connect_core::discovery::linux::{PassiveDiscovery, ipv4_choices};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

#[test]
#[ignore = "только в отдельном сетевом пространстве имён hksynth"]
fn receives_three_exact_destinations_from_synthetic_peer() {
    assert_eq!(
        std::env::var("HIKARI_TEST_PRIVATE_NETNS").as_deref(),
        Ok("hksynth")
    );
    let now = Instant::now();
    let choice = ipv4_choices()
        .unwrap()
        .into_iter()
        .find(|c| c.name == "hksynth" && c.local == Ipv4Addr::new(192, 168, 201, 1))
        .unwrap();
    let mut discovery = PassiveDiscovery::start(choice.clone(), now).unwrap();
    assert!(PassiveDiscovery::start(choice, now).is_err());
    let mut actual = Vec::new();
    while now.elapsed() < Duration::from_secs(5) {
        let t = Instant::now();
        discovery.tick(t).unwrap();
        actual = discovery
            .candidates(t)
            .map(|p| p.identity().device_name().to_owned())
            .collect();
        if actual.len() == 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(actual, ["directed", "limited", "unicast"]);
    discovery.stop();
    assert!(!discovery.is_active(Instant::now()));
}
