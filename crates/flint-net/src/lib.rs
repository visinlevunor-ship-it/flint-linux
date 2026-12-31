//! Networking for Flint: `netd` (DHCP on wired interfaces, Wi-Fi with WPA2, WPA3 and enterprise logins),
//! `net` (status and Wi-Fi commands) and `ping`. Everything here is Flint's own: netlink,
//! DHCP, DNS, the 802.11 handshake and its cryptography.

pub mod cli;
pub mod crypto;
pub mod dhcp;
pub use flint_web::dns;
pub mod eap;
pub mod eapol;
pub mod mschap;
pub mod netd;
pub mod netlink;
pub mod nl80211;
pub mod nts;
pub mod packet;
pub mod ping;
pub mod rtnl;
pub mod sae;
pub mod timesync;
pub mod tls12;
pub mod wifi;

pub use cli::net;
pub use netd::netd;
pub use ping::ping;
pub use timesync::timesync;
