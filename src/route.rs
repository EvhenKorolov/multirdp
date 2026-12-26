//! Идёт ли дорога к серверу через VPN. Нужно, чтобы вместо «не отвечает» подсказать причину.
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use windows::Win32::NetworkManagement::IpHelper::{GetBestRoute2, GetIfEntry2, MIB_IF_ROW2, MIB_IPFORWARD_ROW2};
use windows::Win32::Networking::WinSock::SOCKADDR_INET;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    /// Через VPN.
    Vpn,
    /// Адрес из этой же сети, без маршрутизатора.
    Near,
    /// Внутренний адрес, а дорога к нему через обычный интернет-шлюз.
    Lost,
    /// Обычный адрес в интернете.
    Internet,
    /// Имя не нашлось.
    NoName,
}

pub fn way(host: &str, port: u16) -> Way {
    let Some(addr) = (host, port).to_socket_addrs().ok().and_then(|mut a| a.next()) else { return Way::NoName };
    let Some((direct, vpn)) = best(addr) else { return if private(addr.ip()) { Way::Lost } else { Way::Internet } };
    match () {
        _ if vpn => Way::Vpn,
        _ if direct => Way::Near,
        _ if private(addr.ip()) => Way::Lost,
        _ => Way::Internet,
    }
}

fn private(ip: IpAddr) -> bool {
    match ip {
        // 100.64.0.0/10 раздают провайдеры и VPN вроде Tailscale.
        IpAddr::V4(a) => a.is_private() || a.octets()[0] == 100 && a.octets()[1] & 0xC0 == 64,
        IpAddr::V6(a) => a.segments()[0] & 0xFE00 == 0xFC00,
    }
}

/// Без шлюза ли дорога и через VPN ли она.
fn best(addr: SocketAddr) -> Option<(bool, bool)> {
    unsafe {
        let to = SOCKADDR_INET::from(addr);
        let (mut row, mut from) = (MIB_IPFORWARD_ROW2::default(), SOCKADDR_INET::default());
        GetBestRoute2(None, 0, None, &to, 0, &mut row, &mut from).ok().ok()?;
        let direct = match addr {
            SocketAddr::V4(_) => row.NextHop.Ipv4.sin_addr.S_un.S_addr == 0,
            SocketAddr::V6(_) => row.NextHop.Ipv6.sin6_addr.u.Byte == [0; 16],
        };
        let mut card = MIB_IF_ROW2 { InterfaceIndex: row.InterfaceIndex, ..Default::default() };
        GetIfEntry2(&mut card).ok().ok()?;
        let text = |t: &[u16]| String::from_utf16_lossy(t.split(|c| *c == 0).next().unwrap_or_default());
        Some((direct, tunnel(card.Type, &text(&card.Description), &text(&card.Alias))))
    }
}

/// 23: PPP (встроенный VPN Windows), 53: виртуальный адаптер (WireGuard, OpenVPN DCO), 131: туннель.
fn tunnel(kind: u32, description: &str, alias: &str) -> bool {
    const NAMES: [&str; 13] = [
        "vpn", "tap-windows", "wireguard", "wintun", "fortinet", "anyconnect", "cisco secure client", "globalprotect",
        "pangp", "check point", "tailscale", "zerotier", "shrew soft",
    ];
    let name = format!("{description} {alias}").to_lowercase();
    matches!(kind, 23 | 53 | 131) || NAMES.iter().any(|n| name.contains(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vpn_adapters() {
        assert!(tunnel(6, "TAP-Windows Adapter V9 #2", "Подключение 2"));
        assert!(tunnel(53, "OpenVPN Data Channel Offload", "x"));
        assert!(tunnel(23, "WAN Miniport", "Работа"));
        assert!(!tunnel(71, "Intel(R) Wi-Fi 6E AX211 160MHz", "Беспроводная сеть"));
        assert!(!tunnel(6, "Hyper-V Virtual Ethernet Adapter", "vEthernet"));
    }

    #[test]
    fn ways() {
        assert_eq!(way("127.0.0.1", 1), Way::Near);
        assert_eq!(way("no-such-host.invalid", 1), Way::NoName);
        assert!(private("10.1.2.3".parse().unwrap()) && private("100.70.0.1".parse().unwrap()) && private("fd00::1".parse().unwrap()));
        assert!(!private("8.8.8.8".parse().unwrap()) && !private("172.32.0.1".parse().unwrap()) && !private("100.1.0.1".parse().unwrap()));
    }
}
