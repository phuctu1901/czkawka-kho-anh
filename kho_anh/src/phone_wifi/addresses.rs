//! The addresses a phone can reach this Mac at.

use std::{net::IpAddr, process::Command, sync::OnceLock};

/// The Bonjour name of this Mac without `.local`, as System Settings > Sharing shows it.
fn local_host_name() -> Option<&'static str> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(|| {
        let output = Command::new("/usr/sbin/scutil")
            .args(["--get", "LocalHostName"])
            .output()
            .ok()?;
        let name = String::from_utf8(output.stdout).ok()?.trim().to_string();
        (output.status.success() && !name.is_empty()).then_some(name)
    })
    .as_deref()
}

/// `http://<address>:<port>` for every IPv4 address of this Mac a phone could use, then the `.local` name.
/// With `all_interfaces` off the server answers this Mac only.
pub(super) fn reachable_addresses(port: u16, all_interfaces: bool) -> Vec<String> {
    if !all_interfaces {
        return vec![format!("http://127.0.0.1:{port}")];
    }
    let mut addresses: Vec<String> = if_addrs::get_if_addrs()
        .unwrap_or_else(|e| {
            log::warn!("Cannot list the network interfaces: {e}");
            Vec::new()
        })
        .into_iter()
        .filter_map(|interface| match interface.ip() {
            // Self-assigned addresses (no DHCP answer) lead nowhere.
            IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_link_local() => Some(format!("http://{ip}:{port}")),
            _ => None,
        })
        .collect();
    addresses.sort();
    addresses.dedup();
    if let Some(name) = local_host_name() {
        addresses.push(format!("http://{name}.local:{port}"));
    }
    addresses
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_carry_the_scheme_and_port_and_loopback_only_when_asked() {
        assert_eq!(reachable_addresses(2283, false), ["http://127.0.0.1:2283"]);
        for address in reachable_addresses(4000, true) {
            assert!(
                address.starts_with("http://") && address.ends_with(":4000"),
                "{address}"
            );
            assert!(!address.contains("127.0.0.1"), "{address}");
        }
    }
}
