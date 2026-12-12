# 🤖 Mia Discord Bot (Rust)

A feature-rich Discord bot migrated to **Rust** using **[Serenity v0.12](https://github.com/serenity-rs/serenity)** and **Tokio**.

**Features:**
- ✨ **Dynamic Rotating Status** — Auto-rotates randomly across Streaming, Watching, Playing, Listening, and Competing statuses with live server/member stats
- ⌨️ **Dual Command Support** — Full Slash Commands (`/`) **and** Prefix Commands (`!` by default), customizable per server via `@Mia prefix <new>` (e.g. `@Mia prefix ?`), `@Mia prefix reset`, or `/prefix`
- 💰 **Rupiah (`Rp`) Economy & State Bank** — Dual Dompet/Bank wallet, flexible amount parser (`25k`, `100rb`, `1.5jt`, `100000`, `all`), `/daily`, `/weekly`, `/work` (1.5% income tax), `/beg`, passive chat income, `/deposit` (min Rp 25.000, progressive 5%–10% tax into Kas Bank Negara `/pajak`, hourly compounding bank return `6%/day` + `1.5%/day` streak up to `9.5%/day`), `/withdraw`, `/pay` (progressive 1%–12.5% tax), `/rob` (min 15k balance, 15k+8% fine + 30m jail on fail), `/leaderboard`, interactive Minigames (`/coinflip`, animated GIF Suspense Mode `/slots` with unlimited max bet, button-based `/blackjack`), and Admin controls (`/eco give/take/set/reset/resetall/unjail/kas`)
- 🛡️ **Moderation** — Ban (permanent & temporary), Kick, Mute, Unmute, Warn, Purge, Unban, Log Config
- 🎙️ **Temp Voice** — Auto-create & delete private voice rooms with an interactive 13-button control panel (visual button guide image, saved per-user room presets, DM invites, and bitrate selector)
- 🎫 **Tickets** — Multi-category support ticket dropdown (Support, Report, Partnership, Other), staff Claim/Accept/Reject workflow, duplicate-ticket guard, and styled Discord-Dark HTML transcripts
- 🎌 **Anime / Manga** — Search info via AniList GraphQL with interactive selection menus
- 👋 **Welcome & Goodbye** — Custom 1280×720 image cards (pure Rust via `image` + `ab_glyph`) with embed notifications
- 🏷️ **Auto-Role** — Automatically assign roles to new members upon joining
- 🎭 **Reaction Role** — Custom button-based role panels with complete management & autocomplete
- 🎉 **Giveaway** — Manage giveaways with persistent timers, instant rerolls, and rich embeds
- ℹ️ **Info** — Server info, User info, Help, Ping, Say

---

## 📋 Requirements

- **[Rust](https://www.rust-lang.org/tools/install)** (stable toolchain, Rust 1.75+ / edition 2021)
- Bot Token & Application (Client) ID from the [Discord Developer Portal](https://discord.com/developers/applications)
- Privileged Gateway Intents enabled: **SERVER MEMBERS INTENT** & **MESSAGE CONTENT INTENT**

> **Zero native C dependencies required:** Networking uses `rustls` (no OpenSSL), and Welcome/Goodbye image rendering uses pure-Rust `image` + `ab_glyph` with bundled open-source fonts (`assets/fonts/`).

---

## 🗄️ Database

| Mode | When used | Notes |
|------|-----------|-------|
| **Supabase** | `SUPABASE_URL` + `SUPABASE_KEY` filled in `.env` | Cloud PostgreSQL via PostgREST. 100% compatible with the original schema. |
| **JSON file** | `.env` left empty | Saves to `data/db.json`. Persistent across restarts. 100% compatible with existing `data/db.json` files. |

### Setup Supabase (optional)

1. Create a project at [supabase.com](https://supabase.com)
2. Go to **Settings → API**, copy **Project URL** and **anon public key**
3. Open **SQL Editor** in the dashboard and run:

```sql
CREATE TABLE IF NOT EXISTS guild_configs (
  guild_id TEXT PRIMARY KEY,
  data     JSONB NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS warnings (
  id        BIGSERIAL PRIMARY KEY,
  guild_id  TEXT   NOT NULL,
  user_id   TEXT   NOT NULL,
  reason    TEXT   NOT NULL,
  mod_id    TEXT   NOT NULL,
  mod_tag   TEXT   NOT NULL,
  timestamp BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_warnings ON warnings (guild_id, user_id);

CREATE TABLE IF NOT EXISTS temp_voices (
  channel_id TEXT PRIMARY KEY,
  owner_id   TEXT NOT NULL,
  join_order JSONB NOT NULL DEFAULT '[]'
);
```

4. Fill `SUPABASE_URL` and `SUPABASE_KEY` in `.env`

---

## 🚀 Installation & Usage

### 1. Clone / Download

```bash
git clone https://github.com/thancel/mia-is-bot.git
cd mia-is-bot
```

### 2. Configure `.env`

Copy `.env.example` to `.env` and fill in:

```env
TOKEN=your_bot_token_here
CLIENT_ID=your_client_id_here
GUILD_ID=your_guild_id_here      # Optional — for instant command deploy during development

# Optional — fill both for Supabase, leave empty to use JSON file
SUPABASE_URL=https://xxxx.supabase.co
SUPABASE_KEY=your_anon_key_here
```

### 3. Build the project

```bash
# Development build
cargo build

# Optimized release build
cargo build --release
```

### 4. Deploy slash commands

```bash
cargo run --bin deploy-commands
```

> `GUILD_ID` filled → commands register **instantly** (development).
> `GUILD_ID` empty → commands register **globally** (~1 hour).

### 5. Start the bot

```bash
# Development
cargo run --bin mia-is-bot

# Production (release binary)
cargo run --release --bin mia-is-bot
```

---

## 🔐 Required Bot Permissions

**Discord Developer Portal → Bot → Privileged Gateway Intents:**
- ✅ SERVER MEMBERS INTENT
- ✅ MESSAGE CONTENT INTENT

**Server permissions:**
- Manage Channels, Manage Roles
- Kick Members, Ban Members
- Moderate Members (for timeout)
- Manage Messages
- Move Members
- Send Messages, Embed Links, Attach Files
- Read Message History

---

## 📝 Notes

- **JSON mode** (`data/db.json`): Data is saved to disk on every write and persists across bot restarts. No external setup required.
- **Supabase mode**: Persistent cloud PostgreSQL via PostgREST. Recommended for production or multi-instance deployments.
- **AniList API** is free and requires no API key.
- **Bundled fonts**: `BebasNeue-Regular.ttf`, `Montserrat-Regular.ttf`, and `Montserrat-Bold.ttf` are embedded directly into the binary via `include_bytes!`.
