//! Pure-Rust animated casino slot machine GIF renderer (`420x250`, single-play staggered spin).
//! Uses `image` (`GifEncoder`) + preloaded `ab_glyph` fonts (`WelcomeFonts`) with crisp
//! procedural vector sprites so animations render cleanly on any OS without external tools.

use std::sync::Arc;

use ab_glyph::{point, Font, FontVec, GlyphId, PxScale, ScaleFont};
use image::codecs::gif::GifEncoder;
use image::{Delay, Frame, Rgba, RgbaImage};
use rand::Rng;

use crate::utils::welcome_image::WelcomeFonts;

const W: u32 = 420;
const H: u32 = 250;

const SYMBOL_SIZE: u32 = 88;
const REEL_X: [i32; 3] = [40, 158, 276];
const REEL_W: i32 = 104;
const REEL_Y: i32 = 60;
const REEL_H: i32 = 122;
const REEL_STEP_Y: f32 = 90.0;

/// Public parameters for rendering one slot spin GIF.
pub struct SlotsGifParams {
    pub indices: [usize; 3],
    pub multiplier_tenths: i64,
    pub bet_display: String,
    pub banner_text: String,
}

/// Generate an animated single-play `slots.gif` off the async runtime.
pub async fn render_slots_gif(
    fonts: Arc<WelcomeFonts>,
    params: SlotsGifParams,
) -> anyhow::Result<Vec<u8>> {
    tokio::task::spawn_blocking(move || render_slots_gif_sync(&fonts, &params)).await?
}

fn render_slots_gif_sync(
    fonts: &WelcomeFonts,
    params: &SlotsGifParams,
) -> anyhow::Result<Vec<u8>> {
    let sprites = build_symbol_sprites(&fonts.title);
    let base_cabinet = build_base_cabinet(&fonts.body_bold);

    // Build randomized scrolling symbol strips ending at each target reel symbol.
    let mut rng = rand::thread_rng();
    let strip_lens: [usize; 3] = [6, 9, 12];
    let mut strips: [Vec<usize>; 3] = [Vec::new(), Vec::new(), Vec::new()];

    for r in 0..3 {
        let len = strip_lens[r];
        let mut s = Vec::with_capacity(len);
        for step in 0..len - 1 {
            let mut sym = rng.gen_range(0..6_usize);
            if let Some(&prev) = s.last() {
                if sym == prev {
                    sym = (sym + 1) % 6;
                }
            }
            // Also avoid matching final target right before landing so the reveal pops
            if step == len - 2 && sym == params.indices[r] {
                sym = (sym + 2) % 6;
            }
            s.push(sym);
        }
        s.push(params.indices[r]);
        strips[r] = s;
    }

    // Reel lock frames (staggered left-to-right stop for suspense)
    let lock_frames: [usize; 3] = [7, 13, 19];
    let total_frames: usize = 23;
    let is_win = params.multiplier_tenths > 0;
    let is_jackpot = params.multiplier_tenths >= 35;
    let near_win_tease = params.indices[0] == params.indices[1];

    // Determine which reels contribute to a win for post-spin highlighting
    let [i0, i1, i2] = params.indices;
    let winning_reel: [bool; 3] = if i0 == i1 && i1 == i2 {
        [true, true, true]
    } else if i0 == i1 {
        [true, true, false]
    } else if i1 == i2 {
        [false, true, true]
    } else if i0 == i2 {
        [true, false, true]
    } else {
        [false, false, false]
    };

    let mut frames = Vec::with_capacity(total_frames);

    for f in 0..total_frames {
        let mut canvas = base_cabinet.clone();
        let revealed = f >= 20;

        // Draw perimeter marquee LED bulbs
        draw_marquee_leds(&mut canvas, f, revealed, is_win, is_jackpot);

        // Compute reel vertical scroll positions & draw each reel drum
        for r in 0..3 {
            let strip = &strips[r];
            let target_pos = (strip.len() - 1) as f32;
            let lock_f = lock_frames[r];

            let pos = if f < lock_f {
                let t = (f as f32) / (lock_f as f32);
                // Smooth cubic ease-out so reel decelerates visibly before stopping
                let eased = 1.0 - (1.0 - t).powi(3);
                target_pos * eased
            } else if f == lock_f {
                // Brief downward overshoot bounce
                target_pos + 0.09
            } else {
                target_pos
            };

            draw_reel_strip(&mut canvas, &sprites, r, strip, pos);

            // Draw reel window highlight frame
            let rx = REEL_X[r];
            let border_color = if revealed {
                if is_win && winning_reel[r] {
                    if is_jackpot && f % 2 == 0 {
                        [255, 224, 92, 255]
                    } else if is_jackpot {
                        [255, 175, 45, 255]
                    } else {
                        [87, 242, 135, 255]
                    }
                } else if !is_win {
                    [200, 68, 72, 255]
                } else {
                    [75, 82, 115, 255]
                }
            } else if f > lock_f {
                // Locked early while waiting for remaining reel(s)
                if r == 2 && near_win_tease {
                    [255, 200, 70, 255]
                } else {
                    [110, 185, 255, 255]
                }
            } else if r == 2 && f > lock_frames[1] && near_win_tease {
                // Suspense amber pulse on 3rd reel when reels 1 & 2 match!
                if f % 2 == 0 {
                    [255, 205, 65, 255]
                } else {
                    [255, 130, 40, 255]
                }
            } else {
                [88, 101, 242, 255]
            };

            stroke_rounded_rect(&mut canvas, rx, REEL_Y, REEL_W, REEL_H, 12, 3, border_color);
        }

        // Draw bottom status banner
        draw_bottom_banner(
            &mut canvas,
            &fonts.body_bold,
            f,
            revealed,
            near_win_tease && f > lock_frames[1] && f < 20,
            is_win,
            is_jackpot,
            &params.bet_display,
            &params.banner_text,
        );

        let delay_ms: u32 = if f <= 18 {
            75
        } else if f == 19 {
            95
        } else if f == 20 || f == 21 {
            180
        } else {
            550
        };

        frames.push(Frame::from_parts(
            canvas,
            0,
            0,
            Delay::from_numer_denom_ms(delay_ms, 1),
        ));
    }

    let mut gif_bytes = Vec::with_capacity(96 * 1024);
    {
        // Speed 10 gives clean NeuQuant quantization & fast encode; leave repeat=None so GIF plays once and stops cleanly on the result frame.
        let mut encoder = GifEncoder::new_with_speed(&mut gif_bytes, 10);
        encoder.encode_frames(frames)?;
    }
    Ok(gif_bytes)
}

