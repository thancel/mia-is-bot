//! AniList GraphQL client, embed builder, and interactive search menu handler.

use std::time::Duration;

use regex::Regex;
use serde::Deserialize;
use serenity::all::{
    Colour, CommandInteraction, ComponentInteractionCollector, ComponentInteractionDataKind,
    Context, CreateActionRow, CreateEmbed, CreateEmbedFooter, CreateInteractionResponse,
    CreateInteractionResponseMessage, CreateMessage, CreateSelectMenu, CreateSelectMenuKind,
    CreateSelectMenuOption, EditInteractionResponse, EditMessage, Message, ResolvedValue,
    Timestamp,
};

use crate::state::get_state;
use crate::utils::embed_utils::{format_with_commas, parse_hex_u32, truncate_chars};

const SEARCH_QUERY: &str = r#"
query ($search: String, $type: MediaType) {
  Page(page: 1, perPage: 10) {
    media(search: $search, type: $type, sort: SEARCH_MATCH) {
      id
      title { romaji english native }
      description(asHtml: false)
      type
      format
      status
      episodes
      chapters
      volumes
      averageScore
      popularity
      rankings { rank type allTime }
      genres
      season
      seasonYear
      startDate { year month day }
      endDate   { year month day }
      coverImage { extraLarge large color }
      bannerImage
      siteUrl
      countryOfOrigin
      studios(isMain: true) { nodes { name } }
      isAdult
    }
  }
}
"#;

const TIMEOUT_SECS: u64 = 5 * 60;

#[derive(Debug, Deserialize)]
struct GraphQlResponse {
    data: Option<GraphQlData>,
    errors: Option<Vec<GraphQlError>>,
}

