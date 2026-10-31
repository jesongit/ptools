use super::super::{Mark, Tool};
use image::RgbaImage;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct TimedMark {
    pub mark: Mark,
    pub range: [u32; 2],
    pub mosaic: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Boundary {
    Start,
    End,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Range {
    pub start: u32,
    pub end: u32,
}
impl Range {
    pub fn full(frames: u32) -> Self {
        Self {
            start: 0,
            end: frames.saturating_sub(1),
        }
    }
    pub fn clamp(&self, frame: u32) -> u32 {
        frame.clamp(self.start, self.end)
    }
    pub fn drag(&mut self, boundary: Boundary, frame: u32, current: u32, last: u32) -> u32 {
        match boundary {
            Boundary::Start => {
                self.start = frame.min(current).min(self.end);
                self.start
            }
            Boundary::End => {
                self.end = frame.max(current).max(self.start).min(last);
                self.end
            }
        }
    }
}
pub(super) fn composite(
    image: RgbaImage,
    marks: &[TimedMark],
    frame: u32,
) -> Result<RgbaImage, String> {
    let mut result = image;
    for timed in marks
        .iter()
        .filter(|timed| timed.range[0] <= frame && frame <= timed.range[1])
    {
        if timed.mosaic {
            if timed.mark.points.len() < 2 {
                continue;
            }
            let rect = super::super::rect(timed.mark.points[0], *timed.mark.points.last().unwrap());
            let block = (timed.mark.width * 4).clamp(8, 64) as u32;
            let left = rect.left.clamp(0, result.width() as i32) as u32;
            let right = rect.right.clamp(0, result.width() as i32) as u32;
            let top = rect.top.clamp(0, result.height() as i32) as u32;
            let bottom = rect.bottom.clamp(0, result.height() as i32) as u32;
            for y in (top..bottom).step_by(block as usize) {
                for x in (left..right).step_by(block as usize) {
                    let mut sum = [0u64; 3];
                    let mut count = 0;
                    for yy in y..(y + block).min(bottom) {
                        for xx in x..(x + block).min(right) {
                            let pixel = result[(xx, yy)];
                            for c in 0..3 {
                                sum[c] += pixel[c] as u64;
                            }
                            count += 1;
                        }
                    }
                    let pixel = image::Rgba([
                        (sum[0] / count) as u8,
                        (sum[1] / count) as u8,
                        (sum[2] / count) as u8,
                        255,
                    ]);
                    for yy in y..(y + block).min(bottom) {
                        for xx in x..(x + block).min(right) {
                            result.put_pixel(xx, yy, pixel);
                        }
                    }
                }
            }
        } else {
            let mut view = super::super::empty_view(result);
            view.marks.push(timed.mark.clone());
            result = unsafe { super::super::render_image(&view, false)? };
        }
    }
    Ok(result)
}
pub(super) fn bounds(mark: &Mark) -> [i32; 4] {
    let left = mark.points.iter().map(|point| point[0]).min().unwrap_or(0);
    let top = mark.points.iter().map(|point| point[1]).min().unwrap_or(0);
    if mark.tool == Tool::Text {
        return [
            left,
            top,
            left + (mark.text.chars().count() as i32 * (18 + mark.width * 2)).max(40),
            top + (18 + mark.width * 2) * mark.text.lines().count().max(1) as i32,
        ];
    }
    [
        left,
        top,
        mark.points
            .iter()
            .map(|point| point[0])
            .max()
            .unwrap_or(left),
        mark.points
            .iter()
            .map(|point| point[1])
            .max()
            .unwrap_or(top),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pointers_keep_current_inclusive() {
        let mut range = Range::full(100);
        let current = 40;
        assert_eq!(range.drag(Boundary::Start, 90, current, 99), 40);
        assert_eq!(range.drag(Boundary::End, 0, current, 99), 40);
        assert_eq!(range, Range { start: 40, end: 40 });
        assert_eq!(current, 40);
        assert_eq!(range.drag(Boundary::Start, 10, current, 99), 10);
        assert_eq!(range.drag(Boundary::End, 80, current, 99), 80);
    }
    #[test]
    fn a_single_frame_annotation_does_not_affect_neighbours() {
        let mark = TimedMark {
            mark: Mark {
                tool: Tool::Rect,
                points: vec![[2, 2], [15, 15]],
                text: String::new(),
                color: 0xff,
                width: 3,
            },
            range: [4, 4],
            mosaic: false,
        };
        let image = RgbaImage::from_pixel(20, 20, image::Rgba([255, 255, 255, 255]));
        assert_eq!(
            composite(image.clone(), std::slice::from_ref(&mark), 3).unwrap(),
            image
        );
        assert_ne!(
            composite(image.clone(), std::slice::from_ref(&mark), 4).unwrap(),
            image
        );
        assert_eq!(composite(image.clone(), &[mark], 5).unwrap(), image);
    }
    #[test]
    fn fixed_mosaic_never_changes_pixels_outside_its_rectangle() {
        let image = RgbaImage::from_fn(20, 20, |x, y| {
            image::Rgba([x as u8 * 10, y as u8 * 10, 0, 255])
        });
        let mark = TimedMark {
            mark: Mark {
                tool: Tool::Rect,
                points: vec![[4, 5], [12, 14]],
                text: String::new(),
                color: 0,
                width: 3,
            },
            range: [0, 5],
            mosaic: true,
        };
        let result = composite(image.clone(), &[mark], 3).unwrap();
        assert_ne!(result, image);
        for y in 0..20 {
            for x in 0..20 {
                if !(4..12).contains(&x) || !(5..14).contains(&y) {
                    assert_eq!(result[(x, y)], image[(x, y)]);
                }
            }
        }
    }
}
