//! Имена, которые сервер сообщает о себе до входа: своё и домена. Логин без домена можно
//! понять двояко, как локальный или доменный. Перебирать нельзя: лишняя неудача приближает
//! блокировку записи. Поэтому показываем оба имени, а выбирает пользователь.
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct Names {
    pub server: String,
    /// Пусто, если сервер не в домене.
    pub domain: String,
}

/// Спрашивает у сервера его имена. Логин и пароль при этом не отправляются.
pub fn ask(host: &str, port: u16) -> Option<Names> {
    let wait = Duration::from_secs(5);
    let mut tcp = (host, port).to_socket_addrs().ok()?.find_map(|a| TcpStream::connect_timeout(&a, wait).ok())?;
    tcp.set_read_timeout(Some(wait)).ok()?;
    tcp.set_write_timeout(Some(wait)).ok()?;
    // Запрос соединения RDP с проверкой пользователя на уровне сети (TLS и CredSSP).
    tcp.write_all(&[3, 0, 0, 19, 14, 0xE0, 0, 0, 0, 0, 0, 1, 0, 8, 0, 3, 0, 0, 0]).ok()?;
    let mut answer = [0; 19];
    tcp.read_exact(&mut answer).ok()?;
    if answer[11] != 2 || answer[15] & 2 == 0 {
        return None;
    }
    // Сертификат не проверяем: ничего секретного не передаём, а сверит его сам компонент при входе.
    let tls = native_tls::TlsConnector::builder()
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .ok()?;
    let mut tls = tls.connect(host, tcp).ok()?;
    tls.write_all(&hello()).ok()?;
    let mut reply = vec![0; 8192];
    let mut len = 0;
    while len < reply.len() {
        match tls.read(&mut reply[len..]) {
            Ok(n) if n > 0 => len += n,
            _ => break,
        }
        if let Some(names) = parse(&reply[..len]) {
            return Some(names);
        }
    }
    None
}

/// TSRequest с первым сообщением NTLM.
fn hello() -> Vec<u8> {
    let mut ntlm = b"NTLMSSP\0\x01\0\0\0\x97\x82\x08\xE2".to_vec();
    ntlm.extend([0; 16]);
    ntlm.extend([10, 0, 0x63, 0x45, 0, 0, 0, 15]);
    // Всё сообщение короче 128 байт, поэтому длина DER занимает один байт.
    let der = |tag: u8, body: &[u8]| [&[tag, body.len() as u8], body].concat();
    let token = der(0xA1, &der(0x30, &der(0x30, &der(0xA0, &der(4, &ntlm)))));
    der(0x30, &[der(0xA0, &der(2, &[6])), token].concat())
}

/// Достаёт имена NetBIOS из ответа NTLM. None, если ответ пришёл не целиком.
fn parse(reply: &[u8]) -> Option<Names> {
    let start = reply.windows(12).position(|w| w == b"NTLMSSP\0\x02\0\0\0")?;
    let msg = &reply[start..];
    let word = |b: &[u8], i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize);
    let (len, at) = (word(msg, 40)?, word(msg, 44)?);
    let mut info = msg.get(at..at + len)?;
    let (mut server, mut domain) = (String::new(), String::new());
    loop {
        let (kind, len) = (word(info, 0)?, word(info, 2)?);
        let value = info.get(4..4 + len)?;
        match kind {
            0 => break,
            1 | 2 => {
                let units: Vec<u16> = value.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
                *if kind == 1 { &mut server } else { &mut domain } = String::from_utf16(&units).ok()?;
            }
            _ => {}
        }
        info = &info[4 + len..];
    }
    // Вне домена сервер называет вместо домена сам себя.
    if domain.eq_ignore_ascii_case(&server) {
        domain.clear();
    }
    (!server.is_empty() || !domain.is_empty()).then_some(Names { server, domain })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_is_valid_der() {
        let h = hello();
        assert!(h.len() < 128);
        assert_eq!(h[1] as usize, h.len() - 2);
    }

    #[test]
    fn domain_from_challenge() {
        let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
        let pair = |kind: u16, v: &[u8]| [&kind.to_le_bytes()[..], &(v.len() as u16).to_le_bytes(), v].concat();
        let info = [pair(1, &wide("SRV")), pair(2, &wide("CORP")), pair(0, &[])].concat();
        let mut msg = b"\x30\x81\x00NTLMSSP\0\x02\0\0\0".to_vec();
        msg.extend([0; 28]);
        msg.extend((info.len() as u16).to_le_bytes());
        msg.extend((info.len() as u16).to_le_bytes());
        msg.extend(56u32.to_le_bytes());
        msg.extend([0; 8]);
        msg.extend(&info);
        assert_eq!(parse(&msg), Some(Names { server: "SRV".into(), domain: "CORP".into() }));
        for cut in 0..msg.len() {
            assert_eq!(parse(&msg[..cut]), None);
        }
    }

    /// Живая проверка: MULTIRDP_HOST=адрес cargo test -- --ignored asks_server
    #[test]
    #[ignore]
    fn asks_server() {
        println!("{:?}", ask(&std::env::var("MULTIRDP_HOST").unwrap(), 3389));
    }
}
