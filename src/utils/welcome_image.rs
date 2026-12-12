//! Pure-Rust 1280x720 Welcome & Goodbye card image renderer.
//! Replaces `@napi-rs/canvas` using `image` + `ab_glyph` with bundled open-source TTF fonts
//! (Bebas Neue, Montserrat Regular, Montserrat Bold).

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

use ab_glyph::{point, Font, FontVec, GlyphId, PxScale, ScaleFont};
use image::imageops::{resize, FilterType};
use image::{DynamicImage, ImageFormat, ImageReader, Rgba, RgbaImage};

pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 720;
const SCALE: f32 = (1280.0 / 1000.0 + 720.0 / 400.0) / 2.0;

pub const WELCOME_BG_DIR: &str = "data/welcome_bg";
pub const GOODBYE_BG_DIR: &str = "data/goodbye_bg";

const BEBAS_NEUE_BYTES: &[u8] = include_bytes!("../../assets/fonts/BebasNeue-Regular.ttf");
const MONTSERRAT_REGULAR_BYTES: &[u8] = include_bytes!("../../assets/fonts/Montserrat-Regular.ttf");
const MONTSERRAT_BOLD_BYTES: &[u8] = include_bytes!("../../assets/fonts/Montserrat-Bold.ttf");

/// Preloaded fonts shared across render tasks.
pub struct WelcomeFonts {
    pub title: FontVec,
    pub body: FontVec,
    pub body_bold: FontVec,
}

impl WelcomeFonts {
    pub fn load() -> anyhow::Result<Self> {
        let title = FontVec::try_from_vec(BEBAS_NEUE_BYTES.to_vec())
            .map_err(|_| anyhow::anyhow!("Failed to parse BebasNeue-Regular.ttf"))?;
        let body = FontVec::try_from_vec(MONTSERRAT_REGULAR_BYTES.to_vec())
            .map_err(|_| anyhow::anyhow!("Failed to parse Montserrat-Regular.ttf"))?;
        let body_bold = FontVec::try_from_vec(MONTSERRAT_BOLD_BYTES.to_vec())
            .map_err(|_| anyhow::anyhow!("Failed to parse Montserrat-Bold.ttf"))?;

        println!("[welcomeImage] Bebas Neue & Montserrat fonts loaded");
        Ok(Self {
            title,
            body,
            body_bold,
        })
    }
}

pub fn ensure_bg_dirs() -> anyhow::Result<()> {
    fs::create_dir_all(WELCOME_BG_DIR)?;
    fs::create_dir_all(GOODBYE_BG_DIR)?;
    Ok(())
}

pub fn get_welcome_bg_path(guild_id: &str) -> PathBuf {
    PathBuf::from(WELCOME_BG_DIR).join(format!("{guild_id}.png"))
}

pub fn get_goodbye_bg_path(guild_id: &str) -> PathBuf {
    PathBuf::from(GOODBYE_BG_DIR).join(format!("{guild_id}.png"))
}

pub struct CardOptions {
    pub is_goodbye: bool,
    pub avatar_url: String,
    pub username: String,
    pub guild_id: String,
    pub custom_text: Option<String>,
    pub text_color: String,
    pub guild_name: String,
    pub member_count: u64,
}

pub async fn generate_welcome_image(
    http_client: &reqwest::Client,
    fonts: Arc<WelcomeFonts>,
    opts: CardOptions,
) -> anyhow::Result<Vec<u8>> {
    generate_card_image(http_client, fonts, CardOptions { is_goodbye: false, ..opts }).await
}

pub async fn generate_goodbye_image(
    http_client: &reqwest::Client,
    fonts: Arc<WelcomeFonts>,
    opts: CardOptions,
) -> anyhow::Result<Vec<u8>> {
    generate_card_image(http_client, fonts, CardOptions { is_goodbye: true, ..opts }).await
}