#[derive(Debug, Deserialize)]
struct GraphQlError {
    message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GraphQlData {
    #[serde(rename = "Page")]
    page: Option<PageData>,
}

#[derive(Debug, Deserialize)]
struct PageData {
    media: Option<Vec<Media>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub id: i64,
    pub title: Option<MediaTitle>,
    pub description: Option<String>,
    #[serde(rename = "type")]
    pub media_type: Option<String>,
    pub format: Option<String>,
    pub status: Option<String>,
    pub episodes: Option<i64>,
    pub chapters: Option<i64>,
    pub volumes: Option<i64>,
    pub average_score: Option<i64>,
    pub popularity: Option<u64>,
    pub rankings: Option<Vec<MediaRanking>>,
    pub genres: Option<Vec<String>>,
    pub season: Option<String>,
    pub season_year: Option<i64>,
    pub start_date: Option<FuzzyDate>,
    pub end_date: Option<FuzzyDate>,
    pub cover_image: Option<CoverImage>,
    pub banner_image: Option<String>,
    pub site_url: Option<String>,
    pub country_of_origin: Option<String>,
    pub studios: Option<StudioConnection>,
    pub is_adult: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MediaTitle {
    pub romaji: Option<String>,
    pub english: Option<String>,
    pub native: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaRanking {
    pub rank: i64,
    #[serde(rename = "type")]
    pub rank_type: Option<String>,
    pub all_time: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FuzzyDate {
    pub year: Option<i64>,
    pub month: Option<i64>,
    pub day: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverImage {
    pub extra_large: Option<String>,
    pub large: Option<String>,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StudioConnection {
    pub nodes: Option<Vec<StudioNode>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StudioNode {
    pub name: String,
}

pub async fn search_anilist(
    http_client: &reqwest::Client,
    query: &str,
    media_type: &str,
) -> anyhow::Result<Vec<Media>> {
    let payload = serde_json::json!({
        "query": SEARCH_QUERY,
        "variables": {
            "search": query,
            "type": media_type,
        }
    });

    let res = http_client
        .post("https://graphql.anilist.co")
        .header("Accept", "application/json")
        .json(&payload)
        .send()
        .await?;

    if !res.status().is_success() {
        return Err(anyhow::anyhow!("HTTP {}", res.status().as_u16()));
    }

    let parsed: GraphQlResponse = res.json().await?;
    if let Some(errors) = parsed.errors {
        if let Some(first) = errors.first() {
            return Err(anyhow::anyhow!(
                "{}",
                first.message.as_deref().unwrap_or("AniList API error")
            ));
        }
    }

    Ok(parsed
        .data
        .and_then(|d| d.page)
        .and_then(|p| p.media)
        .unwrap_or_default())
}

fn fmt_date(d: Option<&FuzzyDate>) -> String {
    let Some(d) = d else {
        return "?".to_string();
    };
    let Some(year) = d.year else {
        return "?".to_string();
    };
    let yy_full = year.to_string();
    let yy = if yy_full.len() >= 2 {
        &yy_full[yy_full.len() - 2..]
    } else {
        &yy_full
    };
    if let (Some(month), Some(day)) = (d.month, d.day) {
        format!("{month:02}/{day:02}/{yy}")
    } else {
        format!("?/?/{yy}")
    }
}

fn date_range(start: Option<&FuzzyDate>, end: Option<&FuzzyDate>) -> String {
    format!("{} — {}", fmt_date(start), fmt_date(end))
}

fn clean_desc(desc: Option<&str>, max_chars: usize) -> String {
    let Some(raw) = desc else {
        return "*No synopsis available.*".to_string();
    };
    if raw.is_empty() {
        return "*No synopsis available.*".to_string();
    }

    let re_br = Regex::new(r"(?i)<br\s*/?>").expect("valid regex");
    let re_tags = Regex::new(r"<[^>]+>").expect("valid regex");
    let re_nl = Regex::new(r"\n{3,}").expect("valid regex");

    let step1 = re_br.replace_all(raw, "\n");
    let step2 = re_tags.replace_all(&step1, "");
    let step3 = step2
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#039;", "'");
    let cleaned = re_nl.replace_all(&step3, "\n\n").trim().to_string();

    if cleaned.chars().count() > max_chars {
        format!("{}…", truncate_chars(&cleaned, max_chars))
    } else {
        cleaned
    }
}

pub fn status_label(status: Option<&str>) -> String {
    match status {
        Some("FINISHED") => "Finished".to_string(),
        Some("RELEASING") => "Ongoing".to_string(),
        Some("NOT_YET_RELEASED") => "Not Yet Aired".to_string(),
        Some("CANCELLED") => "Cancelled".to_string(),
        Some("HIATUS") => "On Hiatus".to_string(),
        Some(other) if !other.is_empty() => other.to_string(),
        _ => "?".to_string(),
    }
}

pub fn format_label(format: Option<&str>, country: Option<&str>) -> String {
    if format == Some("MANGA") {
        return match country {
            Some("KR") => "Manhwa".to_string(),
            Some("CN") => "Manhua".to_string(),
            _ => "Manga".to_string(),
        };
    }
    match format {
        Some("TV") => "TV Series".to_string(),
        Some("TV_SHORT") => "TV Short".to_string(),
        Some("MOVIE") => "Movie".to_string(),
        Some("SPECIAL") => "Special".to_string(),
        Some("OVA") => "OVA".to_string(),
        Some("ONA") => "ONA".to_string(),
        Some("MUSIC") => "Music".to_string(),
        Some("NOVEL") => "Light Novel".to_string(),
        Some("ONE_SHOT") => "One Shot".to_string(),
        Some(other) if !other.is_empty() => other.to_string(),
        _ => "?".to_string(),
    }
}

fn season_label(season: Option<&str>, year: Option<i64>) -> String {
    let (Some(season), Some(year)) = (season, year) else {
        return "?".to_string();
    };
    let mut chars = season.chars();
    let capitalized = match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str().to_lowercase()),
        None => return "?".to_string(),
    };
    format!("{capitalized} {year}")
}

fn ranking_label(rankings: Option<&[MediaRanking]>) -> String {
    let Some(list) = rankings else {
        return "?".to_string();
    };
    if list.is_empty() {
        return "?".to_string();
    }
    let pick = list
        .iter()
        .find(|r| r.all_time == Some(true) && r.rank_type.as_deref() == Some("RATED"))
        .or_else(|| list.iter().find(|r| r.rank_type.as_deref() == Some("RATED")))
        .or_else(|| list.first());
    match pick {
        Some(r) => format!("#{}", r.rank),
        None => "?".to_string(),
    }
}

fn opt_i64(val: Option<i64>) -> String {
    val.map(|v| v.to_string()).unwrap_or_else(|| "?".to_string())
}

pub fn build_embed(media: &Media) -> CreateEmbed {
    let is_anime = media.media_type.as_deref() == Some("ANIME");
    let country = media.country_of_origin.as_deref();

    let color = media
        .cover_image
        .as_ref()
        .and_then(|c| c.color.as_deref())
        .and_then(parse_hex_u32)
        .map(Colour::new)
        .unwrap_or_else(|| Colour::new(if is_anime { 0xE74C3C } else { 0x3498DB }));

    let english = media
        .title
        .as_ref()
        .and_then(|t| t.english.as_deref())
        .filter(|s| !s.is_empty());
    let romaji = media
        .title
        .as_ref()
        .and_then(|t| t.romaji.as_deref())
        .unwrap_or("");
    let native = media
        .title
        .as_ref()
        .and_then(|t| t.native.as_deref())
        .unwrap_or("");

    let display_title = if let Some(en) = english {
        format!("{en} ({romaji})")
    } else if !romaji.is_empty() {
        romaji.to_string()
    } else if !native.is_empty() {
        native.to_string()
    } else {
        "Unknown".to_string()
    };

    let fmt_str = format_label(media.format.as_deref(), country);
    let status = status_label(media.status.as_deref());
    let genres = media
        .genres
        .as_ref()
        .filter(|g| !g.is_empty())
        .map(|g| g.iter().take(5).cloned().collect::<Vec<_>>().join(", "))
        .unwrap_or_else(|| "?".to_string());
    let score = media
        .average_score
        .map(|s| format!("{s}/100"))
        .unwrap_or_else(|| "?".to_string());
    let popularity = media
        .popularity
        .map(format_with_commas)
        .unwrap_or_else(|| "?".to_string());
    let ranking = ranking_label(media.rankings.as_deref());
    let dates = date_range(media.start_date.as_ref(), media.end_date.as_ref());

    let mut embed = CreateEmbed::new()
        .color(color)
        .title(truncate_chars(&display_title, 256))
        .description(clean_desc(media.description.as_deref(), 380));

    if let Some(url) = media.site_url.as_deref() {
        embed = embed.url(url);
    }

    if let Some(thumb) = media
        .cover_image
        .as_ref()
        .and_then(|c| c.extra_large.as_deref().or(c.large.as_deref()))
    {
        embed = embed.thumbnail(thumb);
    }

    if is_anime {
        let studio = media
            .studios
            .as_ref()
            .and_then(|s| s.nodes.as_ref())
            .and_then(|n| n.first())
            .map(|n| n.name.as_str())
            .unwrap_or("?");

        embed = embed.fields([
            ("📊 Status", status, false),
            ("🎭 Format", fmt_str, false),
            ("📺 Episodes", opt_i64(media.episodes), false),
            ("🏢 Studio", studio.to_string(), false),
            (
                "🌸 Season",
                season_label(media.season.as_deref(), media.season_year),
                false,
            ),
            ("🎵 Genres", genres, false),
            ("⭐ Score", score, false),
            ("👥 Popularity", popularity, false),
            ("🏆 Ranking", ranking, false),
            ("📅 Date", dates, false),
        ]);
    } else {
        embed = embed.fields([
            ("📊 Status", status, false),
            ("🎭 Format", fmt_str, false),
            ("📖 Chapters", opt_i64(media.chapters), false),
            ("📚 Volumes", opt_i64(media.volumes), false),
            ("🎵 Genres", genres, false),
            ("⭐ Score", score, false),
            ("👥 Popularity", popularity, false),
            ("🏆 Ranking", ranking, false),
            ("📅 Date", dates, false),
        ]);
    }

    if let Some(banner) = media.banner_image.as_deref() {
        embed = embed.image(banner);
    }

    let adult_suffix = if media.is_adult == Some(true) {
        " • 🔞 Adult"
    } else {
        ""
    };
    embed
        .footer(CreateEmbedFooter::new(format!(
            "AniList • ID: {}{}",
            media.id, adult_suffix
        )))
        .timestamp(Timestamp::now())
}

fn build_select_options(results: &[Media]) -> Vec<CreateSelectMenuOption> {
    results
        .iter()
        .take(10)
        .map(|media| {
            let raw_title = media
                .title
                .as_ref()
                .and_then(|t| {
                    t.english
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .or(t.romaji.as_deref().filter(|s| !s.is_empty()))
                })
                .unwrap_or("Unknown");
            let label = truncate_chars(raw_title, 100);

            let fmt = format_label(media.format.as_deref(), media.country_of_origin.as_deref());
            let year = media
                .season_year
                .or_else(|| media.start_date.as_ref().and_then(|d| d.year))
                .map(|y| y.to_string())
                .unwrap_or_else(|| "?".to_string());
            let status = status_label(media.status.as_deref());
            let desc = truncate_chars(&format!("{fmt} • {status} • {year}"), 100);

            CreateSelectMenuOption::new(label, media.id.to_string()).description(desc)
        })
        .collect()
}

pub async fn run_search(ctx: &Context, interaction: &CommandInteraction, media_type: &str) {
    if let Err(err) = interaction.defer(&ctx.http).await {
        eprintln!("[AniList] Failed to defer reply: {err}");
        return;
    }

    let query = interaction
        .data
        .options()
        .into_iter()
        .find(|o| o.name == "title")
        .and_then(|o| match o.value {
            ResolvedValue::String(s) => Some(s.to_string()),
            _ => None,
        })
        .unwrap_or_default();

    let state = get_state(ctx).await;

    let results = match search_anilist(&state.http_client, &query, media_type).await {
        Ok(res) => res,
        Err(err) => {
            eprintln!("[AniList] Error: {err}");
            let _ = interaction
                .edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().embed(
                        CreateEmbed::new().color(0xED4245).description(format!(
                            "❌ Failed to reach AniList API: `{err}`\nPlease try again later."
                        )),
                    ),
                )
                .await;
            return;
        }
    };

    if results.is_empty() {
        let _ = interaction
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new().embed(
                    CreateEmbed::new()
                        .color(0xED4245)
                        .description(format!("❌ No results found for: **{query}**")),
                ),
            )
            .await;
        return;
    }

    // Single result -> show embed directly
    if results.len() == 1 {
        let _ = interaction
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new().embed(build_embed(&results[0])),
            )
            .await;
        return;
    }

    // Multiple results -> embed + select menu in ONE public message
    let type_label = if media_type == "ANIME" {
        "🎌 Anime"
    } else {
        "📚 Manga"
    };
    let preview_embed = CreateEmbed::new()
        .color(0xFFA500)
        .title(format!("🔍 Search Results: \"{query}\""))
        .description(format!(
            "Found **{}** results for {type_label}.\n<@{}>, choose from the dropdown below.",
            results.len(),
            interaction.user.id
        ))
        .footer(CreateEmbedFooter::new("⏱️ Selection expires in 5 minutes"));

    let custom_id = format!("anilist_{}_{}", media_type.to_lowercase(), interaction.id);
    let options = build_select_options(&results);
    let select = CreateSelectMenu::new(
        custom_id.clone(),
        CreateSelectMenuKind::String {
            options: options.clone(),
        },
    )
    .placeholder("Select a title...");

    if let Err(err) = interaction
        .edit_response(
            &ctx.http,
            EditInteractionResponse::new()
                .embed(preview_embed)
                .components(vec![CreateActionRow::SelectMenu(select)]),
        )
        .await
    {
        eprintln!("[AniList] Failed to send search results: {err}");
        return;
    }

    // Wait for selection from the invoking user (5 minute timeout)
    let maybe_comp = ComponentInteractionCollector::new(&ctx.shard)
        .author_id(interaction.user.id)
        .channel_id(interaction.channel_id)
        .custom_ids(vec![custom_id.clone()])
        .timeout(Duration::from_secs(TIMEOUT_SECS))
        .next()
        .await;

    match maybe_comp {
        Some(comp) => {
            let selected_id = match &comp.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => {
                    values.first().and_then(|v| v.parse::<i64>().ok())
                }
                _ => None,
            };

            let media = selected_id.and_then(|id| results.iter().find(|m| m.id == id));

            let response_msg = match media {
                Some(m) => CreateInteractionResponseMessage::new()
                    .embed(build_embed(m))
                    .components(vec![]),
                None => CreateInteractionResponseMessage::new()
                    .embed(
                        CreateEmbed::new()
                            .color(0xED4245)
                            .description("❌ Data not found. Please search again."),
                    )
                    .components(vec![]),
            };

            if let Err(err) = comp
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::UpdateMessage(response_msg),
                )
                .await
            {
                eprintln!("[AniList] Error on select: {err}");
            }
        }
        None => {
            // Timeout -> disable dropdown, update embed
            let disabled_select = CreateSelectMenu::new(
                custom_id,
                CreateSelectMenuKind::String { options },
            )
            .placeholder("Select a title...")
            .disabled(true);

            let expired_embed = CreateEmbed::new()
                .color(0x99AAB5)
                .title(format!("🔍 Search Results: \"{query}\""))
                .description(format!(
                    "Found **{}** results, but <@{}> didn't select.\nRun the command again to search.",
                    results.len(),
                    interaction.user.id
                ))
                .footer(CreateEmbedFooter::new(
                    "⏱️ Selection expired after 5 minutes",
                ));

            let _ = interaction
                .edit_response(
                    &ctx.http,
                    EditInteractionResponse::new()
                        .embed(expired_embed)
                        .components(vec![CreateActionRow::SelectMenu(disabled_select)]),
                )
                .await;
        }
    }
}

