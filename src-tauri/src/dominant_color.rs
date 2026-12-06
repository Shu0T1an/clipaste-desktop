/// Circular HSV hue-histogram dominant brand color extractor.
/// Faithfully ports Clipaste's `NSImage+DominantColor.swift` algorithm so every
/// source application's card header automatically picks a vibrant, readable brand color.

const MIN_ALPHA: f64 = 0.6;
const MIN_SATURATION: f64 = 0.28;
const MIN_BRIGHTNESS: f64 = 0.30;
const MIN_CHROMA: f64 = 0.18;
const MIN_CHROMATIC_COVERAGE: f64 = 0.06;
const HUE_BIN_COUNT: usize = 36;
const HUE_WINDOW_BINS: f64 = 1.5;
const NEUTRAL_MAX_BRIGHTNESS: f64 = 0.42;

#[derive(Clone, Copy)]
struct Rgb {
    r: f64,
    g: f64,
    b: f64,
}

impl Rgb {
    fn to_hex(self) -> String {
        let clamp = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02X}{:02X}{:02X}", clamp(self.r), clamp(self.g), clamp(self.b))
    }

    fn clamping_brightness(self, maximum: f64) -> Self {
        let brightness = self.r.max(self.g).max(self.b);
        if brightness <= maximum || brightness == 0.0 {
            return self;
        }
        let scale = maximum / brightness;
        Self {
            r: self.r * scale,
            g: self.g * scale,
            b: self.b * scale,
        }
    }

    /// Ensure white text on the header stays readable (avoid overly pale pastel yellow/white).
    fn ensure_white_text_contrast(self) -> Self {
        // Perceived luminance (WCAG relative-ish)
        let luma = 0.299 * self.r + 0.587 * self.g + 0.114 * self.b;
        if luma <= 0.78 {
            return self;
        }
        let scale = 0.76 / luma;
        Self {
            r: (self.r * scale).clamp(0.0, 1.0),
            g: (self.g * scale).clamp(0.0, 1.0),
            b: (self.b * scale).clamp(0.0, 1.0),
        }
    }

    fn to_hsv(self) -> (f64, f64, f64) {
        let max_v = self.r.max(self.g).max(self.b);
        let min_v = self.r.min(self.g).min(self.b);
        let delta = max_v - min_v;

        let hue_sector = if delta == 0.0 {
            0.0
        } else if (max_v - self.r).abs() < f64::EPSILON {
            ((self.g - self.b) / delta) % 6.0
        } else if (max_v - self.g).abs() < f64::EPSILON {
            ((self.b - self.r) / delta) + 2.0
        } else {
            ((self.r - self.g) / delta) + 4.0
        };

        let mut hue = (hue_sector / 6.0) % 1.0;
        if hue < 0.0 {
            hue += 1.0;
        }
        let sat = if max_v == 0.0 { 0.0 } else { delta / max_v };
        (hue, sat, max_v)
    }
}

struct ChromaticPixel {
    color: Rgb,
    hue: f64,
    weight: f64,
}

#[derive(Default)]
struct ColorAccumulator {
    total_weight: f64,
    r: f64,
    g: f64,
    b: f64,
}

impl ColorAccumulator {
    fn add(&mut self, color: Rgb, weight: f64) {
        self.total_weight += weight;
        self.r += color.r * weight;
        self.g += color.g * weight;
        self.b += color.b * weight;
    }

    fn average(&self) -> Option<Rgb> {
        if self.total_weight <= 0.0 {
            return None;
        }
        Some(Rgb {
            r: self.r / self.total_weight,
            g: self.g / self.total_weight,
            b: self.b / self.total_weight,
        })
    }
}

/// Extract dominant brand color hex from straight (non-premultiplied) RGBA8 pixel buffer.
pub fn extract_dominant_color_hex(rgba: &[u8]) -> Option<String> {
    let mut histogram = [0.0f64; HUE_BIN_COUNT];
    let mut chromatic_pixels = Vec::new();
    let mut neutral = ColorAccumulator::default();
    let mut opaque_count = 0usize;

    for px in rgba.chunks_exact(4) {
        let alpha = px[3] as f64 / 255.0;
        if alpha < MIN_ALPHA {
            continue;
        }

        let color = Rgb {
            r: px[0] as f64 / 255.0,
            g: px[1] as f64 / 255.0,
            b: px[2] as f64 / 255.0,
        };
        let (hue, sat, val) = color.to_hsv();
        let chroma = sat * val;
        opaque_count += 1;

        if sat < MIN_SATURATION || val < MIN_BRIGHTNESS || chroma < MIN_CHROMA {
            neutral.add(color, 1.0);
            continue;
        }

        let bin = ((hue * HUE_BIN_COUNT as f64) as usize) % HUE_BIN_COUNT;
        histogram[bin] += chroma;
        chromatic_pixels.push(ChromaticPixel {
            color,
            hue,
            weight: chroma,
        });
    }

    if opaque_count == 0 {
        return None;
    }

    let coverage = chromatic_pixels.len() as f64 / opaque_count as f64;
    if coverage >= MIN_CHROMATIC_COVERAGE {
        if let Some(brand) = peak_hue_color(&histogram, &chromatic_pixels) {
            return Some(brand.ensure_white_text_contrast().to_hex());
        }
    }

    neutral
        .average()
        .map(|c| c.clamping_brightness(NEUTRAL_MAX_BRIGHTNESS).to_hex())
}

fn peak_hue_color(histogram: &[f64; HUE_BIN_COUNT], pixels: &[ChromaticPixel]) -> Option<Rgb> {
    let mut smoothed = [0.0f64; HUE_BIN_COUNT];
    for i in 0..HUE_BIN_COUNT {
        let prev = (i + HUE_BIN_COUNT - 1) % HUE_BIN_COUNT;
        let next = (i + 1) % HUE_BIN_COUNT;
        smoothed[i] = histogram[prev] * 0.5 + histogram[i] + histogram[next] * 0.5;
    }

    let (peak_idx, &peak_val) = smoothed
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))?;

    if peak_val <= 0.0 {
        return None;
    }

    let peak_hue = (peak_idx as f64 + 0.5) / HUE_BIN_COUNT as f64;
    let window = HUE_WINDOW_BINS / HUE_BIN_COUNT as f64;
    let mut acc = ColorAccumulator::default();

    for px in pixels {
        let dist = (px.hue - peak_hue).abs();
        if dist.min(1.0 - dist) <= window {
            acc.add(px.color, px.weight);
        }
    }

    acc.average()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_vivid_blue() {
        let mut rgba = Vec::new();
        for _ in 0..100 {
            rgba.extend_from_slice(&[77, 128, 232, 255]);
        }
        assert_eq!(extract_dominant_color_hex(&rgba).as_deref(), Some("#4D80E8"));
    }

    #[test]
    fn clamps_white_icon_to_readable_neutral() {
        let mut rgba = Vec::new();
        for _ in 0..100 {
            rgba.extend_from_slice(&[240, 240, 240, 255]);
        }
        let hex = extract_dominant_color_hex(&rgba).unwrap();
        assert_eq!(hex, "#6B6B6B");
    }
}
