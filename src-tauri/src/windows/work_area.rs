// Pure geometry shared by the live and remembered window paths.
pub(crate) fn fit_size(
    (width, height): (f64, f64),
    (room_width, room_height): (f64, f64),
    (min_width, min_height): (f64, f64),
) -> (f64, f64) {
    let room_width = room_width.max(1.0);
    let room_height = room_height.max(1.0);
    let scale = (room_width / width).min(room_height / height).min(1.0);
    // Keep controls usable, but never let their preferred minimum exceed the
    // desktop. The video itself remains letterboxed by the WebView.
    (
        (width * scale).clamp(min_width.min(room_width), room_width),
        (height * scale).clamp(min_height.min(room_height), room_height),
    )
}

pub(crate) fn clamp_axis(position: f64, start: f64, span: f64, extent: f64) -> f64 {
    position.clamp(start, start + (span - extent).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::{clamp_axis, fit_size};

    #[test]
    fn reported_1024_by_768_windows_screen_keeps_controls_inside_work_area() {
        let size = fit_size((1360.0, 765.0), (1008.0, 712.0), (880.0, 520.0));
        assert_eq!(size.0, 1008.0);
        assert!(size.1 <= 712.0);
        assert_eq!(clamp_axis(41.0, 0.0, 1024.0, size.0 + 16.0), 0.0);
    }

    #[test]
    fn physical_pixels_at_150_percent_are_not_used_as_logical_pixels() {
        let available = (1920.0 / 1.5, 1020.0 / 1.5);
        let size = fit_size((1600.0, 900.0), available, (880.0, 520.0));
        assert!(size.0 <= available.0 && size.1 <= available.1);
        assert!((size.0 / size.1 - 16.0 / 9.0).abs() < 1e-9);
    }

    #[test]
    fn vertical_media_keeps_room_for_controls_without_exceeding_the_display() {
        assert_eq!(
            fit_size((520.0, 920.0), (640.0, 400.0), (880.0, 520.0)),
            (640.0, 400.0)
        );
        assert_eq!(
            fit_size((520.0, 920.0), (1600.0, 1000.0), (880.0, 520.0)),
            (880.0, 920.0)
        );
    }

    #[test]
    fn keeps_a_valid_position_and_rehomes_out_of_bounds_saved_positions() {
        assert_eq!(clamp_axis(-1700.0, -1920.0, 1920.0, 1000.0), -1700.0);
        assert_eq!(clamp_axis(-200.0, -1920.0, 1920.0, 1000.0), -1000.0);
        assert_eq!(clamp_axis(1400.0, 0.0, 1024.0, 1008.0), 16.0);
        assert_eq!(clamp_axis(80.0, 0.0, 768.0, 900.0), 0.0);
        assert_eq!(clamp_axis(0.0, 32.0, 696.0, 640.0), 32.0);
    }
}
