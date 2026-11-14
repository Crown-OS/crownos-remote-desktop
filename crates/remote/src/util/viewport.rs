//! The guest's window size and scale in the protocol's units.

const SCALE_UNIT: f32 = 120.0;

pub(crate) fn parse_size(text: &str) -> Result<(u16, u16), String> {
    let (width, height) = text
        .split_once('x')
        .ok_or_else(|| format!("{text} is not WIDTHxHEIGHT"))?;
    let parse = |part: &str| {
        part.trim()
            .parse::<u16>()
            .map_err(|error| format!("{part}: {error}"))
    };
    Ok((parse(width)?, parse(height)?))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the scale is clamped to the protocol's range first"
)]
pub(crate) fn scale_120(scale: f32) -> u16 {
    (scale * SCALE_UNIT).round().clamp(60.0, 480.0) as u16
}

/// A logical extent in pixels at `scale_120`, as the host sizes its output.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to u16 first"
)]
pub(crate) fn to_pixels(logical: u16, scale_120: u16) -> u16 {
    (f32::from(logical) * f32::from(scale_120) / SCALE_UNIT)
        .round()
        .clamp(1.0, f32::from(u16::MAX)) as u16
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_width_by_height() {
        assert_eq!(parse_size("2560x1440"), Ok((2560, 1440)));
        assert!(parse_size("2560").is_err());
        assert!(parse_size("ax1").is_err());
    }

    #[test]
    fn logical_sizes_scale_to_pixels() {
        assert_eq!(to_pixels(1024, 150), 1280);
        assert_eq!(to_pixels(800, 120), 800);
    }

    #[test]
    fn scale_is_in_120ths_within_the_protocol_range() {
        assert_eq!(scale_120(1.0), 120);
        assert_eq!(scale_120(1.5), 180);
        assert_eq!(scale_120(9.0), 480);
    }
}