// ── Static Cabinet & Banner Rendering ────────────────────────────────────────

fn build_base_cabinet(bold_font: &FontVec) -> RgbaImage {
    let mut img = RgbaImage::new(W, H);

    // Background radial-like vertical dark casino gradient
    for y in 0..H {
        let t = y as f32 / H as f32;
        let r = (14.0 + 14.0 * t) as u8;
        let g = (12.0 + 10.0 * t) as u8;
        let b = (28.0 + 20.0 * t) as u8;
        for x in 0..W {
            img.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }

    // Outer metallic cabinet shell
    fill_rounded_rect(&mut img, 14, 10, 392, 230, 18, [27, 23, 52, 255]);
    stroke_rounded_rect(&mut img, 14, 10, 392, 230, 18, 3, [212, 175, 55, 255]);
    stroke_rounded_rect(&mut img, 18, 14, 384, 222, 15, 1, [90, 78, 140, 255]);

    // Top marquee title pill
    fill_rounded_rect(&mut img, 102, 20, 216, 28, 10, [45, 36, 92, 255]);
    stroke_rounded_rect(&mut img, 102, 20, 216, 28, 10, 2, [212, 175, 55, 255]);
    draw_text_centered(
        &mut img,
        bold_font,
        14.5,
        "MIA CASINO SLOTS",
        210.0,
        39.0,
        [255, 232, 145, 255],
    );

    // Reel housings (bright pearl-silver drum backdrop for strong symbol contrast)
    for &rx in &REEL_X {
        fill_rounded_rect(&mut img, rx, REEL_Y, REEL_W, REEL_H, 12, [242, 245, 252, 255]);

        // Subtle cylindrical depth shading at top and bottom of each reel
        for dy in 0..REEL_H {
            let py = REEL_Y + dy;
            let norm = (dy as f32 / REEL_H as f32) * 2.0 - 1.0; // -1..+1
            let edge = (norm * norm).powf(1.5);
            let shade = (edge * 0.28).clamp(0.0, 0.30);
            for dx in 3..(REEL_W - 3) {
                let px = rx + dx;
                let p = img.get_pixel_mut(px as u32, py as u32);
                blend_pixel(p, [25, 30, 60, 255], shade);
            }
        }
    }

    // Center payline pointers on outer left & right of reel cluster
    fill_triangle(&mut img, (26.0, 114.0), (36.0, 121.0), (26.0, 128.0), [255, 205, 65, 255]);
    fill_triangle(&mut img, (394.0, 114.0), (384.0, 121.0), (394.0, 128.0), [255, 205, 65, 255]);

    img
}

fn draw_marquee_leds(
    canvas: &mut RgbaImage,
    frame: usize,
    revealed: bool,
    is_win: bool,
    is_jackpot: bool,
) {
    let bulb_count = 10;
    for i in 0..bulb_count {
        let cx = 38.0 + (i as f32) * 38.2;
        let phase = (i + frame) % 2 == 0;
        let color = if revealed {
            if is_jackpot {
                if phase {
                    [255, 230, 80, 255]
                } else {
                    [80, 240, 255, 255]
                }
            } else if is_win {
                if phase {
                    [87, 242, 135, 255]
                } else {
                    [255, 215, 70, 255]
                }
            } else if phase {
                [210, 65, 75, 255]
            } else {
                [90, 45, 60, 255]
            }
        } else if phase {
            [255, 215, 75, 255]
        } else {
            [115, 95, 170, 255]
        };

        draw_circle(canvas, cx, 34.0, 3.8, color);
        draw_circle(canvas, cx, 236.0, 3.2, color);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_bottom_banner(
    canvas: &mut RgbaImage,
    bold_font: &FontVec,
    frame: usize,
    revealed: bool,
    near_win_pulse: bool,
    is_win: bool,
    is_jackpot: bool,
    bet_display: &str,
    banner_text: &str,
) {
    let text = if revealed {
        banner_text.to_string()
    } else if near_win_pulse {
        "HAMPIR MENANG...!".to_string()
    } else {
        format!("MEMUTAR - {bet_display}")
    };

    let (bg, border, fg): ([u8; 4], [u8; 4], [u8; 4]) = if revealed {
        if is_jackpot {
            ([56, 42, 14, 255], [255, 215, 65, 255], [255, 238, 135, 255])
        } else if is_win {
            ([18, 56, 36, 255], [87, 242, 135, 255], [180, 255, 205, 255])
        } else {
            ([58, 22, 28, 255], [237, 66, 69, 255], [255, 195, 195, 255])
        }
    } else if near_win_pulse {
        let pulse = if frame % 2 == 0 {
            [255, 210, 65, 255]
        } else {
            [255, 145, 50, 255]
        };
        ([52, 36, 16, 255], pulse, [255, 235, 150, 255])
    } else {
        ([24, 22, 46, 255], [88, 101, 242, 255], [225, 230, 255, 255])
    };

    let font_size = if text.len() > 30 {
        11.5
    } else if text.len() > 24 {
        13.5
    } else {
        15.5
    };

    fill_rounded_rect(canvas, 40, 190, 340, 36, 10, bg);
    stroke_rounded_rect(canvas, 40, 190, 340, 36, 10, 2, border);
    draw_text_centered(canvas, bold_font, font_size, &text, 210.0, 213.5, fg);
}

fn draw_reel_strip(
    canvas: &mut RgbaImage,
    sprites: &[RgbaImage; 6],
    reel_idx: usize,
    strip: &[usize],
    pos: f32,
) {
    let rx = REEL_X[reel_idx];
    let center_x = rx + (REEL_W - SYMBOL_SIZE as i32) / 2;
    let center_y = REEL_Y + (REEL_H - SYMBOL_SIZE as i32) / 2;

    let clip_x0 = rx + 3;
    let clip_x1 = rx + REEL_W - 3;
    let clip_y0 = REEL_Y + 3;
    let clip_y1 = REEL_Y + REEL_H - 3;

    let base_idx = pos.floor() as isize;
    for offset in -1..=2_isize {
        let slot_i = base_idx + offset;
        let sym_idx = strip[slot_i.rem_euclid(strip.len() as isize) as usize];
        let sprite = &sprites[sym_idx];

        let dy = ((pos - slot_i as f32) * REEL_STEP_Y).round() as i32;
        let top_y = center_y + dy;

        blit_clipped(
            canvas,
            sprite,
            center_x,
            top_y,
            clip_x0,
            clip_y0,
            clip_x1,
            clip_y1,
        );
    }
}

// ── Vector / Procedural Symbol Sprites (88x88) ───────────────────────────────

fn build_symbol_sprites(title_font: &FontVec) -> [RgbaImage; 6] {
    [
        draw_cherry_sprite(),
        draw_lemon_sprite(),
        draw_grape_sprite(),
        draw_bell_sprite(),
        draw_seven_sprite(title_font),
        draw_diamond_sprite(),
    ]
}

fn draw_cherry_sprite() -> RgbaImage {
    let mut img = RgbaImage::new(SYMBOL_SIZE, SYMBOL_SIZE);
    // Stems
    draw_line_thick(&mut img, 45.0, 15.0, 29.0, 48.0, 2.6, [62, 138, 52, 255]);
    draw_line_thick(&mut img, 45.0, 15.0, 58.0, 50.0, 2.6, [62, 138, 52, 255]);
    // Leaf
    draw_tilted_ellipse(&mut img, 56.0, 20.0, 11.0, 5.5, -0.45, [76, 175, 80, 255]);
    draw_tilted_ellipse(&mut img, 56.0, 19.0, 7.0, 2.5, -0.45, [129, 212, 110, 255]);

    // Left cherry
    draw_circle(&mut img, 28.0, 59.0, 15.5, [165, 16, 40, 255]);
    draw_circle(&mut img, 27.0, 57.5, 13.5, [222, 32, 62, 255]);
    draw_circle(&mut img, 22.0, 52.0, 4.2, [255, 185, 195, 235]);

    // Right cherry
    draw_circle(&mut img, 59.0, 61.0, 15.5, [165, 16, 40, 255]);
    draw_circle(&mut img, 58.0, 59.5, 13.5, [232, 40, 70, 255]);
    draw_circle(&mut img, 53.0, 54.0, 4.2, [255, 185, 195, 235]);
    img
}

fn draw_lemon_sprite() -> RgbaImage {
    let mut img = RgbaImage::new(SYMBOL_SIZE, SYMBOL_SIZE);
    // Tips & main body
    draw_tilted_ellipse(&mut img, 44.0, 47.0, 29.0, 18.0, -0.35, [214, 158, 0, 255]);
    draw_tilted_ellipse(&mut img, 44.0, 45.0, 26.5, 16.5, -0.35, [255, 214, 10, 255]);
    // End nubs
    draw_circle(&mut img, 19.0, 55.0, 5.0, [245, 200, 10, 255]);
    draw_circle(&mut img, 68.0, 36.0, 5.0, [245, 200, 10, 255]);
    // Glossy highlight
    draw_tilted_ellipse(&mut img, 39.0, 38.0, 13.0, 4.5, -0.35, [255, 248, 175, 230]);
    // Leaf
    draw_tilted_ellipse(&mut img, 58.0, 24.0, 10.5, 5.0, 0.35, [67, 160, 71, 255]);
    img
}

fn draw_grape_sprite() -> RgbaImage {
    let mut img = RgbaImage::new(SYMBOL_SIZE, SYMBOL_SIZE);
    // Stem & leaf
    draw_line_thick(&mut img, 44.0, 12.0, 44.0, 28.0, 3.0, [109, 76, 65, 255]);
    draw_tilted_ellipse(&mut img, 55.0, 20.0, 10.0, 5.2, -0.4, [76, 175, 80, 255]);

    // Grape cluster (row-by-row top to bottom)
    let berries: &[(f32, f32)] = &[
        (31.0, 34.0),
        (44.0, 32.0),
        (57.0, 34.0),
        (26.0, 46.0),
        (38.0, 45.0),
        (50.0, 45.0),
        (62.0, 46.0),
        (33.0, 58.0),
        (44.0, 57.0),
        (55.0, 58.0),
        (44.0, 69.0),
    ];
    for &(bx, by) in berries {
        draw_circle(&mut img, bx, by, 8.8, [92, 24, 145, 255]);
        draw_circle(&mut img, bx - 0.8, by - 0.8, 7.6, [138, 48, 204, 255]);
        draw_circle(&mut img, bx - 2.6, by - 2.8, 2.3, [225, 190, 255, 230]);
    }
    img
}

fn draw_bell_sprite() -> RgbaImage {
    let mut img = RgbaImage::new(SYMBOL_SIZE, SYMBOL_SIZE);
    // Top hollow ring (dist in [2.6, 6.2] around (44, 17))
    for y in 10..=24_u32 {
        let dy = y as f32 + 0.5 - 17.0;
        for x in 36..=52_u32 {
            let dx = x as f32 + 0.5 - 44.0;
            let dist = (dx * dx + dy * dy).sqrt();
            let outer = (6.2 + 0.5 - dist).clamp(0.0, 1.0);
            let inner = (2.6 + 0.5 - dist).clamp(0.0, 1.0);
            let cov = (outer - inner).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_pixel(img.get_pixel_mut(x, y), [212, 152, 12, 255], cov);
            }
        }
    }
    // Clapper under rim
    draw_circle(&mut img, 44.0, 71.0, 7.5, [156, 98, 12, 255]);
    draw_circle(&mut img, 42.5, 69.5, 4.0, [215, 155, 45, 255]);

    // Bell body dome + flared skirt
    for y in 18..68_u32 {
        let yf = y as f32;
        let t = (yf - 18.0) / 50.0; // 0 at top -> 1 at rim
        let half_w = if t < 0.35 {
            20.0 * (1.0 - ((0.35 - t) / 0.35).powi(2)).max(0.0).sqrt()
        } else {
            20.0 + ((t - 0.35) / 0.65).powf(1.5) * 14.0
        };
        for x in 8..80_u32 {
            let dx = x as f32 + 0.5 - 44.0;
            let cov = (half_w + 0.5 - dx.abs()).clamp(0.0, 1.0);
            if cov > 0.0 {
                // Horizontal metallic gold shading
                let shade = (dx / half_w.max(1.0)).clamp(-1.0, 1.0);
                let col = if shade < -0.25 && shade > -0.60 {
                    [255, 242, 165, 255]
                } else if shade > 0.45 {
                    [196, 134, 10, 255]
                } else {
                    [247, 191, 24, 255]
                };
                blend_pixel(img.get_pixel_mut(x, y), col, cov);
            }
        }
    }

    // Flared bottom lip
    fill_rounded_rect(&mut img, 10, 61, 68, 9, 4, [224, 162, 16, 255]);
    fill_rounded_rect(&mut img, 12, 62, 64, 4, 2, [255, 232, 130, 255]);
    img
}

fn draw_seven_sprite(title_font: &FontVec) -> RgbaImage {
    let mut img = RgbaImage::new(SYMBOL_SIZE, SYMBOL_SIZE);
    fill_rounded_rect(&mut img, 10, 10, 68, 68, 15, [178, 22, 42, 255]);
    stroke_rounded_rect(&mut img, 10, 10, 68, 68, 15, 3, [255, 208, 68, 255]);
    draw_text_centered(&mut img, title_font, 62.0, "7", 45.5, 67.0, [40, 6, 12, 220]);
    draw_text_centered(&mut img, title_font, 62.0, "7", 43.5, 65.0, [255, 238, 140, 255]);
    img
}

fn draw_diamond_sprite() -> RgbaImage {
    let mut img = RgbaImage::new(SYMBOL_SIZE, SYMBOL_SIZE);
    let top_l = (24.0, 20.0);
    let top_c = (44.0, 20.0);
    let top_r = (64.0, 20.0);
    let mid_l = (12.0, 38.0);
    let mid_cl = (33.0, 38.0);
    let mid_cr = (55.0, 38.0);
    let mid_r = (76.0, 38.0);
    let tip = (44.0, 74.0);

    // Crown facets
    fill_triangle(&mut img, top_l, mid_l, mid_cl, [130, 238, 255, 255]);
    fill_triangle(&mut img, top_l, mid_cl, top_c, [205, 250, 255, 255]);
    fill_triangle(&mut img, top_c, mid_cl, mid_cr, [160, 245, 255, 255]);
    fill_triangle(&mut img, top_c, mid_cr, top_r, [90, 215, 250, 255]);
    fill_triangle(&mut img, top_r, mid_cr, mid_r, [52, 180, 238, 255]);

    // Pavilion facets
    fill_triangle(&mut img, mid_l, tip, mid_cl, [58, 175, 235, 255]);
    fill_triangle(&mut img, mid_cl, tip, mid_cr, [85, 210, 248, 255]);
    fill_triangle(&mut img, mid_cr, tip, mid_r, [36, 132, 208, 255]);

    // Crisp outer outline
    let edge_col = [20, 92, 155, 255];
    draw_line_thick(&mut img, top_l.0, top_l.1, top_r.0, top_r.1, 1.5, edge_col);
    draw_line_thick(&mut img, top_l.0, top_l.1, mid_l.0, mid_l.1, 1.5, edge_col);
    draw_line_thick(&mut img, top_r.0, top_r.1, mid_r.0, mid_r.1, 1.5, edge_col);
    draw_line_thick(&mut img, mid_l.0, mid_l.1, tip.0, tip.1, 1.5, edge_col);
    draw_line_thick(&mut img, mid_r.0, mid_r.1, tip.0, tip.1, 1.5, edge_col);
    // Glint
    draw_circle(&mut img, 27.0, 26.0, 3.0, [255, 255, 255, 240]);
    img
}

// ── Low-Level Anti-Aliased Drawing & Blitting Primitives ─────────────────────

fn blend_pixel(dst: &mut Rgba<u8>, src: [u8; 4], coverage: f32) {
    let a = (src[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    if a <= 0.001 {
        return;
    }
    let dst_a = dst[3] as f32 / 255.0;
    let out_a = a + dst_a * (1.0 - a);
    if out_a <= 0.001 {
        return;
    }
    let inv = 1.0 - a;
    if dst[3] == 255 {
        dst[0] = (src[0] as f32 * a + dst[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        dst[1] = (src[1] as f32 * a + dst[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        dst[2] = (src[2] as f32 * a + dst[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        dst[3] = 255;
    } else {
        dst[0] = ((src[0] as f32 * a + dst[0] as f32 * dst_a * inv) / out_a)
            .round()
            .clamp(0.0, 255.0) as u8;
        dst[1] = ((src[1] as f32 * a + dst[1] as f32 * dst_a * inv) / out_a)
            .round()
            .clamp(0.0, 255.0) as u8;
        dst[2] = ((src[2] as f32 * a + dst[2] as f32 * dst_a * inv) / out_a)
            .round()
            .clamp(0.0, 255.0) as u8;
        dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_clipped(
    dst: &mut RgbaImage,
    src: &RgbaImage,
    dst_x: i32,
    dst_y: i32,
    clip_x0: i32,
    clip_y0: i32,
    clip_x1: i32,
    clip_y1: i32,
) {
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let x_start = dst_x.max(clip_x0).max(0);
    let x_end = (dst_x + sw).min(clip_x1).min(dst.width() as i32);
    let y_start = dst_y.max(clip_y0).max(0);
    let y_end = (dst_y + sh).min(clip_y1).min(dst.height() as i32);

    if x_start >= x_end || y_start >= y_end {
        return;
    }

    for py in y_start..y_end {
        let sy = (py - dst_y) as u32;
        for px in x_start..x_end {
            let sx = (px - dst_x) as u32;
            let sp = src.get_pixel(sx, sy).0;
            if sp[3] > 0 {
                blend_pixel(dst.get_pixel_mut(px as u32, py as u32), sp, 1.0);
            }
        }
    }
}

fn rounded_rect_sdf(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let hx = (w * 0.5 - r).max(0.0);
    let hy = (h * 0.5 - r).max(0.0);
    let dx = (px - cx).abs() - hx;
    let dy = (py - cy).abs() - hy;
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inside = dx.max(dy).min(0.0);
    outside + inside - r
}

fn fill_rounded_rect(
    canvas: &mut RgbaImage,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    r: i32,
    color: [u8; 4],
) {
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let x0 = (x - 1).max(0);
    let y0 = (y - 1).max(0);
    let x1 = (x + w + 1).min(cw - 1);
    let y1 = (y + h + 1).min(ch - 1);

    for py in y0..=y1 {
        for px in x0..=x1 {
            let d = rounded_rect_sdf(
                px as f32 + 0.5,
                py as f32 + 0.5,
                x as f32,
                y as f32,
                w as f32,
                h as f32,
                r as f32,
            );
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_pixel(canvas.get_pixel_mut(px as u32, py as u32), color, cov);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_rounded_rect(
    canvas: &mut RgbaImage,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    r: i32,
    thickness: i32,
    color: [u8; 4],
) {
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let t = thickness as f32;
    let x0 = (x - thickness).max(0);
    let y0 = (y - thickness).max(0);
    let x1 = (x + w + thickness).min(cw - 1);
    let y1 = (y + h + thickness).min(ch - 1);

    for py in y0..=y1 {
        for px in x0..=x1 {
            let d = rounded_rect_sdf(
                px as f32 + 0.5,
                py as f32 + 0.5,
                x as f32,
                y as f32,
                w as f32,
                h as f32,
                r as f32,
            );
            // Stroke spans inside edge `[-t, 0]`
            let cov_outer = (0.5 - d).clamp(0.0, 1.0);
            let cov_inner = (0.5 - (d + t)).clamp(0.0, 1.0);
            let cov = (cov_outer - cov_inner).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_pixel(canvas.get_pixel_mut(px as u32, py as u32), color, cov);
            }
        }
    }
}

fn draw_circle(canvas: &mut RgbaImage, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let x0 = (cx - radius - 1.5).floor().max(0.0) as i32;
    let y0 = (cy - radius - 1.5).floor().max(0.0) as i32;
    let x1 = ((cx + radius + 1.5).ceil() as i32).min(cw - 1);
    let y1 = ((cy + radius + 1.5).ceil() as i32).min(ch - 1);

    for py in y0..=y1 {
        let dy = py as f32 + 0.5 - cy;
        for px in x0..=x1 {
            let dx = px as f32 + 0.5 - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_pixel(canvas.get_pixel_mut(px as u32, py as u32), color, cov);
            }
        }
    }
}

fn draw_tilted_ellipse(
    canvas: &mut RgbaImage,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    angle: f32,
    color: [u8; 4],
) {
    let bound = rx.max(ry) + 2.0;
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let x0 = (cx - bound).floor().max(0.0) as i32;
    let y0 = (cy - bound).floor().max(0.0) as i32;
    let x1 = ((cx + bound).ceil() as i32).min(cw - 1);
    let y1 = ((cy + bound).ceil() as i32).min(ch - 1);
    let (sin_a, cos_a) = angle.sin_cos();

    for py in y0..=y1 {
        let dy = py as f32 + 0.5 - cy;
        for px in x0..=x1 {
            let dx = px as f32 + 0.5 - cx;
            let u = dx * cos_a + dy * sin_a;
            let v = -dx * sin_a + dy * cos_a;
            let norm = ((u / rx).powi(2) + (v / ry).powi(2)).sqrt();
            let dist_px = (norm - 1.0) * rx.min(ry);
            let cov = (0.5 - dist_px).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_pixel(canvas.get_pixel_mut(px as u32, py as u32), color, cov);
            }
        }
    }
}

fn draw_line_thick(
    canvas: &mut RgbaImage,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    color: [u8; 4],
) {
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let min_x = (x0.min(x1) - radius - 1.5).floor().max(0.0) as i32;
    let min_y = (y0.min(y1) - radius - 1.5).floor().max(0.0) as i32;
    let max_x = ((x0.max(x1) + radius + 1.5).ceil() as i32).min(cw - 1);
    let max_y = ((y0.max(y1) + radius + 1.5).ceil() as i32).min(ch - 1);

    let vx = x1 - x0;
    let vy = y1 - y0;
    let len_sq = vx * vx + vy * vy;

    for py in min_y..=max_y {
        let p_y = py as f32 + 0.5;
        for px in min_x..=max_x {
            let p_x = px as f32 + 0.5;
            let t = if len_sq > 0.0001 {
                (((p_x - x0) * vx + (p_y - y0) * vy) / len_sq).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let proj_x = x0 + t * vx;
            let proj_y = y0 + t * vy;
            let dist = ((p_x - proj_x).powi(2) + (p_y - proj_y).powi(2)).sqrt();
            let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_pixel(canvas.get_pixel_mut(px as u32, py as u32), color, cov);
            }
        }
    }
}

fn edge_fn(a: (f32, f32), b: (f32, f32), p: (f32, f32)) -> f32 {
    (p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)
}

fn fill_triangle(
    canvas: &mut RgbaImage,
    p0: (f32, f32),
    p1: (f32, f32),
    p2: (f32, f32),
    color: [u8; 4],
) {
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let area = edge_fn(p0, p1, p2);
    if area.abs() < 0.001 {
        return;
    }
    let sign = area.signum();

    let min_x = (p0.0.min(p1.0).min(p2.0) - 1.0).floor().max(0.0) as i32;
    let min_y = (p0.1.min(p1.1).min(p2.1) - 1.0).floor().max(0.0) as i32;
    let max_x = ((p0.0.max(p1.0).max(p2.0) + 1.0).ceil() as i32).min(cw - 1);
    let max_y = ((p0.1.max(p1.1).max(p2.1) + 1.0).ceil() as i32).min(ch - 1);

    let l0 = ((p1.0 - p0.0).powi(2) + (p1.1 - p0.1).powi(2)).sqrt().max(1.0);
    let l1 = ((p2.0 - p1.0).powi(2) + (p2.1 - p1.1).powi(2)).sqrt().max(1.0);
    let l2 = ((p0.0 - p2.0).powi(2) + (p0.1 - p2.1).powi(2)).sqrt().max(1.0);

    for py in min_y..=max_y {
        let cy = py as f32 + 0.5;
        for px in min_x..=max_x {
            let p = (px as f32 + 0.5, cy);
            let d0 = (edge_fn(p0, p1, p) * sign) / l0;
            let d1 = (edge_fn(p1, p2, p) * sign) / l1;
            let d2 = (edge_fn(p2, p0, p) * sign) / l2;
            let cov = (d0.min(d1).min(d2) + 0.5).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_pixel(canvas.get_pixel_mut(px as u32, py as u32), color, cov);
            }
        }
    }
}

fn draw_text_centered(
    canvas: &mut RgbaImage,
    font: &FontVec,
    font_size: f32,
    text: &str,
    center_x: f32,
    baseline_y: f32,
    color: [u8; 4],
) {
    if text.is_empty() {
        return;
    }
    let scale = PxScale::from(font_size);
    let scaled = font.as_scaled(scale);

    let mut total_width = 0.0_f32;
    let mut prev_id: Option<GlyphId> = None;
    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(prev) = prev_id {
            total_width += scaled.kern(prev, gid);
        }
        total_width += scaled.h_advance(gid);
        prev_id = Some(gid);
    }

    let cw = canvas.width() as i32;
    let ch_h = canvas.height() as i32;
    let mut cursor_x = center_x - total_width / 2.0;
    let mut prev_id: Option<GlyphId> = None;

    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(prev) = prev_id {
            cursor_x += scaled.kern(prev, gid);
        }
        let glyph = gid.with_scale_and_position(scale, point(cursor_x, baseline_y));
        cursor_x += scaled.h_advance(gid);
        prev_id = Some(gid);

        if let Some(outlined) = font.outline_glyph(glyph) {
            let b = outlined.px_bounds();
            let gx0 = b.min.x.floor() as i32;
            let gy0 = b.min.y.floor() as i32;
            outlined.draw(|gx, gy, cov| {
                let px = gx0 + gx as i32;
                let py = gy0 + gy as i32;
                if px >= 0 && py >= 0 && px < cw && py < ch_h && cov > 0.002 {
                    blend_pixel(canvas.get_pixel_mut(px as u32, py as u32), color, cov);
                }
            });
        }
    }
}
