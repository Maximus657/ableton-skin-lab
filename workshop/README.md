# Ableton Skin Lab Workshop Backend

Cloudflare Worker (`ableton-skin-lab-workshop`) backed by **D1** (catalogue, download counts, reports, anonymous install stats, rate limits), **R2** (`.skinlab` packages and preview images), and a **Telegram admin bot**.

## Endpoints

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/health` | Health check and counts |
| `POST` | `/api/ping` | Anonymous app install/active ping (`{ install_id, version, lang }`) |
| `POST` | `/api/like` | Toggle like/favorite (`{ skin_id, install_id, like }`) |
| `GET` | `/api/skins?q=&sort=new\|popular\|liked&limit=50&offset=0` | Approved skins catalogue |
| `GET` | `/files/preview/<id>` | Approved skin preview image (cached) |
| `GET` | `/files/skin/<id>.skinlab` | Approved `.skinlab` archive (increments download counter) |
| `POST` | `/api/upload` | Multipart upload -> `pending` + returns per-skin `owner_token` + Telegram review photo |
| `POST` | `/api/skin/edit` | Author edit of name/description/tags (`{ skin_id, owner_token, name, description, tags }`) |
| `POST` | `/api/skin/delete` | Author deletion of own skin (`{ skin_id, owner_token }`) from D1 + R2 |
| `POST` | `/api/report` | Report an approved skin (`{ skin_id, reason }`) -> Telegram notification |
| `POST` | `/api/tg/webhook` | Telegram Bot webhook (verified with `TG_WEBHOOK_SECRET`, restricted strictly to `TG_ADMIN_ID`) |

## Secrets (configured in Cloudflare, never committed)

- `TG_BOT_TOKEN` — Telegram bot token
- `TG_ADMIN_ID` — Numeric Telegram user/chat ID allowed to use the bot
- `TG_WEBHOOK_SECRET` — Random secret passed to Telegram `setWebhook`

## Moderator commands in Telegram

- `/menu` — Interactive admin panel (pending queue, reports, catalog browser, stats)
- `/stats` — App unique installs (24h/7d/30d, versions, languages), GitHub `.exe` downloads, Workshop stats
- `/pending` — Show pending skins with preview + Approve/Reject buttons
- `/reports` — Show open reports with preview + Delete / Dismiss buttons
- `/list` — Browse published skins with preview & delete buttons
- `/find <query>` — Find any skin by name, author, tag, or ID and delete in one click
- `/delete <id>` — Delete a skin immediately by ID