/// Prefix-command variant of AniList search with the same interactive select menu & timeout.
pub async fn run_search_from_message(
    ctx: &Context,
    msg: &Message,
    media_type: &str,
    query: &str,
) {
    let state = get_state(ctx).await;

    let results = match search_anilist(&state.http_client, query, media_type).await {
        Ok(res) => res,
        Err(err) => {
            eprintln!("[AniList] Error: {err}");
            let _ = msg
                .channel_id
                .send_message(
                    &ctx.http,
                    CreateMessage::new()
                        .embed(
                            CreateEmbed::new().color(0xED4245).description(format!(
                                "❌ Failed to reach AniList API: `{err}`\nPlease try again later."
                            )),
                        )
                        .reference_message(msg),
                )
                .await;
            return;
        }
    };

    if results.is_empty() {
        let _ = msg
            .channel_id
            .send_message(
                &ctx.http,
                CreateMessage::new()
                    .embed(
                        CreateEmbed::new()
                            .color(0xED4245)
                            .description(format!("❌ No results found for: **{query}**")),
                    )
                    .reference_message(msg),
            )
            .await;
        return;
    }

    if results.len() == 1 {
        let _ = msg
            .channel_id
            .send_message(
                &ctx.http,
                CreateMessage::new()
                    .embed(build_embed(&results[0]))
                    .reference_message(msg),
            )
            .await;
        return;
    }

    let type_label = if media_type == "ANIME" {
        "🎌 Anime"
    } else {
        "📚 Manga"
    };
    let preview_embed = CreateEmbed::new()
        .color(0xFFA500)
        .title(format!("🔍 Search Results: \"{query}\""))
        .description(format!(
            "Found **{}** results for {type_label}.\n<@{}>, choose from the dropdown below.",
            results.len(),
            msg.author.id
        ))
        .footer(CreateEmbedFooter::new("⏱️ Selection expires in 5 minutes"));

    let custom_id = format!("anilist_msg_{}_{}", media_type.to_lowercase(), msg.id);
    let options = build_select_options(&results);
    let select = CreateSelectMenu::new(
        custom_id.clone(),
        CreateSelectMenuKind::String {
            options: options.clone(),
        },
    )
    .placeholder("Select a title...");

    let sent = match msg
        .channel_id
        .send_message(
            &ctx.http,
            CreateMessage::new()
                .embed(preview_embed)
                .components(vec![CreateActionRow::SelectMenu(select)])
                .reference_message(msg),
        )
        .await
    {
        Ok(m) => m,
        Err(err) => {
            eprintln!("[AniList] Failed to send search results: {err}");
            return;
        }
    };

    let maybe_comp = ComponentInteractionCollector::new(&ctx.shard)
        .author_id(msg.author.id)
        .channel_id(msg.channel_id)
        .message_id(sent.id)
        .custom_ids(vec![custom_id.clone()])
        .timeout(Duration::from_secs(TIMEOUT_SECS))
        .next()
        .await;

    match maybe_comp {
        Some(comp) => {
            let selected_id = match &comp.data.kind {
                ComponentInteractionDataKind::StringSelect { values } => {
                    values.first().and_then(|v| v.parse::<i64>().ok())
                }
                _ => None,
            };

            let media = selected_id.and_then(|id| results.iter().find(|m| m.id == id));

            let response_msg = match media {
                Some(m) => CreateInteractionResponseMessage::new()
                    .embed(build_embed(m))
                    .components(vec![]),
                None => CreateInteractionResponseMessage::new()
                    .embed(
                        CreateEmbed::new()
                            .color(0xED4245)
                            .description("❌ Data not found. Please search again."),
                    )
                    .components(vec![]),
            };

            let _ = comp
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::UpdateMessage(response_msg),
                )
                .await;
        }
        None => {
            let disabled_select = CreateSelectMenu::new(
                custom_id,
                CreateSelectMenuKind::String { options },
            )
            .placeholder("Select a title...")
            .disabled(true);

            let expired_embed = CreateEmbed::new()
                .color(0x99AAB5)
                .title(format!("🔍 Search Results: \"{query}\""))
                .description(format!(
                    "Found **{}** results, but <@{}> didn't select.\nRun the command again to search.",
                    results.len(),
                    msg.author.id
                ))
                .footer(CreateEmbedFooter::new(
                    "⏱️ Selection expired after 5 minutes",
                ));

            let _ = msg
                .channel_id
                .edit_message(
                    &ctx.http,
                    sent.id,
                    EditMessage::new()
                        .embed(expired_embed)
                        .components(vec![CreateActionRow::SelectMenu(disabled_select)]),
                )
                .await;
        }
    }
}