async fn generate_card_image(
    http_client: &reqwest::Client,
    fonts: Arc<WelcomeFonts>,
    opts: CardOptions,
) -> anyhow::Result<Vec<u8>> {
    // Download avatar asynchronously before entering the blocking render thread
    let avatar_url = if opts.avatar_url.contains('?') {
        opts.avatar_url.clone()
    } else {
        format!("{}?size=256", opts.avatar_url)
    };
    let avatar_bytes = match http_client.get(avatar_url.as_str()).send().await {
        Ok(resp) if resp.status().is_success() => resp.bytes().await.ok().map(|b| b.to_vec()),
        _ => None,
    };

    tokio::task::spawn_blocking(move || render_card_sync(&fonts, &opts, avatar_bytes.as_deref()))
        .await?
}

fn render_card_sync(
    fonts: &WelcomeFonts,
    opts: &CardOptions,
    avatar_bytes: Option<&[u8]>,
) -> anyhow::Result<Vec<u8>> {
    let default_msg = if opts.is_goodbye {
        "See you next time, {user}!"
    } else {
        "Welcome to {server}! Member {count}"
    };

    let template = opts
        .custom_text
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(default_msg);

    let resolved_text = template
        .replace("{user}", &opts.username)
        .replace("{server}", &opts.guild_name)
        .replace("{count}", &format!("#{}", opts.member_count));

    // 1. Background — custom image cover-resized, or diagonal linear gradient fallback
    let bg_path = if opts.is_goodbye {
        get_goodbye_bg_path(&opts.guild_id)
    } else {
        get_welcome_bg_path(&opts.guild_id)
    };

    let mut canvas = load_cover_background(&bg_path).unwrap_or_else(|| draw_default_bg(opts.is_goodbye));

    // 2. Dark semi-transparent overlay: rgba(0, 0, 0, 0.52)
    apply_dark_overlay(&mut canvas, 0.52);

    // 3. Circular avatar with white border ring
    let avatar_size = (150.0 * SCALE).round() as u32;
    let avatar_cx = WIDTH as f32 / 2.0;
    let avatar_cy = (HEIGHT as f32 / 2.0 - 30.0 * SCALE).round();
    let avatar_radius = avatar_size as f32 / 2.0;
    let ring_radius = avatar_radius + (6.0 * SCALE).round();

    draw_filled_circle(&mut canvas, avatar_cx, avatar_cy, ring_radius, [255, 255, 255, 255]);

    let decoded_avatar = avatar_bytes.and_then(|bytes| {
        ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()?
            .decode()
            .ok()
    });

    if let Some(av_img) = decoded_avatar {
        let av_rgba = resize(&av_img.to_rgba8(), avatar_size, avatar_size, FilterType::Lanczos3);
        draw_clipped_avatar(&mut canvas, &av_rgba, avatar_cx, avatar_cy, avatar_radius);
    } else {
        draw_filled_circle(&mut canvas, avatar_cx, avatar_cy, avatar_radius, [0x58, 0x65, 0xF2, 255]);
    }

    // 4. Text with soft drop shadow
    let (tr, tg, tb) = parse_rgb(&opts.text_color).unwrap_or((255, 255, 255));
    let shadow_offset_x = (2.0 * SCALE).round() as i32;
    let shadow_offset_y = (2.0 * SCALE).round() as i32;
    let shadow_blur_radius = ((10.0 * SCALE).round() as usize / 2).max(2);

    // Label — Bebas Neue
    let label_font_size = (34.0 * SCALE).round();
    let label_y = avatar_cy - avatar_radius - (22.0 * SCALE).round();
    let label_text = if opts.is_goodbye { "GOODBYE" } else { "WELCOME" };
    draw_centered_text_with_shadow(
        &mut canvas,
        &fonts.title,
        label_font_size,
        label_text,
        WIDTH as f32 / 2.0,
        label_y,
        [tr, tg, tb, 255],
        shadow_offset_x,
        shadow_offset_y,
        shadow_blur_radius,
    );

    // Username — Montserrat Bold
    let username_font_size = (44.0 * SCALE).round();
    let username_y = avatar_cy + avatar_radius + (58.0 * SCALE).round();
    draw_centered_text_with_shadow(
        &mut canvas,
        &fonts.body_bold,
        username_font_size,
        &opts.username,
        WIDTH as f32 / 2.0,
        username_y,
        [tr, tg, tb, 255],
        shadow_offset_x,
        shadow_offset_y,
        shadow_blur_radius,
    );

    // Sub-text — Montserrat Regular (90% alpha)
    let msg_font_size = (24.0 * SCALE).round();
    let msg_y = avatar_cy + avatar_radius + (100.0 * SCALE).round();
    draw_centered_text_with_shadow(
        &mut canvas,
        &fonts.body,
        msg_font_size,
        &resolved_text,
        WIDTH as f32 / 2.0,
        msg_y,
        [tr, tg, tb, (255.0 * 0.90) as u8],
        shadow_offset_x,
        shadow_offset_y,
        shadow_blur_radius,
    );

    // 5. Encode to PNG bytes
    let mut png_bytes: Vec<u8> = Vec::new();
    DynamicImage::ImageRgba8(canvas).write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)?;
    Ok(png_bytes)
}

