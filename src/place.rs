//! Места виджета у краёв экрана.

/// Рабочая область монитора: левый, верхний, правый и нижний край.
pub type Area = (i32, i32, i32, i32);

/// Места по порядку; номер места — индекс плюс один, 0 означает «свободно».
pub const NAMES: [&str; 8] = [
    "Слева вверху", "Вверху по центру", "Справа вверху",
    "Слева по центру", "Справа по центру",
    "Слева внизу", "Внизу по центру", "Справа внизу",
];
pub const TOP_RIGHT: u8 = 3;

/// Левый верхний угол окна размером `size` для места `pin` (1..=8).
pub fn spot(area: Area, size: (i32, i32), gap: i32, pin: u8) -> (i32, i32) {
    let cell = if pin <= 4 { pin.max(1) - 1 } else { pin.min(8) }; // середина сетки 3x3 пропущена
    let along = |k: u8, lo: i32, hi: i32, len: i32| match k {
        0 => lo + gap,
        1 => lo + (hi - lo - len) / 2,
        _ => hi - len - gap,
    };
    // Высокое окно не должно уходить заголовком за верхний край.
    (along(cell % 3, area.0, area.2, size.0), along(cell / 3, area.1, area.3, size.1).max(area.1))
}

/// Место, к которому окно притянется, если его отпустили в точке `at`.
pub fn nearest(area: Area, size: (i32, i32), gap: i32, reach: i32, at: (i32, i32)) -> u8 {
    (1..=8)
        .map(|pin| {
            let p = spot(area, size, gap, pin);
            ((p.0 - at.0).abs().max((p.1 - at.1).abs()), pin)
        })
        .min()
        .filter(|(d, _)| *d <= reach)
        .map_or(0, |(_, pin)| pin)
}

#[cfg(test)]
mod tests {
    use super::*;
    // Второй монитор слева от основного.
    const AREA: Area = (-1920, 0, 0, 1152);

    #[test]
    fn covers_corners_and_edges() {
        let all: Vec<_> = (1..=8).map(|p| spot(AREA, (270, 200), 16, p)).collect();
        assert_eq!(all, [(-1904, 16), (-1095, 16), (-286, 16), (-1904, 476), (-286, 476), (-1904, 936), (-1095, 936), (-286, 936)]);
    }

    #[test]
    fn snaps_only_nearby() {
        let near = |x, y| nearest(AREA, (270, 200), 16, 48, (x, y));
        assert_eq!((near(-300, 900), near(-1080, 40), near(-400, 936), near(-800, 400)), (8, 2, 0, 0));
    }

    #[test]
    fn tall_window_keeps_its_header() {
        assert_eq!(spot(AREA, (270, 1150), 16, 8).1, 0);
    }
}
