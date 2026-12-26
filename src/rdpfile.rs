//! Разбор файлов .rdp, которые сохраняет обычный клиент Windows.
use crate::profiles::Profile;

pub fn parse(raw: &[u8], title: &str) -> Option<Profile> {
    let text = match raw {
        [0xFF, 0xFE, rest @ ..] => {
            let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            String::from_utf16_lossy(&units)
        }
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(raw).into_owned(),
    };
    let mut p = Profile { name: title.into(), ..Default::default() };
    let (mut domain, mut port, mut use_gateway) = (String::new(), None, true);
    for line in text.lines() {
        // Формат строки: имя:тип:значение. В значении могут быть двоеточия.
        let mut parts = line.trim().splitn(3, ':');
        let (Some(key), Some(_), Some(value)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let on = value == "1";
        match key.to_ascii_lowercase().as_str() {
            "full address" => p.host = value.into(),
            "server port" => port = value.parse().ok(),
            "username" => p.user = value.into(),
            "domain" => domain = value.into(),
            "gatewayhostname" => p.gateway = value.into(),
            "gatewayusagemethod" => use_gateway = matches!(value, "1" | "2"),
            "redirectclipboard" => p.clipboard = on,
            "redirectprinters" => p.printers = on,
            "drivestoredirect" => p.drives = !value.is_empty(),
            "connection type" => p.slow = value == "1",
            "administrative session" => p.admin = on,
            "use multimon" => p.multimon = on,
            "audiomode" => p.audio = match value { "1" => "remote", "2" => "off", _ => "local" }.into(),
            "authentication level" => p.verify = match value { "0" => "never", "1" => "strict", _ => "ask" }.into(),
            _ => {}
        }
    }
    if !use_gateway {
        p.gateway.clear();
    }
    if !domain.is_empty() && !p.user.is_empty() && !p.user.contains(['\\', '@']) {
        p.user = format!("{domain}\\{}", p.user);
    }
    if let Some(port) = port {
        p.port = port;
    }
    p.tidy().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "full address:s:srv.corp.ua:3390\r\nusername:s:ivan\r\ndomain:s:CORP\r\naudiomode:i:2\r\n\
        redirectclipboard:i:0\r\nconnection type:i:1\r\ngatewayhostname:s:gw.corp.ua\r\ngatewayusagemethod:i:1\r\n";

    #[test]
    fn utf8_and_utf16() {
        let mut wide = vec![0xFF, 0xFE];
        wide.extend(FILE.encode_utf16().flat_map(u16::to_le_bytes));
        for raw in [FILE.as_bytes().to_vec(), wide] {
            let p = parse(&raw, "Офис").unwrap();
            assert_eq!((p.name.as_str(), p.host.as_str(), p.port), ("Офис", "srv.corp.ua", 3390));
            assert_eq!((p.user.as_str(), p.audio.as_str()), (r"CORP\ivan", "off"));
            assert_eq!((p.clipboard, p.slow, p.gateway.as_str()), (false, true, "gw.corp.ua"));
        }
    }

    #[test]
    fn unused_gateway_and_empty_file() {
        let p = parse(b"full address:s:a\ngatewayhostname:s:gw\ngatewayusagemethod:i:0", "x").unwrap();
        assert_eq!(p.gateway, "");
        assert!(parse(b"username:s:ivan", "x").is_none());
    }
}
