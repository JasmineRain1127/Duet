use std::f32::consts::FRAC_PI_2;

use duet_core::ToolKind;

pub const TRAY_ICON_SIZE: u32 = 36;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraySeverity {
    Healthy,
    Warning,
    Critical,
}

fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len_sq = vx * vx + vy * vy;
    if len_sq <= f32::EPSILON {
        return (wx * wx + wy * wy).sqrt();
    }
    let t = ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0);
    let dx = px - (ax + t * vx);
    let dy = py - (ay + t * vy);
    (dx * dx + dy * dy).sqrt()
}

fn inside_codex_mark(px: f32, py: f32) -> bool {
    let cx = 17.5_f32;
    let cy = 18.5_f32;
    let dx = px - cx;
    let dy = py - cy;
    let r = (dx * dx + dy * dy).sqrt();
    let theta = dy.atan2(dx);
    let phase = 6.0 * (theta - FRAC_PI_2);
    let r_rosette = 12.0 + 1.45 * phase.cos();
    let dr_dtheta = -1.45 * 6.0 * phase.sin();
    let grad = (1.0 + (dr_dtheta / r.max(2.0)).powi(2)).sqrt();
    let ring_dist = (r - r_rosette).abs() / grad;
    if ring_dist <= 1.35 {
        return true;
    }

    let stroke = 1.25_f32;
    let d1 = dist_to_segment(px, py, 11.4, 14.3, 16.0, 18.5);
    let d2 = dist_to_segment(px, py, 16.0, 18.5, 11.4, 22.7);
    let d3 = dist_to_segment(px, py, 17.8, 22.7, 23.2, 22.7);
    d1 <= stroke || d2 <= stroke || d3 <= stroke
}

fn inside_gemini_star(px: f32, py: f32) -> bool {
    let dx = (px - 17.5).abs() / 14.2;
    let dy = (py - 18.5).abs() / 14.2;
    let exp = 0.56_f32;
    dx.powf(exp) + dy.powf(exp) <= 1.0
}

fn dot_color(severity: TraySeverity) -> Option<(u8, u8, u8)> {
    match severity {
        TraySeverity::Healthy => None,
        TraySeverity::Warning => Some((245, 158, 11)),  // #F59E0B Amber
        TraySeverity::Critical => Some((239, 68, 68)),  // #EF4444 Red
    }
}

/// Renders a 36x36 Retina 2x RGBA menu bar icon for the active AI tool and severity.
/// Returns `(rgba_bytes, width, height, is_template)`.
pub fn render_tray_icon(
    tool: ToolKind,
    severity: TraySeverity,
    is_dark_menubar: bool,
) -> (Vec<u8>, u32, u32, bool) {
    let size = TRAY_ICON_SIZE as usize;
    let mut rgba = vec![0u8; size * size * 4];
    let is_template = severity == TraySeverity::Healthy;
    let ink: (f32, f32, f32) = if is_template {
        (0.0, 0.0, 0.0)
    } else if is_dark_menubar {
        (245.0, 247.0, 252.0)
    } else {
        (20.0, 24.0, 33.0)
    };
    let corner_dot = dot_color(severity);
    let dot_cx = 29.5_f32;
    let dot_cy = 6.5_f32;
    let dot_r = 4.8_f32;
    let halo_r = 6.8_f32;

    const SUB: usize = 4;
    let inv_sub = 1.0 / (SUB as f32);
    let inv_samples = 1.0 / ((SUB * SUB) as f32);

    for y in 0..size {
        for x in 0..size {
            let mut r_acc = 0.0_f32;
            let mut g_acc = 0.0_f32;
            let mut b_acc = 0.0_f32;
            let mut a_acc = 0.0_f32;

            for sy in 0..SUB {
                let py = (y as f32) + ((sy as f32) + 0.5) * inv_sub;
                for sx in 0..SUB {
                    let px = (x as f32) + ((sx as f32) + 0.5) * inv_sub;

                    if let Some((dr, dg, db)) = corner_dot {
                        let ddx = px - dot_cx;
                        let ddy = py - dot_cy;
                        let dist = (ddx * ddx + ddy * ddy).sqrt();
                        if dist <= dot_r {
                            r_acc += dr as f32;
                            g_acc += dg as f32;
                            b_acc += db as f32;
                            a_acc += 1.0;
                            continue;
                        }
                        if dist <= halo_r {
                            continue;
                        }
                    }

                    let hit = match tool {
                        ToolKind::Codex => inside_codex_mark(px, py),
                        ToolKind::Antigravity => inside_gemini_star(px, py),
                    };
                    if hit {
                        r_acc += ink.0;
                        g_acc += ink.1;
                        b_acc += ink.2;
                        a_acc += 1.0;
                    }
                }
            }

            let alpha = (a_acc * inv_samples).clamp(0.0, 1.0);
            let idx = (y * size + x) * 4;
            if a_acc > 0.0 {
                rgba[idx] = (r_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = (g_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = (b_acc / a_acc).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    (rgba, TRAY_ICON_SIZE, TRAY_ICON_SIZE, is_template)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_template_icons_without_colored_dot_when_healthy() {
        for tool in [ToolKind::Codex, ToolKind::Antigravity] {
            let (rgba, w, h, is_template) = render_tray_icon(tool, TraySeverity::Healthy, false);
            assert_eq!((w, h), (36, 36));
            assert!(is_template);
            assert_eq!(rgba.len(), 36 * 36 * 4);
            let opaque_pixels = rgba.chunks_exact(4).filter(|p| p[3] > 200).count();
            assert!(opaque_pixels > 80, "expected visible icon pixels for {tool:?}");
            // Top-right dot area should remain transparent in healthy template mode
            let dot_idx = (6 * 36 + 29) * 4;
            assert_eq!(rgba[dot_idx + 3], 0);
        }
    }

    #[test]
    fn renders_amber_and_red_dots_when_warning_or_critical() {
        let (warn_rgba, _, _, warn_tpl) =
            render_tray_icon(ToolKind::Codex, TraySeverity::Warning, true);
        assert!(!warn_tpl);
        let dot_idx = (6 * 36 + 29) * 4;
        assert_eq!(warn_rgba[dot_idx], 245);
        assert_eq!(warn_rgba[dot_idx + 1], 158);
        assert_eq!(warn_rgba[dot_idx + 2], 11);
        assert_eq!(warn_rgba[dot_idx + 3], 255);

        let (crit_rgba, _, _, crit_tpl) =
            render_tray_icon(ToolKind::Antigravity, TraySeverity::Critical, false);
        assert!(!crit_tpl);
        assert_eq!(crit_rgba[dot_idx], 239);
        assert_eq!(crit_rgba[dot_idx + 1], 68);
        assert_eq!(crit_rgba[dot_idx + 2], 68);
        assert_eq!(crit_rgba[dot_idx + 3], 255);
    }
}
