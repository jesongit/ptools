use image::RgbaImage;

pub(super) struct Alignment {
    pub shift: u32,
    // First row to replace in the previous viewport, before any fixed footer.
    pub seam: u32,
}

fn similar(a: &[u8], b: &[u8], tolerance: u8) -> bool {
    (0..3).all(|c| a[c].abs_diff(b[c]) <= tolerance)
}

pub(super) fn align(previous: &RgbaImage, next: &RgbaImage) -> Option<Alignment> {
    let (w, h) = previous.dimensions();
    if previous.dimensions() != next.dimensions() || h < 40 || w == 0 {
        return None;
    }
    let still = Alignment { shift: 0, seam: h };
    if previous == next {
        return Some(still);
    }
    // Static pixels (including sidebars and blank margins) must not vote for a shift.
    // Keep a bounded number of samples per row, but try every integer displacement.
    let stride = w as usize * 4;
    let a = previous.as_raw();
    let b = next.as_raw();
    let mut changes = vec![Vec::new(); h as usize];
    let margin = w / 24;
    for (y, row) in changes.iter_mut().enumerate() {
        for x in (margin..w - margin).step_by(w.div_ceil(64) as usize) {
            let i = y * stride + x as usize * 4;
            if !similar(&a[i..], &b[i..], 12) {
                row.push(i);
            }
        }
    }
    if changes.iter().all(Vec::is_empty) {
        return Some(still);
    }
    let step = h.div_ceil(160) as usize;
    let mut best = None;
    let mut best_score = 0;
    for shift in 1..=h - 32 {
        let delta = shift as usize * stride;
        let mut score = 0;
        let mut start = None;
        let mut rows = 0;
        let mut anchors = 0;
        // Compare in both directions so newly exposed white space cannot match
        // arbitrary blank rows. Find a contiguous moving band between fixed bars.
        for y in (0..h - shift).step_by(step) {
            let upper = &changes[y as usize];
            let lower = &changes[(y + shift) as usize];
            let total = (upper.len() + lower.len()) as i32;
            if total == 0 {
                continue;
            }
            let mut matched = 0;
            for &i in upper {
                if similar(&b[i..], &a[i + delta..], 8) {
                    matched += 1;
                    // Require evidence of content moving from one row to another,
                    // not just text disappearing into a uniform background.
                    if !similar(&a[i + delta..], &b[i + delta..], 12) {
                        anchors += 1;
                    }
                }
            }
            for &i in lower {
                if similar(&a[i..], &b[i - delta..], 8) {
                    matched += 1;
                }
            }
            let votes = matched - 4 * (total - matched);
            score += votes;
            if score <= 0 {
                score = 0;
                start = None;
                rows = 0;
                anchors = 0;
            } else if votes > 0 {
                rows += 1;
                let first = *start.get_or_insert(y);
                if score >= 12 && score > best_score && anchors >= 4 && rows >= 3 && y - first >= 16
                {
                    best_score = score;
                    best = Some(Alignment {
                        shift,
                        seam: y + shift,
                    });
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn sparse_content_with_sidebar_and_changing_scrollbar() {
        let frame = |offset: u32| {
            RgbaImage::from_fn(640, 480, |x, y| {
                let line = (y + offset) / 26;
                let ink = (y + offset) % 26 < 12
                    && (240..510).contains(&x)
                    && (x * 7 + line * 31) % 97 < 40;
                let sidebar = x < 220 && y % 30 < 10;
                let scrollbar = x > 625 && (offset..offset + 70).contains(&y);
                if ink || sidebar || scrollbar {
                    Rgba([20, 24, 34, 255])
                } else {
                    Rgba([255; 4])
                }
            })
        };
        let initial = frame(0);
        let next = frame(91);
        assert_eq!(align(&initial, &next).map(|a| a.shift), Some(91));
        let blank = RgbaImage::from_pixel(640, 480, Rgba([255; 4]));
        assert!(align(&initial, &blank).is_none());
        assert!(align(&blank, &next).is_none());
    }
}
