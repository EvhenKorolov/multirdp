//! Что делать после обрыва: пробовать снова, спросить пароль или остановиться.
use std::time::Duration;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Verdict {
    /// Связь пропала, пробуем сами.
    Retry,
    /// Сервер не принял логин или пароль.
    Password,
    /// Пароль верный, но сервер требует ввести его в окне Windows, а не брать готовый.
    Prompt,
    /// Сеанс закончен намеренно, переподключаться нельзя.
    Ended(&'static str),
    /// Ошибка, которую повтор не исправит. Текст берётся у системы.
    Failed,
}

/// `code` приходит в OnDisconnected, `ext` из ExtendedDisconnectReason.
/// `was_up` означает, что рабочий стол уже открывался после команды пользователя.
pub fn verdict(code: i32, ext: i32, was_up: bool) -> Verdict {
    match ext {
        1 | 2 => return Verdict::Ended("Сеанс завершил администратор"),
        3 => return Verdict::Ended("Сервер отключил сеанс из-за бездействия"),
        4 => return Verdict::Ended("Вышло время, отведённое на сеанс"),
        5 => return Verdict::Ended("К этому сеансу подключились с другого компьютера"),
        7 | 9 => return Verdict::Ended("Сервер не разрешает этому пользователю удалённый вход"),
        // Сервер требует ввести пароль заново. Приходит вместе с 8455, пароль при этом верный.
        10 if !matches!(code, 2055 | 2567) => return Verdict::Prompt,
        11 => return Verdict::Ended("Сеанс отключён на удалённом компьютере"),
        12 => return Verdict::Ended("Вы вышли из системы на удалённом компьютере"),
        // Ошибки лицензирования.
        256..=266 => return Verdict::Failed,
        _ => {}
    }
    match code {
        1 => Verdict::Ended("Отключено"),
        2 => Verdict::Ended("Сеанс отключён на удалённом компьютере"),
        2055 | 2567 => Verdict::Password,
        8455 => Verdict::Prompt,
        // Пользователь ответил «Нет» на вопрос о сертификате.
        263 => Verdict::Ended("Вход отменён: сертификат сервера не подтверждён"),
        // Пользователь закрыл окно Windows с паролем.
        7943 => Verdict::Ended("Вход отменён: окно Windows с паролем закрыто"),
        // Учётная запись отключена, ограничена, просрочена или заблокирована; нужен NLA.
        // Повторы здесь опасны: домен блокирует запись после нескольких неудач.
        2311 | 2823 | 2825 | 3079 | 3335 | 3591 | 3847 | 7175 | 8711 => Verdict::Failed,
        _ if was_up => Verdict::Retry,
        // DNS, отказ в соединении, таймаут, сброс сокета.
        3 | 260 | 264 | 516 | 520 | 772 | 776 | 1028 | 1032 | 1288 | 1540 | 1796 | 2308 => Verdict::Retry,
        _ => Verdict::Failed,
    }
}

/// Размер стола для медленного канала: не больше 1280×800 с пропорциями окна.
pub fn small((w, h): (i32, i32)) -> (i32, i32) {
    let k = (1280.0 / w.max(1) as f64).min(800.0 / h.max(1) as f64).min(1.0);
    ((w as f64 * k).round() as i32, (h as f64 * k).round() as i32)
}

/// Пауза перед попыткой: сначала быстро, потом не чаще раза в 15 секунд.
pub fn delay(attempt: u32) -> Duration {
    const STEPS: [u64; 6] = [1, 2, 3, 5, 8, 15];
    Duration::from_secs(STEPS[(attempt as usize).min(STEPS.len() - 1)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_loss_is_retried() {
        for code in [260, 264, 516, 772, 1028, 2308] {
            assert_eq!(verdict(code, 0, false), Verdict::Retry, "{code}");
            assert_eq!(verdict(code, 0, true), Verdict::Retry, "{code}");
        }
        // Незнакомый код: повторяем, только если стол уже открывался.
        assert_eq!(verdict(4444, 0, true), Verdict::Retry);
        assert_eq!(verdict(4444, 0, false), Verdict::Failed);
    }

    #[test]
    fn deliberate_end_is_final() {
        for ext in [1, 2, 3, 4, 5, 7, 9, 11, 12] {
            assert!(matches!(verdict(2308, ext, true), Verdict::Ended(_)), "{ext}");
        }
        assert!(matches!(verdict(1, 0, true), Verdict::Ended(_)));
        assert!(matches!(verdict(7943, 0, false), Verdict::Ended(_)));
        assert!(matches!(verdict(263, 0, false), Verdict::Ended(_)));
        assert!(matches!(verdict(2, 0, true), Verdict::Ended(_)));
    }

    #[test]
    fn bad_logins_never_loop() {
        for code in [2055, 2567, 2823, 3079, 3335, 3591, 3847] {
            assert_ne!(verdict(code, 0, true), Verdict::Retry, "{code}");
        }
        assert_eq!(verdict(2055, 0, true), Verdict::Password);
        assert_eq!(verdict(2055, 10, false), Verdict::Password);
        assert_eq!(verdict(8455, 0, false), Verdict::Prompt);
        assert_eq!(verdict(8455, 10, false), Verdict::Prompt);
    }

    #[test]
    fn small_desktop_keeps_shape() {
        assert_eq!(small((1024, 760)), (1024, 760));
        assert_eq!(small((2560, 1440)), (1280, 720));
        assert_eq!(small((1000, 1600)), (500, 800));
    }

    #[test]
    fn delay_grows_to_a_cap() {
        let all: Vec<u64> = (0..9).map(|a| delay(a).as_secs()).collect();
        assert_eq!(all, [1, 2, 3, 5, 8, 15, 15, 15, 15]);
    }
}
