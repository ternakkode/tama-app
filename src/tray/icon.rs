pub struct Icon {
    pub rgba: Vec<u8>,
    pub pixels: u32,
}

type Area = [f32; 4];

const MARK: [Area; 2] = [[7.0, 8.0, 25.0, 12.5], [13.75, 12.5, 18.25, 25.0]];

#[cfg(not(target_os = "macos"))]
pub fn icon() -> Icon {
    const PIXELS: u32 = 64;
    const TILE: [u8; 3] = [0x23, 0x23, 0x23];
    const INK: [u8; 3] = [0xed, 0xed, 0xed];
    draw(PIXELS, [0.0, 0.0, 32.0, 32.0], |x, y, scale| {
        let ink = coverage(x, y, scale);
        let color = std::array::from_fn(|index| {
            let (tile, mark) = (f32::from(TILE[index]), f32::from(INK[index]));
            (tile + (mark - tile) * ink).round() as u8
        });
        (color, tile_coverage(x, y, scale))
    })
}

#[cfg(target_os = "macos")]
pub fn icon() -> Icon {
    const PIXELS: u32 = 36;
    draw(PIXELS, [5.0, 5.5, 27.0, 27.5], |x, y, scale| {
        ([0, 0, 0], coverage(x, y, scale))
    })
}

fn draw(
    pixels: u32,
    [left, top, right, _]: Area,
    color_at: impl Fn(f32, f32, f32) -> ([u8; 3], f32),
) -> Icon {
    let scale = pixels as f32 / (right - left);
    let mut rgba = Vec::new();
    for row in 0..pixels {
        for column in 0..pixels {
            let x = left + column as f32 / scale;
            let y = top + row as f32 / scale;
            let ([red, green, blue], alpha) = color_at(x, y, scale);
            rgba.extend([red, green, blue, (alpha * 255.0).round() as u8]);
        }
    }
    Icon { rgba, pixels }
}

fn coverage(x: f32, y: f32, scale: f32) -> f32 {
    let side = 1.0 / scale;
    let overlap = |from: f32, to: f32, at: f32| (to.min(at + side) - from.max(at)).max(0.0) * scale;
    MARK.iter()
        .map(|[left, top, right, bottom]| overlap(*left, *right, x) * overlap(*top, *bottom, y))
        .sum()
}

#[cfg(not(target_os = "macos"))]
fn tile_coverage(x: f32, y: f32, scale: f32) -> f32 {
    const MIDDLE: f32 = 16.0;
    const CORNER: f32 = 8.0;
    let beyond = |at: f32| ((at + 0.5 / scale - MIDDLE).abs() - (MIDDLE - CORNER)).max(0.0);
    let outside = beyond(x).hypot(beyond(y)) - CORNER;
    (0.5 - outside * scale).clamp(0.0, 1.0)
}
