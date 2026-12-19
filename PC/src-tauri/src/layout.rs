//! Hitungan letak bilah terhadap taskbar Windows. Murni angka, jadi bisa diuji di Linux.
//!
//! Masalah yang diselesaikan: bilah bergaya "Taskbar" dulu dipasang di tepi monitor, sehingga
//! baris bawahnya tertutup taskbar. Di Windows 11 terbaru, `ABM_QUERYPOS` juga tidak selalu
//! menyisihkan taskbar, jadi hasilnya dipotong sendiri di sini.

#![cfg_attr(not(windows), allow(dead_code))]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct R {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl R {
    pub fn new(l: i32, t: i32, r: i32, b: i32) -> R {
        R { l, t, r, b }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    fn overlaps(&self, o: &R) -> bool {
        self.l < o.r && o.l < self.r && self.t < o.b && o.t < self.b
    }
}

/// Potong `area` supaya tidak menimpa taskbar `tb` (yang menempel di sisi `edge`).
/// `tb` diabaikan bila tidak berada di monitor yang sama dengan `area`, atau bila otomatis sembunyi.
pub fn clamp_by_taskbar(area: R, tb: Option<(Side, R, bool)>) -> R {
    let Some((edge, rc, autohide)) = tb else { return area };
    if autohide || !area.overlaps(&rc) {
        return area;
    }
    let mut a = area;
    match edge {
        Side::Bottom => a.b = a.b.min(rc.t),
        Side::Top => a.t = a.t.max(rc.b),
        Side::Left => a.l = a.l.max(rc.r),
        Side::Right => a.r = a.r.min(rc.l),
    }
    if a.w() < 1 || a.h() < 1 {
        return area;
    }
    a
}

/// Kotak bilah setebal `t` yang menempel di `edge` pada `area`: (x, y, lebar, tinggi).
pub fn strip(area: R, edge: Side, t: i32) -> (i32, i32, i32, i32) {
    match edge {
        Side::Left => (area.l, area.t, t, area.h()),
        Side::Right => (area.r - t, area.t, t, area.h()),
        Side::Top => (area.l, area.t, area.w(), t),
        Side::Bottom => (area.l, area.b - t, area.w(), t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: R = R { l: 0, t: 0, r: 1920, b: 1080 };
    const TB: R = R { l: 0, t: 1032, r: 1920, b: 1080 };

    #[test]
    fn bilah_bawah_berhenti_tepat_di_atas_taskbar() {
        let a = clamp_by_taskbar(MON, Some((Side::Bottom, TB, false)));
        assert_eq!(strip(a, Side::Bottom, 168), (0, 864, 1920, 168));
        assert_eq!(a.b, 1032);
    }

    #[test]
    fn bilah_kanan_tidak_masuk_ke_taskbar_bawah() {
        let a = clamp_by_taskbar(MON, Some((Side::Bottom, TB, false)));
        assert_eq!(strip(a, Side::Right, 320), (1600, 0, 320, 1032));
    }

    #[test]
    fn taskbar_atas_dan_samping() {
        let top = R::new(0, 0, 1920, 40);
        assert_eq!(clamp_by_taskbar(MON, Some((Side::Top, top, false))).t, 40);
        let left = R::new(0, 0, 60, 1080);
        assert_eq!(clamp_by_taskbar(MON, Some((Side::Left, left, false))).l, 60);
        let right = R::new(1860, 0, 1920, 1080);
        assert_eq!(clamp_by_taskbar(MON, Some((Side::Right, right, false))).r, 1860);
    }

    #[test]
    fn autohide_dan_monitor_lain_diabaikan() {
        assert_eq!(clamp_by_taskbar(MON, Some((Side::Bottom, TB, true))), MON);
        let other = R::new(1920, 1032, 3840, 1080);
        assert_eq!(clamp_by_taskbar(MON, Some((Side::Bottom, other, false))), MON);
        assert_eq!(clamp_by_taskbar(MON, None), MON);
    }

    #[test]
    fn hasil_rusak_tidak_dipakai() {
        let huge = R::new(0, -10, 1920, 2000);
        assert_eq!(clamp_by_taskbar(MON, Some((Side::Bottom, huge, false))), MON);
    }
}