fn load_cover_background(path: &PathBuf) -> Option<RgbaImage> {
    if !path.exists() {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let img = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;

    let src = img.to_rgba8();
    let (sw, sh) = src.dimensions();
    if sw == 0 || sh == 0 {
        return None;
    }

    let scale = (WIDTH as f32 / sw as f32).max(HEIGHT as f32 / sh as f32);
    let draw_w = ((sw as f32 * scale).round() as u32).max(WIDTH);
    let draw_h = ((sh as f32 * scale).round() as u32).max(HEIGHT);

    let resized = resize(&src, draw_w, draw_h, FilterType::Lanczos3);
    let crop_x = (draw_w - WIDTH) / 2;
    let crop_y = (draw_h - HEIGHT) / 2;

    let mut out = RgbaImage::new(WIDTH, HEIGHT);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            out.put_pixel(x, y, *resized.get_pixel(crop_x + x, crop_y + y));
        }
    }
    Some(out)
}

fn draw_default_bg(is_goodbye: bool) -> RgbaImage {
    let (start, end): ([f32; 3], [f32; 3]) = if is_goodbye {
        // #1a0505 -> #2d0f0f
        ([0x1A as f32, 0x05 as f32, 0x05 as f32], [0x2D as f32, 0x0F as f32, 0x0F as f32])
    } else {
        // #05051a -> #0f0f2d
        ([0x05 as f32, 0x05 as f32, 0x1A as f32], [0x0F as f32, 0x0F as f32, 0x2D as f32])
    };

    let w_f = WIDTH as f32;
    let h_f = HEIGHT as f32;
    let denom = w_f * w_f + h_f * h_f;

    let mut img = RgbaImage::new(WIDTH, HEIGHT);
    for y in 0..HEIGHT {
        let yf = y as f32;
        for x in 0..WIDTH {
            let xf = x as f32;
            // Projection onto diagonal vector (0,0) -> (WIDTH, HEIGHT)
            let t = ((xf * w_f + yf * h_f) / denom).clamp(0.0, 1.0);
            let r = (start[0] + (end[0] - start[0]) * t).round() as u8;
            let g = (start[1] + (end[1] - start[1]) * t).round() as u8;
            let b = (start[2] + (end[2] - start[2]) * t).round() as u8;
            img.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    img
}

fn apply_dark_overlay(canvas: &mut RgbaImage, alpha: f32) {
    let keep = 1.0 - alpha;
    for pixel in canvas.pixels_mut() {
        pixel[0] = (pixel[0] as f32 * keep).round() as u8;
        pixel[1] = (pixel[1] as f32 * keep).round() as u8;
        pixel[2] = (pixel[2] as f32 * keep).round() as u8;
    }
}

fn blend_pixel(dst: &mut Rgba<u8>, src: [u8; 4], coverage: f32) {
    let a = (src[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let inv = 1.0 - a;
    dst[0] = (src[0] as f32 * a + dst[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[1] = (src[1] as f32 * a + dst[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[2] = (src[2] as f32 * a + dst[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    dst[3] = 255;
}

fn draw_filled_circle(canvas: &mut RgbaImage, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
    let min_x = (cx - radius - 1.0).floor().max(0.0) as u32;
    let max_x = ((cx + radius + 1.0).ceil() as u32).min(WIDTH - 1);
    let min_y = (cy - radius - 1.0).floor().max(0.0) as u32;
    let max_y = ((cy + radius + 1.0).ceil() as u32).min(HEIGHT - 1);

    for y in min_y..=max_y {
        let dy = y as f32 + 0.5 - cy;
        for x in min_x..=max_x {
            let dx = x as f32 + 0.5 - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let p = canvas.get_pixel_mut(x, y);
                blend_pixel(p, color, cov);
            }
        }
    }
}

fn draw_clipped_avatar(
    canvas: &mut RgbaImage,
    avatar: &RgbaImage,
    cx: f32,
    cy: f32,
    radius: f32,
) {
    let (aw, ah) = avatar.dimensions();
    let left = (cx - aw as f32 / 2.0).round() as i32;
    let top = (cy - ah as f32 / 2.0).round() as i32;

    for ay in 0..ah {
        let py = top + ay as i32;
        if py < 0 || py >= HEIGHT as i32 {
            continue;
        }
        let dy = py as f32 + 0.5 - cy;
        for ax in 0..aw {
            let px = left + ax as i32;
            if px < 0 || px >= WIDTH as i32 {
                continue;
            }
            let dx = px as f32 + 0.5 - cx;
            let dist = (dx * dx + dy * dy).sqrt();
            let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let src = avatar.get_pixel(ax, ay).0;
                let dst = canvas.get_pixel_mut(px as u32, py as u32);
                blend_pixel(dst, src, cov);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_centered_text_with_shadow(
    canvas: &mut RgbaImage,
    font: &FontVec,
    font_size: f32,
    text: &str,
    center_x: f32,
    baseline_y: f32,
    color: [u8; 4],
    shadow_dx: i32,
    shadow_dy: i32,
    blur_radius: usize,
) {
    if text.is_empty() {
        return;
    }

    let scale = PxScale::from(font_size);
    let scaled = font.as_scaled(scale);

    // First pass: measure total horizontal advance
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

    // Second pass: lay out outlined glyphs
    let mut cursor_x = center_x - total_width / 2.0;
    let mut prev_id: Option<GlyphId> = None;
    let mut outlined_glyphs = Vec::with_capacity(text.len());
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;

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
            min_x = min_x.min(b.min.x.floor() as i32);
            min_y = min_y.min(b.min.y.floor() as i32);
            max_x = max_x.max(b.max.x.ceil() as i32);
            max_y = max_y.max(b.max.y.ceil() as i32);
            outlined_glyphs.push(outlined);
        }
    }

    if outlined_glyphs.is_empty() || min_x >= max_x || min_y >= max_y {
        return;
    }

    // Rasterize crisp text mask into a padded buffer for smooth separable box blur shadow
    let pad = (blur_radius as i32) * 2 + 2;
    let buf_x0 = min_x - pad;
    let buf_y0 = min_y - pad;
    let buf_w = ((max_x - min_x) + pad * 2) as usize;
    let buf_h = ((max_y - min_y) + pad * 2) as usize;
    let mut fg_mask = vec![0.0_f32; buf_w * buf_h];

    for outlined in &outlined_glyphs {
        let b = outlined.px_bounds();
        let gx0 = b.min.x.floor() as i32 - buf_x0;
        let gy0 = b.min.y.floor() as i32 - buf_y0;
        outlined.draw(|gx, gy, cov| {
            let bx = gx0 + gx as i32;
            let by = gy0 + gy as i32;
            if bx >= 0 && by >= 0 && (bx as usize) < buf_w && (by as usize) < buf_h {
                let idx = by as usize * buf_w + bx as usize;
                fg_mask[idx] = (fg_mask[idx] + cov).min(1.0);
            }
        });
    }

    // Create blurred shadow mask (2 passes of separable box blur approximates Gaussian blur)
    let mut shadow_mask = fg_mask.clone();
    if blur_radius > 0 {
        let r = (blur_radius / 2).max(1);
        box_blur_alpha(&mut shadow_mask, buf_w, buf_h, r);
        box_blur_alpha(&mut shadow_mask, buf_w, buf_h, r);
    }

    // Composite shadow onto canvas: rgba(0, 0, 0, 0.95)
    let shadow_color = [0, 0, 0, (255.0 * 0.95) as u8];
    for by in 0..buf_h {
        let py = buf_y0 + by as i32 + shadow_dy;
        if py < 0 || py >= HEIGHT as i32 {
            continue;
        }
        for bx in 0..buf_w {
            let cov = shadow_mask[by * buf_w + bx];
            if cov <= 0.002 {
                continue;
            }
            let px = buf_x0 + bx as i32 + shadow_dx;
            if px < 0 || px >= WIDTH as i32 {
                continue;
            }
            let dst = canvas.get_pixel_mut(px as u32, py as u32);
            blend_pixel(dst, shadow_color, cov);
        }
    }

    // Composite crisp foreground text onto canvas
    for by in 0..buf_h {
        let py = buf_y0 + by as i32;
        if py < 0 || py >= HEIGHT as i32 {
            continue;
        }
        for bx in 0..buf_w {
            let cov = fg_mask[by * buf_w + bx];
            if cov <= 0.002 {
                continue;
            }
            let px = buf_x0 + bx as i32;
            if px < 0 || px >= WIDTH as i32 {
                continue;
            }
            let dst = canvas.get_pixel_mut(px as u32, py as u32);
            blend_pixel(dst, color, cov);
        }
    }
}

fn box_blur_alpha(buf: &mut [f32], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 {
        return;
    }
    let window = (radius * 2 + 1) as f32;
    let mut temp = vec![0.0_f32; w * h];

    // Horizontal pass
    for y in 0..h {
        let row = y * w;
        let mut sum = 0.0_f32;
        for dx in 0..=radius {
            let x = dx.min(w - 1);
            sum += buf[row + x];
        }
        // Left-side clamping
        sum += buf[row] * radius as f32;

        for x in 0..w {
            temp[row + x] = sum / window;
            let add_x = (x + radius + 1).min(w - 1);
            let sub_x = x.saturating_sub(radius);
            sum += buf[row + add_x] - buf[row + sub_x];
        }
    }

    // Vertical pass
    for x in 0..w {
        let mut sum = 0.0_f32;
        for dy in 0..=radius {
            let y = dy.min(h - 1);
            sum += temp[y * w + x];
        }
        sum += temp[x] * radius as f32;

        for y in 0..h {
            buf[y * w + x] = sum / window;
            let add_y = (y + radius + 1).min(h - 1);
            let sub_y = y.saturating_sub(radius);
            sum += temp[add_y * w + x] - temp[sub_y * w + x];
        }
    }
}

fn parse_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let cleaned = hex.trim().trim_start_matches('#');
    if !cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let full = if cleaned.len() == 3 {
        cleaned.chars().flat_map(|c| [c, c]).collect::<String>()
    } else if cleaned.len() == 6 {
        cleaned.to_string()
    } else {
        return None;
    };
    let r = u8::from_str_radix(&full[0..2], 16).ok()?;
    let g = u8::from_str_radix(&full[2..4], 16).ok()?;
    let b = u8::from_str_radix(&full[4..6], 16).ok()?;
    Some((r, g, b))
}
