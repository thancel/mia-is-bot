//! Self-contained Discord-Dark HTML transcript generator for closed support tickets.

use chrono::Utc;
use serenity::all::Message;

use crate::utils::embed_utils::format_timestamp_ms;

pub struct TranscriptMetadata<'a> {
    pub guild_name: &'a str,
    pub channel_name: &'a str,
    pub category: &'a str,
    pub owner_label: &'a str,
    pub claimed_by: &'a str,
    pub closed_by: &'a str,
    pub close_reason: &'a str,
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn is_image_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".gif")
        || lower.ends_with(".webp")
}

/// Render a chronologically sorted slice of Discord messages into a styled Discord-Dark HTML document.
pub fn generate_html_transcript(meta: &TranscriptMetadata<'_>, messages: &[Message]) -> String {
    let exported_at = format_timestamp_ms(Utc::now().timestamp_millis());

    let mut rows_html = String::new();
    for m in messages {
        let avatar_url = escape_html(&m.author.face());
        let author_name = escape_html(&m.author.tag());
        let bot_badge = if m.author.bot {
            r#"<span class="bot-badge">APP</span>"#
        } else {
            ""
        };
        let time_str = escape_html(&format_timestamp_ms(m.timestamp.unix_timestamp() * 1000));
        let content_html = if m.content.is_empty() {
            String::new()
        } else {
            format!(
                r#"<div class="msg-text">{}</div>"#,
                escape_html(&m.content).replace('\n', "<br>")
            )
        };

        let mut embeds_html = String::new();
        for emb in &m.embeds {
            let title_part = emb
                .title
                .as_deref()
                .map(|t| format!(r#"<div class="embed-title">{}</div>"#, escape_html(t)))
                .unwrap_or_default();
            let desc_part = emb
                .description
                .as_deref()
                .map(|d| {
                    format!(
                        r#"<div class="embed-desc">{}</div>"#,
                        escape_html(d).replace('\n', "<br>")
                    )
                })
                .unwrap_or_default();
            let mut fields_part = String::new();
            for f in &emb.fields {
                fields_part.push_str(&format!(
                    r#"<div class="embed-field"><div class="embed-field-name">{}</div><div class="embed-field-val">{}</div></div>"#,
                    escape_html(&f.name),
                    escape_html(&f.value).replace('\n', "<br>")
                ));
            }
            let border_hex = emb
                .colour
                .map(|c| format!("#{:06x}", c.0))
                .unwrap_or_else(|| "#5865f2".to_string());
            embeds_html.push_str(&format!(
                r#"<div class="embed-card" style="border-left-color: {border_hex};">{title_part}{desc_part}{fields_part}</div>"#
            ));
        }

        let mut attachments_html = String::new();
        for att in &m.attachments {
            let url = escape_html(&att.url);
            let fname = escape_html(&att.filename);
            if is_image_filename(&att.filename) {
                attachments_html.push_str(&format!(
                    r#"<div class="att-img-wrap"><a href="{url}" target="_blank" rel="noopener"><img class="att-img" src="{url}" alt="{fname}" /></a></div>"#
                ));
            } else {
                attachments_html.push_str(&format!(
                    r#"<div class="att-file"><a href="{url}" target="_blank" rel="noopener">📎 {fname}</a></div>"#
                ));
            }
        }

        rows_html.push_str(&format!(
            r#"<div class="msg">
  <img class="avatar" src="{avatar_url}" alt="{author_name}" />
  <div class="msg-body">
    <div class="msg-head">
      <span class="author">{author_name}</span>{bot_badge}
      <span class="time">{time_str}</span>
    </div>
    {content_html}
    {embeds_html}
    {attachments_html}
  </div>
</div>
"#
        ));
    }

    if rows_html.is_empty() {
        rows_html.push_str(r#"<div class="empty">No messages recorded in this ticket.</div>"#);
    }

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width, initial-scale=1.0" />
<title>Transcript — #{channel}</title>
<style>
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  body {{
    background: #1e1f22;
    color: #dbdee1;
    font-family: 'Segoe UI', -apple-system, BlinkMacSystemFont, Roboto, Helvetica, Arial, sans-serif;
    line-height: 1.45;
    padding: 24px 16px;
  }}
  .container {{
    max-width: 960px;
    margin: 0 auto;
    background: #313338;
    border-radius: 12px;
    overflow: hidden;
    border: 1px solid #3f4147;
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.35);
  }}
  .header {{
    background: #2b2d31;
    padding: 22px 26px;
    border-bottom: 1px solid #3f4147;
  }}
  .header h1 {{
    font-size: 20px;
    color: #ffffff;
    margin-bottom: 4px;
  }}
  .header .sub {{
    font-size: 13px;
    color: #949ba4;
    margin-bottom: 16px;
  }}
  .meta-grid {{
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
    gap: 10px;
  }}
  .meta-item {{
    background: #1e1f22;
    border: 1px solid #383a40;
    border-radius: 8px;
    padding: 9px 12px;
  }}
  .meta-label {{
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.6px;
    color: #949ba4;
    margin-bottom: 2px;
  }}
  .meta-value {{
    font-size: 13.5px;
    color: #f2f3f5;
    font-weight: 600;
    word-break: break-word;
  }}
  .messages {{
    padding: 16px 22px 24px;
  }}
  .msg {{
    display: flex;
    gap: 14px;
    padding: 10px 8px;
    border-radius: 8px;
  }}
  .msg:hover {{
    background: rgba(255, 255, 255, 0.03);
  }}
  .avatar {{
    width: 40px;
    height: 40px;
    border-radius: 50%;
    object-fit: cover;
    flex-shrink: 0;
    background: #5865f2;
  }}
  .msg-body {{
    flex: 1;
    min-width: 0;
  }}
  .msg-head {{
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 3px;
  }}
  .author {{
    font-weight: 600;
    color: #ffffff;
    font-size: 15px;
  }}
  .bot-badge {{
    background: #5865f2;
    color: #ffffff;
    font-size: 10px;
    font-weight: 700;
    padding: 1px 5px;
    border-radius: 4px;
    letter-spacing: 0.4px;
  }}
  .time {{
    font-size: 12px;
    color: #949ba4;
  }}
  .msg-text {{
    font-size: 14.5px;
    color: #dbdee1;
    word-wrap: break-word;
  }}
  .embed-card {{
    margin-top: 6px;
    background: #2b2d31;
    border-left: 4px solid #5865f2;
    border-radius: 4px;
    padding: 10px 14px;
    max-width: 560px;
  }}
  .embed-title {{
    font-weight: 700;
    color: #ffffff;
    font-size: 14px;
    margin-bottom: 4px;
  }}
  .embed-desc {{
    font-size: 13.5px;
    color: #dbdee1;
  }}
  .embed-field {{
    margin-top: 6px;
  }}
  .embed-field-name {{
    font-size: 12.5px;
    font-weight: 700;
    color: #f2f3f5;
  }}
  .embed-field-val {{
    font-size: 13px;
    color: #dbdee1;
  }}
  .att-img-wrap {{
    margin-top: 6px;
  }}
  .att-img {{
    max-width: 420px;
    max-height: 320px;
    border-radius: 8px;
    border: 1px solid #3f4147;
  }}
  .att-file {{
    margin-top: 6px;
  }}
  .att-file a {{
    display: inline-block;
    background: #2b2d31;
    border: 1px solid #3f4147;
    color: #00a8fc;
    text-decoration: none;
    padding: 6px 10px;
    border-radius: 6px;
    font-size: 13px;
  }}
  .att-file a:hover {{
    text-decoration: underline;
  }}
  .empty {{
    text-align: center;
    padding: 36px 16px;
    color: #949ba4;
  }}
  .footer {{
    background: #2b2d31;
    padding: 12px 24px;
    border-top: 1px solid #3f4147;
    font-size: 12px;
    color: #949ba4;
    display: flex;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px;
  }}
</style>
</head>
<body>
  <div class="container">
    <div class="header">
      <h1>🎫 Ticket Transcript — #{channel}</h1>
      <div class="sub">{guild} • Exported {exported_at}</div>
      <div class="meta-grid">
        <div class="meta-item"><div class="meta-label">Category</div><div class="meta-value">{category}</div></div>
        <div class="meta-item"><div class="meta-label">Ticket Owner</div><div class="meta-value">{owner}</div></div>
        <div class="meta-item"><div class="meta-label">Claimed By</div><div class="meta-value">{claimed_by}</div></div>
        <div class="meta-item"><div class="meta-label">Closed By</div><div class="meta-value">{closed_by}</div></div>
        <div class="meta-item"><div class="meta-label">Close Reason</div><div class="meta-value">{reason}</div></div>
        <div class="meta-item"><div class="meta-label">Total Messages</div><div class="meta-value">{msg_count}</div></div>
      </div>
    </div>
    <div class="messages">
      {rows_html}
    </div>
    <div class="footer">
      <span>Generated by Mia Bot (Rust)</span>
      <span>Channel: #{channel}</span>
    </div>
  </div>
</body>
</html>
"#,
        channel = escape_html(meta.channel_name),
        guild = escape_html(meta.guild_name),
        exported_at = escape_html(&exported_at),
        category = escape_html(meta.category),
        owner = escape_html(meta.owner_label),
        claimed_by = escape_html(meta.claimed_by),
        closed_by = escape_html(meta.closed_by),
        reason = escape_html(meta.close_reason),
        msg_count = messages.len(),
        rows_html = rows_html,
    )
}
