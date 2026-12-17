// Ableton Skin Lab Workshop backend: Cloudflare Worker + D1 + R2 + Telegram admin panel.
//
// Bindings:
//   env.DB                D1 database (ableton-skin-lab-workshop)
//   env.BUCKET            R2 bucket   (ableton-skin-lab-workshop)
// Secrets (never stored in code):
//   env.TG_BOT_TOKEN      Telegram bot token
//   env.TG_ADMIN_ID       Telegram numeric user/chat ID allowed to moderate
//   env.TG_WEBHOOK_SECRET Secret token set in Telegram setWebhook

const MAX_PACKAGE_BYTES = 12 * 1024 * 1024;
const MAX_PREVIEW_BYTES = 2 * 1024 * 1024;
const MAX_MULTIPART_BYTES = 15 * 1024 * 1024;
const UPLOAD_LIMIT_PER_HOUR = 5;
const EDIT_LIMIT_PER_HOUR = 30;
const DELETE_LIMIT_PER_HOUR = 20;
const REPORT_LIMIT_PER_HOUR = 10;
const PING_LIMIT_PER_HOUR = 30;
const LIKE_LIMIT_PER_HOUR = 120;
const GITHUB_REPO = "Maximus657/ableton-skin-lab";

const CORS = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Methods": "GET, POST, OPTIONS",
  "Access-Control-Allow-Headers": "Content-Type",
};

function json(data, status = 200, extraHeaders = {}) {
  return Response.json(data, { status, headers: { ...CORS, ...extraHeaders } });
}

function nowSec() {
  return Math.floor(Date.now() / 1000);
}

function randomId(bytes = 6) {
  const buf = new Uint8Array(bytes);
  crypto.getRandomValues(buf);
  return Array.from(buf, (b) => b.toString(16).padStart(2, "0")).join("");
}

async function sha256Hex(buffer) {
  const digest = await crypto.subtle.digest("SHA-256", buffer);
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, "0")).join("");
}

async function sha256HexStr(text) {
  return sha256Hex(new TextEncoder().encode(String(text ?? "")));
}

async function timingSafeEqualStr(a, b) {
  const enc = new TextEncoder();
  const [ha, hb] = await Promise.all([
    crypto.subtle.digest("SHA-256", enc.encode(String(a ?? ""))),
    crypto.subtle.digest("SHA-256", enc.encode(String(b ?? ""))),
  ]);
  return crypto.subtle.timingSafeEqual(ha, hb);
}

function escapeHtml(s) {
  return String(s ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

function formatSize(bytes) {
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} МБ`;
  return `${Math.max(1, Math.round(bytes / 1024))} КБ`;
}

function detectImage(bytes) {
  if (bytes.length < 12) return null;
  if (bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return { mime: "image/jpeg", ext: "jpg" };
  }
  if (
    bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47 &&
    bytes[4] === 0x0d && bytes[5] === 0x0a && bytes[6] === 0x1a && bytes[7] === 0x0a
  ) {
    return { mime: "image/png", ext: "png" };
  }
  if (
    bytes[0] === 0x52 && bytes[1] === 0x49 && bytes[2] === 0x46 && bytes[3] === 0x46 &&
    bytes[8] === 0x57 && bytes[9] === 0x45 && bytes[10] === 0x42 && bytes[11] === 0x50
  ) {
    return { mime: "image/webp", ext: "webp" };
  }
  return null;
}

function isZip(bytes) {
  return bytes.length >= 22 && bytes[0] === 0x50 && bytes[1] === 0x4b && bytes[2] === 0x03 && bytes[3] === 0x04;
}

function sanitizeColors(raw) {
  if (!raw) return [];
  try {
    const parsed = JSON.parse(String(raw));
    if (!Array.isArray(parsed)) return [];
    const out = [];
    for (const c of parsed.slice(0, 7)) {
      if (Array.isArray(c) && c.length === 3 && c.every((n) => Number.isInteger(n) && n >= 0 && n <= 255)) {
        out.push(c);
      }
    }
    return out;
  } catch {
    return [];
  }
}

function cleanText(raw, maxLen) {
  return String(raw ?? "")
    .replace(/\r\n/g, "\n")
    .replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/g, "")
    .trim()
    .slice(0, maxLen);
}

async function checkRateLimit(env, bucket, limit, windowSec = 3600) {
  const now = nowSec();
  const row = await env.DB.prepare("SELECT count, reset_at FROM rate_limits WHERE bucket = ?")
    .bind(bucket)
    .first();
  if (!row || row.reset_at <= now) {
    await env.DB.prepare(
      "INSERT INTO rate_limits (bucket, count, reset_at) VALUES (?, 1, ?) ON CONFLICT(bucket) DO UPDATE SET count = 1, reset_at = excluded.reset_at"
    )
      .bind(bucket, now + windowSec)
      .run();
    return true;
  }
  if (row.count >= limit) {
    return false;
  }
  await env.DB.prepare("UPDATE rate_limits SET count = count + 1 WHERE bucket = ?")
    .bind(bucket)
    .run();
  return true;
}

function isAdmin(userId, chatId, env) {
  const admin = String(env.TG_ADMIN_ID ?? "").trim();
  return admin.length > 0 && String(userId ?? "") === admin && String(chatId ?? "") === admin;
}

async function tgCall(env, method, payload, isFormData = false) {
  if (!env.TG_BOT_TOKEN) return null;
  const res = await fetch(`https://api.telegram.org/bot${env.TG_BOT_TOKEN}/${method}`, {
    method: "POST",
    headers: isFormData ? undefined : { "Content-Type": "application/json" },
    body: isFormData ? payload : JSON.stringify(payload),
  });
  const body = await res.json().catch(() => ({ ok: false }));
  if (!body.ok) {
    console.error(JSON.stringify({ event: "tg_api_error", method, status: res.status, description: body.description }));
  }
  return body;
}

function skinCaption(skin, heading = "🎨 <b>Новый скин на модерацию</b>") {
  const lines = [
    heading,
    "",
    `<b>Название:</b> ${escapeHtml(skin.name)}`,
    `<b>Автор:</b> ${escapeHtml(skin.author)}`,
    `<b>Размер:</b> ${formatSize(skin.package_size)}`,
  ];
  if (typeof skin.downloads === "number" && skin.status === "approved") {
    lines.push(`<b>Статистика:</b> ⬇ ${skin.downloads} · ♥ ${skin.likes ?? 0}`);
  }
  if (skin.description) lines.push(`<b>Описание:</b> ${escapeHtml(skin.description)}`);
  if (skin.tags) lines.push(`<b>Теги:</b> ${escapeHtml(skin.tags)}`);
  lines.push(`<b>ID:</b> <code>${escapeHtml(skin.id)}</code>`);
  return lines.join("\n");
}

function pendingKeyboard(id) {
  return {
    inline_keyboard: [
      [
        { text: "✅ Принять", callback_data: `approve:${id}` },
        { text: "❌ Отклонить", callback_data: `reject:${id}` },
      ],
    ],
  };
}

function approvedKeyboard(id) {
  return {
    inline_keyboard: [[{ text: "🗑 Удалить из каталога", callback_data: `askdel:${id}` }]],
  };
}

async function sendSkinCard(env, skin, previewBytes, heading, keyboard) {
  const adminId = String(env.TG_ADMIN_ID ?? "").trim();
  if (!adminId || !env.TG_BOT_TOKEN) return null;
  const caption = skinCaption(skin, heading);
  if (previewBytes) {
    const form = new FormData();
    form.append("chat_id", adminId);
    form.append("caption", caption);
    form.append("parse_mode", "HTML");
    form.append("reply_markup", JSON.stringify(keyboard));
    const ext = skin.preview_type === "image/png" ? "png" : skin.preview_type === "image/webp" ? "webp" : "jpg";
    form.append("photo", new Blob([previewBytes], { type: skin.preview_type || "image/jpeg" }), `preview.${ext}`);
    const res = await tgCall(env, "sendPhoto", form, true);
    return res?.ok ? res.result?.message_id ?? null : null;
  }
  const res = await tgCall(env, "sendMessage", {
    chat_id: adminId,
    text: caption,
    parse_mode: "HTML",
    reply_markup: keyboard,
  });
  return res?.ok ? res.result?.message_id ?? null : null;
}

async function deleteSkinEverywhere(env, id) {
  const skin = await env.DB.prepare("SELECT id, name, author, package_key, preview_key FROM skins WHERE id = ?")
    .bind(id)
    .first();
  if (!skin) return null;
  await Promise.all([
    env.BUCKET.delete(skin.package_key),
    env.BUCKET.delete(skin.preview_key),
    env.DB.prepare("DELETE FROM skins WHERE id = ?").bind(id).run(),
    env.DB.prepare("DELETE FROM skin_likes WHERE skin_id = ?").bind(id).run(),
    env.DB.prepare("DELETE FROM reports WHERE skin_id = ?").bind(id).run(),
  ]);
  return skin;
}

async function fetchGithubDownloads() {
  try {
    const res = await fetch(`https://api.github.com/repos/${GITHUB_REPO}/releases?per_page=20`, {
      headers: {
        "User-Agent": "AbletonSkinLab-Workshop",
        Accept: "application/vnd.github+json",
      },
    });
    if (!res.ok) return null;
    const releases = await res.json();
    if (!Array.isArray(releases)) return null;
    let total = 0;
    const latest = [];
    for (const r of releases) {
      let count = 0;
      for (const a of r.assets ?? []) {
        if (String(a.name ?? "").toLowerCase().endsWith(".exe")) {
          count += Number(a.download_count ?? 0);
        }
      }
      total += count;
      if (latest.length < 4) {
        latest.push({ tag: r.tag_name, count });
      }
    }
    return { total, latest };
  } catch {
    return null;
  }
}

async function getCounts(env) {
  const [skinCounts, reportCount, installCount] = await Promise.all([
    env.DB.prepare(
      "SELECT SUM(CASE WHEN status = 'approved' THEN 1 ELSE 0 END) AS approved, SUM(CASE WHEN status = 'pending' THEN 1 ELSE 0 END) AS pending, COALESCE(SUM(downloads), 0) AS downloads, COALESCE(SUM(likes), 0) AS likes FROM skins"
    ).first(),
    env.DB.prepare("SELECT COUNT(*) AS n FROM reports").first(),
    env.DB.prepare("SELECT COUNT(*) AS n FROM installs").first(),
  ]);
  return {
    approved: skinCounts?.approved ?? 0,
    pending: skinCounts?.pending ?? 0,
    downloads: skinCounts?.downloads ?? 0,
    likes: skinCounts?.likes ?? 0,
    reports: reportCount?.n ?? 0,
    installs: installCount?.n ?? 0,
  };
}

async function renderAdminMenu(env) {
  const c = await getCounts(env);
  const text = [
    "🎛 <b>Ableton Skin Lab — Админ-панель</b>",
    "",
    `👥 Установок приложения: <b>${c.installs}</b>`,
    `🎨 Скинов в каталоге: <b>${c.approved}</b> (⬇ ${c.downloads} · ♥ ${c.likes})`,
    `📥 На модерации: <b>${c.pending}</b>`,
    `🚩 Открытых жалоб: <b>${c.reports}</b>`,
    "",
    "Нажми кнопку ниже или введи <code>/find название</code>, чтобы найти и удалить скин.",
  ].join("\n");
  const inline_keyboard = [
    [
      { text: `📥 Очередь (${c.pending})`, callback_data: "nav:pending" },
      { text: `🚩 Жалобы (${c.reports})`, callback_data: "nav:reports" },
    ],
    [
      { text: `🎨 Каталог (${c.approved})`, callback_data: "catalog:0" },
      { text: "📊 Статистика", callback_data: "nav:stats" },
    ],
  ];
  if (c.pending > 0) {
    inline_keyboard.push([{ text: `✅ Принять все (${c.pending})`, callback_data: "askapproveall:0" }]);
  }
  inline_keyboard.push([{ text: "🔄 Обновить", callback_data: "nav:menu" }]);
  const reply_markup = { inline_keyboard };
  return { text, reply_markup };
}

async function renderStats(env) {
  const now = nowSec();
  const [c, active, versions, langs, topSkins, gh] = await Promise.all([
    getCounts(env),
    env.DB.prepare(
      `SELECT
        SUM(CASE WHEN last_seen >= ? THEN 1 ELSE 0 END) AS d1,
        SUM(CASE WHEN last_seen >= ? THEN 1 ELSE 0 END) AS d7,
        SUM(CASE WHEN last_seen >= ? THEN 1 ELSE 0 END) AS d30
       FROM installs`
    )
      .bind(now - 86400, now - 7 * 86400, now - 30 * 86400)
      .first(),
    env.DB.prepare(
      "SELECT COALESCE(NULLIF(version, ''), '?') AS v, COUNT(*) AS n FROM installs GROUP BY v ORDER BY n DESC LIMIT 5"
    ).all(),
    env.DB.prepare(
      "SELECT COALESCE(NULLIF(lang, ''), 'auto') AS l, COUNT(*) AS n FROM installs GROUP BY l ORDER BY n DESC LIMIT 5"
    ).all(),
    env.DB.prepare(
      "SELECT name, author, downloads, likes FROM skins WHERE status = 'approved' ORDER BY downloads DESC, likes DESC LIMIT 5"
    ).all(),
    fetchGithubDownloads(),
  ]);

  const lines = [
    "📊 <b>Статистика Ableton Skin Lab</b>",
    "",
    "<b>Приложение (анонимные установки):</b>",
    `• Уникальных установок: <b>${c.installs}</b>`,
    `• Активных за 24ч / 7д / 30д: <b>${active?.d1 ?? 0}</b> / <b>${active?.d7 ?? 0}</b> / <b>${active?.d30 ?? 0}</b>`,
  ];
  const verList = (versions.results ?? []).map((r) => `${escapeHtml(r.v)}: ${r.n}`).join(", ");
  if (verList) lines.push(`• Версии: ${verList}`);
  const langList = (langs.results ?? []).map((r) => `${escapeHtml(r.l)}: ${r.n}`).join(", ");
  if (langList) lines.push(`• Языки: ${langList}`);

  if (gh) {
    lines.push("");
    lines.push(`<b>GitHub Releases (.exe):</b> <b>${gh.total}</b> скачиваний`);
    const breakdown = gh.latest.map((r) => `${escapeHtml(r.tag)}: ${r.count}`).join(" · ");
    if (breakdown) lines.push(`• По релизам: ${breakdown}`);
  }

  lines.push("");
  lines.push("<b>Мастерская скинов:</b>");
  lines.push(`• Опубликовано: <b>${c.approved}</b> · На проверке: <b>${c.pending}</b> · Жалоб: <b>${c.reports}</b>`);
  lines.push(`• Скачиваний: <b>${c.downloads}</b> · Лайков: <b>${c.likes}</b>`);
  const top = topSkins.results ?? [];
  if (top.length > 0) {
    lines.push("• Топ скинов:");
    for (const s of top) {
      lines.push(`   — ${escapeHtml(s.name)} (${escapeHtml(s.author)}): ⬇ ${s.downloads} · ♥ ${s.likes ?? 0}`);
    }
  }

  return {
    text: lines.join("\n"),
    reply_markup: {
      inline_keyboard: [
        [
          { text: "🔄 Обновить", callback_data: "nav:stats" },
          { text: "◀️ Меню", callback_data: "nav:menu" },
        ],
      ],
    },
  };
}

async function renderCatalogPage(env, page) {
  const perPage = 6;
  const p = Math.max(0, page);
  const [rows, totalRow] = await Promise.all([
    env.DB.prepare(
      "SELECT id, name, author, downloads, likes FROM skins WHERE status = 'approved' ORDER BY COALESCE(approved_at, created_at) DESC LIMIT ? OFFSET ?"
    )
      .bind(perPage, p * perPage)
      .all(),
    env.DB.prepare("SELECT COUNT(*) AS n FROM skins WHERE status = 'approved'").first(),
  ]);
  const total = totalRow?.n ?? 0;
  const pages = Math.max(1, Math.ceil(total / perPage));
  const list = rows.results ?? [];

  if (total === 0) {
    return {
      text: "🎨 <b>Каталог Мастерской</b>\n\nПока нет опубликованных скинов.",
      reply_markup: { inline_keyboard: [[{ text: "◀️ Меню", callback_data: "nav:menu" }]] },
    };
  }

  const lines = [`🎨 <b>Каталог Мастерской</b> (стр. ${p + 1}/${pages}, всего ${total})`, ""];
  const kb = [];
  for (const s of list) {
    lines.push(`• <b>${escapeHtml(s.name)}</b> — ${escapeHtml(s.author)} (⬇ ${s.downloads} · ♥ ${s.likes ?? 0}) · <code>${s.id}</code>`);
    const label = s.name.length > 26 ? `${s.name.slice(0, 25)}…` : s.name;
    kb.push([
      { text: `👁 ${label}`, callback_data: `view:${s.id}` },
      { text: "🗑 Удалить", callback_data: `askdel:${s.id}` },
    ]);
  }
  const nav = [];
  if (p > 0) nav.push({ text: "◀️ Назад", callback_data: `catalog:${p - 1}` });
  if (p + 1 < pages) nav.push({ text: "Вперёд ▶️", callback_data: `catalog:${p + 1}` });
  if (nav.length) kb.push(nav);
  kb.push([{ text: "◀️ Главное меню", callback_data: "nav:menu" }]);

  return { text: lines.join("\n"), reply_markup: { inline_keyboard: kb } };
}

async function sendPendingQueue(env, chatId) {
  const [rows, totalRow] = await Promise.all([
    env.DB.prepare(
      "SELECT id, name, author, description, tags, preview_key, preview_type, package_size, status FROM skins WHERE status = 'pending' ORDER BY created_at ASC LIMIT 10"
    ).all(),
    env.DB.prepare("SELECT COUNT(*) AS n FROM skins WHERE status = 'pending'").first(),
  ]);
  const list = rows.results ?? [];
  const totalPending = totalRow?.n ?? list.length;
  if (list.length === 0) {
    await tgCall(env, "sendMessage", {
      chat_id: chatId,
      text: "✅ Очередь модерации пуста.",
      reply_markup: { inline_keyboard: [[{ text: "◀️ Главное меню", callback_data: "nav:menu" }]] },
    });
    return;
  }
  for (const skin of list) {
    const obj = await env.BUCKET.get(skin.preview_key);
    const bytes = obj ? new Uint8Array(await obj.arrayBuffer()) : null;
    await sendSkinCard(env, skin, bytes, "🎨 <b>Скин на модерацию</b>", pendingKeyboard(skin.id));
  }
  await tgCall(env, "sendMessage", {
    chat_id: chatId,
    parse_mode: "HTML",
    text: `📥 Показано <b>${list.length}</b> из <b>${totalPending}</b> на модерации. Можно одобрить всю очередь разом:`,
    reply_markup: {
      inline_keyboard: [
        [{ text: `✅ Принять все (${totalPending})`, callback_data: "askapproveall:0" }],
        [{ text: "◀️ Главное меню", callback_data: "nav:menu" }],
      ],
    },
  });
}

async function sendOpenReports(env, chatId) {
  const rows = await env.DB.prepare(
    `SELECT r.id AS report_id, r.reason, r.created_at, s.id AS skin_id, s.name, s.author
     FROM reports r LEFT JOIN skins s ON s.id = r.skin_id
     ORDER BY r.created_at ASC LIMIT 10`
  ).all();
  const list = rows.results ?? [];
  if (list.length === 0) {
    await tgCall(env, "sendMessage", {
      chat_id: chatId,
      text: "✅ Открытых жалоб нет.",
      reply_markup: { inline_keyboard: [[{ text: "◀️ Главное меню", callback_data: "nav:menu" }]] },
    });
    return;
  }
  for (const r of list) {
    const title = r.name ? `${escapeHtml(r.name)} (от ${escapeHtml(r.author)})` : "<i>скин уже удалён</i>";
    await tgCall(env, "sendMessage", {
      chat_id: chatId,
      parse_mode: "HTML",
      text: [
        "🚩 <b>Жалоба на скин</b>",
        "",
        `<b>Скин:</b> ${title}`,
        `<b>ID:</b> <code>${escapeHtml(r.skin_id)}</code>`,
        `<b>Причина:</b> ${escapeHtml(r.reason)}`,
      ].join("\n"),
      reply_markup: {
        inline_keyboard: [
          [
            ...(r.name ? [{ text: "👁 Превью", callback_data: `view:${r.skin_id}` }] : []),
            ...(r.name ? [{ text: "🗑 Удалить скин", callback_data: `askdel:${r.skin_id}` }] : []),
            { text: "👌 Закрыть", callback_data: `dismiss:${r.report_id}` },
          ],
        ],
      },
    });
  }
}

async function handleHealth(env) {
  const c = await getCounts(env);
  return json({ ok: true, approved: c.approved, pending: c.pending, installs: c.installs });
}

async function handlePing(request, env) {
  const ip = request.headers.get("CF-Connecting-IP") ?? "unknown";
  if (!(await checkRateLimit(env, `ping:${ip}`, PING_LIMIT_PER_HOUR))) {
    return json({ ok: true });
  }
  let body;
  try {
    body = await request.json();
  } catch {
    return json({ error: "Invalid JSON" }, 400);
  }
  const installId = String(body?.install_id ?? "").trim().toLowerCase();
  if (!/^[a-f0-9]{16,64}$/.test(installId)) {
    return json({ error: "Invalid install_id" }, 400);
  }
  const version = cleanText(body?.version, 24);
  const lang = cleanText(body?.lang, 16);
  const now = nowSec();
  await env.DB.prepare(
    `INSERT INTO installs (install_id, first_seen, last_seen, version, lang)
     VALUES (?, ?, ?, ?, ?)
     ON CONFLICT(install_id) DO UPDATE SET last_seen = excluded.last_seen, version = excluded.version, lang = excluded.lang`
  )
    .bind(installId, now, now, version, lang)
    .run();
  const row = await env.DB.prepare("SELECT COUNT(*) AS n FROM skins WHERE status = 'approved'").first();
  return json({ ok: true, approved: row?.n ?? 0 });
}

async function handleLike(request, env) {
  const ip = request.headers.get("CF-Connecting-IP") ?? "unknown";
  if (!(await checkRateLimit(env, `like:${ip}`, LIKE_LIMIT_PER_HOUR))) {
    return json({ error: "Too many requests" }, 429);
  }
  let body;
  try {
    body = await request.json();
  } catch {
    return json({ error: "Invalid JSON" }, 400);
  }
  const skinId = cleanText(body?.skin_id, 32);
  const installId = String(body?.install_id ?? "").trim().toLowerCase();
  const like = Boolean(body?.like);
  if (!skinId || !/^[a-f0-9]{16,64}$/.test(installId)) {
    return json({ error: "Invalid parameters" }, 400);
  }
  const skin = await env.DB.prepare("SELECT id FROM skins WHERE id = ? AND status = 'approved'").bind(skinId).first();
  if (!skin) return json({ error: "Skin not found" }, 404);

  if (like) {
    await env.DB.prepare("INSERT OR IGNORE INTO skin_likes (skin_id, install_id, created_at) VALUES (?, ?, ?)")
      .bind(skinId, installId, nowSec())
      .run();
  } else {
    await env.DB.prepare("DELETE FROM skin_likes WHERE skin_id = ? AND install_id = ?")
      .bind(skinId, installId)
      .run();
  }
  const countRow = await env.DB.prepare("SELECT COUNT(*) AS n FROM skin_likes WHERE skin_id = ?").bind(skinId).first();
  const likes = countRow?.n ?? 0;
  await env.DB.prepare("UPDATE skins SET likes = ? WHERE id = ?").bind(likes, skinId).run();
  return json({ ok: true, likes, liked: like });
}

async function handleListSkins(request, env) {
  const url = new URL(request.url);
  const q = cleanText(url.searchParams.get("q") ?? "", 80);
  const sortParam = url.searchParams.get("sort");
  const limit = Math.min(250, Math.max(1, Number.parseInt(url.searchParams.get("limit") ?? "50", 10) || 50));
  const offset = Math.max(0, Number.parseInt(url.searchParams.get("offset") ?? "0", 10) || 0);
  const orderBy =
    sortParam === "popular"
      ? "downloads DESC, likes DESC, approved_at DESC"
      : sortParam === "liked"
      ? "likes DESC, downloads DESC, approved_at DESC"
      : "COALESCE(approved_at, created_at) DESC";

  let list;
  let total;
  if (q) {
    // Full Unicode case-insensitive match (SQLite LIKE/LOWER is ASCII-only, so Cyrillic would miss)
    const rows = await env.DB.prepare(
      `SELECT id, name, author, description, tags, colors_json, package_size, package_sha256, downloads, likes, COALESCE(approved_at, created_at) AS ts FROM skins WHERE status = 'approved' ORDER BY ${orderBy} LIMIT 1000`
    ).all();
    const needle = q.toLocaleLowerCase();
    const matched = (rows.results ?? []).filter((r) =>
      `${r.name}\n${r.author}\n${r.tags}\n${r.description}`.toLocaleLowerCase().includes(needle)
    );
    total = matched.length;
    list = matched.slice(offset, offset + limit);
  } else {
    const [rows, totalRow] = await Promise.all([
      env.DB.prepare(
        `SELECT id, name, author, description, tags, colors_json, package_size, package_sha256, downloads, likes, COALESCE(approved_at, created_at) AS ts FROM skins WHERE status = 'approved' ORDER BY ${orderBy} LIMIT ? OFFSET ?`
      )
        .bind(limit, offset)
        .all(),
      env.DB.prepare("SELECT COUNT(*) AS n FROM skins WHERE status = 'approved'").first(),
    ]);
    list = rows.results ?? [];
    total = totalRow?.n ?? list.length;
  }

  const origin = url.origin;
  const skins = list.map((r) => {
    let colors = [];
    try {
      colors = JSON.parse(r.colors_json || "[]");
    } catch {
      colors = [];
    }
    const ver = String(r.package_sha256 || "").slice(0, 8);
    const qv = ver ? `?v=${ver}` : "";
    return {
      id: r.id,
      name: r.name,
      author: r.author,
      description: r.description,
      tags: r.tags,
      colors,
      preview_url: `${origin}/files/preview/${r.id}${qv}`,
      download_url: `${origin}/files/skin/${r.id}.skinlab${qv}`,
      size: r.package_size,
      sha256: r.package_sha256,
      downloads: r.downloads,
      likes: r.likes ?? 0,
      created_at: r.ts,
    };
  });

  return json({ skins, total }, 200, { "Cache-Control": "no-store" });
}

async function handlePreviewFile(id, env) {
  const row = await env.DB.prepare("SELECT preview_key, preview_type FROM skins WHERE id = ? AND status = 'approved'")
    .bind(id)
    .first();
  if (!row) return json({ error: "Not found" }, 404);
  const obj = await env.BUCKET.get(row.preview_key);
  if (!obj) return json({ error: "Not found" }, 404);
  return new Response(obj.body, {
    headers: {
      ...CORS,
      "Content-Type": row.preview_type || "image/jpeg",
      "Cache-Control": "public, max-age=31536000, immutable",
      ETag: obj.httpEtag,
    },
  });
}

async function handleSkinFile(id, env, ctx) {
  const row = await env.DB.prepare("SELECT package_key FROM skins WHERE id = ? AND status = 'approved'")
    .bind(id)
    .first();
  if (!row) return json({ error: "Not found" }, 404);
  const obj = await env.BUCKET.get(row.package_key);
  if (!obj) return json({ error: "Not found" }, 404);
  ctx.waitUntil(
    env.DB.prepare("UPDATE skins SET downloads = downloads + 1 WHERE id = ?").bind(id).run().catch(() => {})
  );
  return new Response(obj.body, {
    headers: {
      ...CORS,
      "Content-Type": "application/octet-stream",
      "Content-Disposition": `attachment; filename="${id}.skinlab"`,
      "Cache-Control": "public, max-age=31536000, immutable",
      ETag: obj.httpEtag,
    },
  });
}

async function handleUpload(request, env) {
  const cl = Number.parseInt(request.headers.get("Content-Length") ?? "0", 10);
  if (cl > MAX_MULTIPART_BYTES) {
    return json({ error: "File is too large (max 12 MB)" }, 413);
  }
  const ip = request.headers.get("CF-Connecting-IP") ?? "unknown";
  if (!(await checkRateLimit(env, `upload:${ip}`, UPLOAD_LIMIT_PER_HOUR))) {
    return json({ error: "Too many uploads, try again later" }, 429);
  }

  let form;
  try {
    form = await request.formData();
  } catch {
    return json({ error: "Invalid multipart form" }, 400);
  }

  const name = cleanText(form.get("name"), 60);
  const author = cleanText(form.get("author"), 40);
  const description = cleanText(form.get("description"), 300);
  const tags = cleanText(form.get("tags"), 120);
  const colors = sanitizeColors(form.get("colors"));
  const pkgFile = form.get("package");
  const prevFile = form.get("preview");

  if (!name) return json({ error: "Skin name is required" }, 400);
  if (!author) return json({ error: "Author name is required" }, 400);
  if (!(pkgFile instanceof File)) return json({ error: "Missing .skinlab package" }, 400);
  if (!(prevFile instanceof File)) return json({ error: "Missing preview image" }, 400);
  if (pkgFile.size < 22 || pkgFile.size > MAX_PACKAGE_BYTES) {
    return json({ error: "Package size must be under 12 MB" }, 400);
  }
  if (prevFile.size < 32 || prevFile.size > MAX_PREVIEW_BYTES) {
    return json({ error: "Preview image must be under 2 MB" }, 400);
  }

  const [pkgBuf, prevBuf] = await Promise.all([pkgFile.arrayBuffer(), prevFile.arrayBuffer()]);
  const pkgBytes = new Uint8Array(pkgBuf);
  const prevBytes = new Uint8Array(prevBuf);
  if (!isZip(pkgBytes)) {
    return json({ error: "Package must be a valid .skinlab archive" }, 400);
  }
  const imgInfo = detectImage(prevBytes);
  if (!imgInfo) {
    return json({ error: "Preview must be a valid JPEG, PNG, or WebP image" }, 400);
  }

  const id = randomId(6);
  const ownerToken = randomId(32);
  const ownerTokenHash = await sha256HexStr(ownerToken);
  const packageKey = `skins/${id}.skinlab`;
  const previewKey = `previews/${id}.${imgInfo.ext}`;
  const packageSha256 = await sha256Hex(pkgBuf);
  const createdAt = nowSec();

  await Promise.all([
    env.BUCKET.put(packageKey, pkgBuf, { httpMetadata: { contentType: "application/octet-stream" } }),
    env.BUCKET.put(previewKey, prevBuf, { httpMetadata: { contentType: imgInfo.mime } }),
  ]);

  const skin = {
    id,
    name,
    author,
    description,
    tags,
    colors_json: JSON.stringify(colors),
    preview_key: previewKey,
    preview_type: imgInfo.mime,
    package_key: packageKey,
    package_size: pkgBytes.byteLength,
    package_sha256: packageSha256,
    owner_token_hash: ownerTokenHash,
    status: "pending",
    created_at: createdAt,
  };

  try {
    await env.DB.prepare(
      `INSERT INTO skins (id, name, author, description, tags, colors_json, preview_key, preview_type, package_key, package_size, package_sha256, owner_token_hash, status, created_at)
       VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'pending', ?)`
    )
      .bind(
        skin.id,
        skin.name,
        skin.author,
        skin.description,
        skin.tags,
        skin.colors_json,
        skin.preview_key,
        skin.preview_type,
        skin.package_key,
        skin.package_size,
        skin.package_sha256,
        skin.owner_token_hash,
        skin.created_at
      )
      .run();
  } catch (e) {
    await Promise.allSettled([env.BUCKET.delete(packageKey), env.BUCKET.delete(previewKey)]);
    throw e;
  }

  const tgMsgId = await sendSkinCard(env, skin, prevBytes, "🎨 <b>Новый скин на модерацию</b>", pendingKeyboard(skin.id));
  if (tgMsgId) {
    await env.DB.prepare("UPDATE skins SET tg_message_id = ? WHERE id = ?").bind(tgMsgId, id).run();
  }

  console.log(JSON.stringify({ event: "skin_uploaded", id, name, author, size: skin.package_size, tgNotified: Boolean(tgMsgId) }));
  return json({ ok: true, id, status: "pending", owner_token: ownerToken }, 201);
}

async function verifySkinOwner(env, skinId, ownerToken) {
  if (!skinId || !/^[a-f0-9]{32,128}$/.test(ownerToken)) {
    return { error: json({ error: "Invalid parameters" }, 400) };
  }
  const skin = await env.DB.prepare(
    "SELECT id, name, author, description, tags, owner_token_hash, status FROM skins WHERE id = ?"
  )
    .bind(skinId)
    .first();
  if (!skin) return { error: json({ error: "Skin not found" }, 404) };
  if (!skin.owner_token_hash) return { error: json({ error: "Forbidden" }, 403) };
  const gotHash = await sha256HexStr(ownerToken);
  if (!(await timingSafeEqualStr(gotHash, skin.owner_token_hash))) {
    return { error: json({ error: "Forbidden" }, 403) };
  }
  return { skin };
}

async function handleAuthorUpdatePackage(request, env) {
  const cl = Number.parseInt(request.headers.get("Content-Length") ?? "0", 10);
  if (cl > MAX_MULTIPART_BYTES) {
    return json({ error: "File is too large (max 12 MB)" }, 413);
  }
  const ip = request.headers.get("CF-Connecting-IP") ?? "unknown";
  if (!(await checkRateLimit(env, `edit:${ip}`, EDIT_LIMIT_PER_HOUR))) {
    return json({ error: "Too many edits, try again later" }, 429);
  }
  let form;
  try {
    form = await request.formData();
  } catch {
    return json({ error: "Invalid multipart form" }, 400);
  }
  const skinId = cleanText(form.get("skin_id"), 32);
  const ownerToken = String(form.get("owner_token") ?? "").trim().toLowerCase();
  const auth = await verifySkinOwner(env, skinId, ownerToken);
  if (auth.error) return auth.error;
  const { skin } = auth;

  const pkgFile = form.get("package");
  const prevFile = form.get("preview");
  if (!(pkgFile instanceof File) || !(prevFile instanceof File)) {
    return json({ error: "Missing package or preview" }, 400);
  }
  if (pkgFile.size < 22 || pkgFile.size > MAX_PACKAGE_BYTES) {
    return json({ error: "Package size must be under 12 MB" }, 400);
  }
  if (prevFile.size < 32 || prevFile.size > MAX_PREVIEW_BYTES) {
    return json({ error: "Preview image must be under 2 MB" }, 400);
  }
  const [pkgBuf, prevBuf] = await Promise.all([pkgFile.arrayBuffer(), prevFile.arrayBuffer()]);
  const pkgBytes = new Uint8Array(pkgBuf);
  const prevBytes = new Uint8Array(prevBuf);
  if (!isZip(pkgBytes)) return json({ error: "Package must be a valid .skinlab archive" }, 400);
  const imgInfo = detectImage(prevBytes);
  if (!imgInfo) return json({ error: "Preview must be a valid JPEG, PNG, or WebP image" }, 400);

  const packageKey = `skins/${skin.id}.skinlab`;
  const previewKey = `previews/${skin.id}.${imgInfo.ext}`;
  const packageSha256 = await sha256Hex(pkgBuf);
  const colors = sanitizeColors(form.get("colors"));
  const description = form.has("description") ? cleanText(form.get("description"), 300) : skin.description;

  await Promise.all([
    env.BUCKET.put(packageKey, pkgBuf, { httpMetadata: { contentType: "application/octet-stream" } }),
    env.BUCKET.put(previewKey, prevBuf, { httpMetadata: { contentType: imgInfo.mime } }),
  ]);

  await env.DB.prepare(
    "UPDATE skins SET description = ?, colors_json = ?, preview_key = ?, preview_type = ?, package_key = ?, package_size = ?, package_sha256 = ? WHERE id = ?"
  )
    .bind(description, JSON.stringify(colors), previewKey, imgInfo.mime, packageKey, pkgBytes.byteLength, packageSha256, skin.id)
    .run();

  return json({ ok: true, id: skin.id, sha256: packageSha256, size: pkgBytes.byteLength });
}

async function handleAuthorEdit(request, env, ctx) {
  const ip = request.headers.get("CF-Connecting-IP") ?? "unknown";
  if (!(await checkRateLimit(env, `edit:${ip}`, EDIT_LIMIT_PER_HOUR))) {
    return json({ error: "Too many edits, try again later" }, 429);
  }
  let body;
  try {
    body = await request.json();
  } catch {
    return json({ error: "Invalid JSON" }, 400);
  }
  const skinId = cleanText(body?.skin_id, 32);
  const ownerToken = String(body?.owner_token ?? "").trim().toLowerCase();
  const name = cleanText(body?.name, 60);
  const description = cleanText(body?.description, 300);
  const tags = cleanText(body?.tags, 120);
  if (!name) return json({ error: "Skin name is required" }, 400);

  const auth = await verifySkinOwner(env, skinId, ownerToken);
  if (auth.error) return auth.error;
  const { skin } = auth;

  await env.DB.prepare("UPDATE skins SET name = ?, description = ?, tags = ? WHERE id = ?")
    .bind(name, description, tags, skin.id)
    .run();

  const adminId = String(env.TG_ADMIN_ID ?? "").trim();
  if (adminId) {
    const lines = [
      "✏️ <b>Автор отредактировал скин</b>",
      "",
      `<b>ID:</b> <code>${escapeHtml(skin.id)}</code> · от ${escapeHtml(skin.author)}`,
      `<b>Название:</b> ${escapeHtml(name)}`,
    ];
    if (description) lines.push(`<b>Описание:</b> ${escapeHtml(description)}`);
    if (tags) lines.push(`<b>Теги:</b> ${escapeHtml(tags)}`);
    ctx.waitUntil(
      tgCall(env, "sendMessage", {
        chat_id: adminId,
        parse_mode: "HTML",
        text: lines.join("\n"),
        reply_markup: {
          inline_keyboard: [
            [
              { text: "👁 Превью", callback_data: `view:${skin.id}` },
              { text: "🗑 Удалить скин", callback_data: `askdel:${skin.id}` },
            ],
          ],
        },
      }).catch(() => {})
    );
  }

  console.log(JSON.stringify({ event: "skin_edited", id: skin.id, author: skin.author }));
  return json({ ok: true, skin: { id: skin.id, name, description, tags } });
}

async function handleAuthorDelete(request, env, ctx) {
  const ip = request.headers.get("CF-Connecting-IP") ?? "unknown";
  if (!(await checkRateLimit(env, `delete:${ip}`, DELETE_LIMIT_PER_HOUR))) {
    return json({ error: "Too many delete requests, try again later" }, 429);
  }
  let body;
  try {
    body = await request.json();
  } catch {
    return json({ error: "Invalid JSON" }, 400);
  }
  const skinId = cleanText(body?.skin_id, 32);
  const ownerToken = String(body?.owner_token ?? "").trim().toLowerCase();

  const auth = await verifySkinOwner(env, skinId, ownerToken);
  if (auth.error) return auth.error;
  const { skin } = auth;

  await deleteSkinEverywhere(env, skin.id);

  const adminId = String(env.TG_ADMIN_ID ?? "").trim();
  if (adminId) {
    ctx.waitUntil(
      tgCall(env, "sendMessage", {
        chat_id: adminId,
        parse_mode: "HTML",
        text: `🗑 <b>Автор удалил свой скин</b>\n\n<b>${escapeHtml(skin.name)}</b> (от ${escapeHtml(skin.author)}, <code>${escapeHtml(skin.id)}</code>)`,
      }).catch(() => {})
    );
  }

  console.log(JSON.stringify({ event: "skin_deleted_by_author", id: skin.id, author: skin.author }));
  return json({ ok: true });
}

async function handleReport(request, env) {
  const ip = request.headers.get("CF-Connecting-IP") ?? "unknown";
  if (!(await checkRateLimit(env, `report:${ip}`, REPORT_LIMIT_PER_HOUR))) {
    return json({ error: "Too many reports, try again later" }, 429);
  }
  let body;
  try {
    body = await request.json();
  } catch {
    return json({ error: "Invalid JSON" }, 400);
  }
  const skinId = cleanText(body?.skin_id, 32);
  const reason = cleanText(body?.reason, 300);
  if (!skinId || !reason) return json({ error: "skin_id and reason are required" }, 400);

  const skin = await env.DB.prepare("SELECT id, name, author FROM skins WHERE id = ? AND status = 'approved'")
    .bind(skinId)
    .first();
  if (!skin) return json({ error: "Skin not found" }, 404);

  const reportId = randomId(6);
  await env.DB.prepare("INSERT INTO reports (id, skin_id, reason, created_at) VALUES (?, ?, ?, ?)")
    .bind(reportId, skin.id, reason, nowSec())
    .run();

  const adminId = String(env.TG_ADMIN_ID ?? "").trim();
  if (adminId) {
    await tgCall(env, "sendMessage", {
      chat_id: adminId,
      parse_mode: "HTML",
      text: [
        "🚩 <b>Жалоба на скин</b>",
        "",
        `<b>Скин:</b> ${escapeHtml(skin.name)} (от ${escapeHtml(skin.author)})`,
        `<b>ID:</b> <code>${escapeHtml(skin.id)}</code>`,
        `<b>Причина:</b> ${escapeHtml(reason)}`,
      ].join("\n"),
      reply_markup: {
        inline_keyboard: [
          [
            { text: "👁 Превью", callback_data: `view:${skin.id}` },
            { text: "🗑 Удалить скин", callback_data: `askdel:${skin.id}` },
            { text: "👌 Оставить", callback_data: `dismiss:${reportId}` },
          ],
        ],
      },
    });
  }

  return json({ ok: true });
}

async function handleTgWebhook(request, env) {
  const token = request.headers.get("X-Telegram-Bot-Api-Secret-Token") ?? "";
  if (!env.TG_WEBHOOK_SECRET || !(await timingSafeEqualStr(token, env.TG_WEBHOOK_SECRET))) {
    return json({ error: "Unauthorized" }, 401);
  }
  let update;
  try {
    update = await request.json();
  } catch {
    return json({ ok: true });
  }

  if (update.callback_query) {
    const cb = update.callback_query;
    const chatId = cb.message?.chat?.id;
    const fromId = cb.from?.id;
    if (!isAdmin(fromId, chatId, env)) {
      return json({ ok: true });
    }
    const data = String(cb.data ?? "");
    const [action, targetId] = data.split(":");
    const msgId = cb.message?.message_id;
    const isPhoto = Boolean(cb.message?.photo);
    const oldText = cb.message?.caption ?? cb.message?.text ?? "";

    const answer = (text = "") =>
      tgCall(env, "answerCallbackQuery", text ? { callback_query_id: cb.id, text } : { callback_query_id: cb.id });

    const editScreen = async (screen) => {
      if (!msgId || isPhoto) {
        await tgCall(env, "sendMessage", { chat_id: chatId, parse_mode: "HTML", ...screen });
      } else {
        await tgCall(env, "editMessageText", {
          chat_id: chatId,
          message_id: msgId,
          parse_mode: "HTML",
          ...screen,
        });
      }
    };

    const editNotice = async (suffix, replyMarkup = { inline_keyboard: [] }) => {
      if (!msgId) return;
      const updated = `${escapeHtml(oldText.slice(0, 900))}\n\n${suffix}`;
      if (isPhoto) {
        await tgCall(env, "editMessageCaption", {
          chat_id: chatId,
          message_id: msgId,
          caption: updated,
          parse_mode: "HTML",
          reply_markup: replyMarkup,
        });
      } else {
        await tgCall(env, "editMessageText", {
          chat_id: chatId,
          message_id: msgId,
          text: updated,
          parse_mode: "HTML",
          reply_markup: replyMarkup,
        });
      }
    };

    if (action === "nav") {
      await answer();
      if (targetId === "menu") {
        await editScreen(await renderAdminMenu(env));
      } else if (targetId === "stats") {
        await editScreen(await renderStats(env));
      } else if (targetId === "pending") {
        await sendPendingQueue(env, chatId);
      } else if (targetId === "reports") {
        await sendOpenReports(env, chatId);
      }
    } else if (action === "catalog") {
      await answer();
      const page = Number.parseInt(targetId ?? "0", 10) || 0;
      await editScreen(await renderCatalogPage(env, page));
    } else if (action === "view" && targetId) {
      await answer();
      const skin = await env.DB.prepare(
        "SELECT id, name, author, description, tags, preview_key, preview_type, package_size, status, downloads, likes FROM skins WHERE id = ?"
      )
        .bind(targetId)
        .first();
      if (!skin) {
        await tgCall(env, "sendMessage", { chat_id: chatId, text: "Скин уже удалён." });
      } else {
        const obj = await env.BUCKET.get(skin.preview_key);
        const bytes = obj ? new Uint8Array(await obj.arrayBuffer()) : null;
        const heading = skin.status === "pending" ? "🎨 <b>Скин на модерации</b>" : "🎨 <b>Скин в каталоге</b>";
        const kb = skin.status === "pending" ? pendingKeyboard(skin.id) : approvedKeyboard(skin.id);
        await sendSkinCard(env, skin, bytes, heading, kb);
      }
    } else if (action === "approve" && targetId) {
      const res = await env.DB.prepare(
        "UPDATE skins SET status = 'approved', approved_at = ? WHERE id = ? AND status = 'pending'"
      )
        .bind(nowSec(), targetId)
        .run();
      const changed = (res.meta?.changes ?? 0) > 0;
      await answer(changed ? "✅ Скин опубликован!" : "Уже обработано");
      if (changed) {
        await editNotice("✅ <b>Одобрено и опубликовано</b>", approvedKeyboard(targetId));
      }
    } else if (action === "askapproveall") {
      const row = await env.DB.prepare("SELECT COUNT(*) AS n FROM skins WHERE status = 'pending'").first();
      const n = row?.n ?? 0;
      if (n === 0) {
        await answer("Очередь модерации пуста");
      } else {
        await answer();
        await tgCall(env, "sendMessage", {
          chat_id: chatId,
          parse_mode: "HTML",
          text: `⚠️ Одобрить и опубликовать сразу все <b>${n}</b> скинов из очереди модерации?`,
          reply_markup: {
            inline_keyboard: [
              [
                { text: `✅ Да, принять все (${n})`, callback_data: "approveall:0" },
                { text: "Отмена", callback_data: "cancel:0" },
              ],
            ],
          },
        });
      }
    } else if (action === "approveall") {
      const res = await env.DB.prepare(
        "UPDATE skins SET status = 'approved', approved_at = ? WHERE status = 'pending'"
      )
        .bind(nowSec())
        .run();
      const changed = res.meta?.changes ?? 0;
      await answer(changed > 0 ? `✅ Одобрено: ${changed}` : "Очередь уже пуста");
      await editNotice(
        changed > 0
          ? `✅ <b>Одобрено и опубликовано скинов: ${changed}</b>`
          : "✅ Очередь модерации уже пуста.",
        { inline_keyboard: [[{ text: "◀️ Главное меню", callback_data: "nav:menu" }]] }
      );
    } else if (action === "reject" && targetId) {
      const removed = await deleteSkinEverywhere(env, targetId);
      await answer(removed ? "❌ Отклонено и удалено" : "Уже удалено");
      await editNotice("❌ <b>Отклонено и удалено</b>");
    } else if (action === "askdel" && targetId) {
      await answer();
      const skin = await env.DB.prepare("SELECT id, name, author FROM skins WHERE id = ?").bind(targetId).first();
      if (!skin) {
        await tgCall(env, "sendMessage", { chat_id: chatId, text: "Скин уже удалён." });
      } else {
        await tgCall(env, "sendMessage", {
          chat_id: chatId,
          parse_mode: "HTML",
          text: `⚠️ Точно удалить скин <b>${escapeHtml(skin.name)}</b> (от ${escapeHtml(skin.author)}, <code>${skin.id}</code>) из Мастерской и R2?`,
          reply_markup: {
            inline_keyboard: [
              [
                { text: "🗑 Да, удалить", callback_data: `delete:${skin.id}` },
                { text: "Отмена", callback_data: "cancel:0" },
              ],
            ],
          },
        });
      }
    } else if (action === "delete" && targetId) {
      const removed = await deleteSkinEverywhere(env, targetId);
      await answer(removed ? "🗑 Скин удалён" : "Уже удалено");
      await editNotice("🗑 <b>Удалено из Мастерской и R2</b>");
    } else if (action === "cancel") {
      await answer("Отменено");
      await editNotice("Отменено.");
    } else if (action === "dismiss" && targetId) {
      await env.DB.prepare("DELETE FROM reports WHERE id = ?").bind(targetId).run();
      await answer("👌 Жалоба закрыта");
      await editNotice("👌 <b>Жалоба закрыта, скин оставлен</b>");
    } else {
      await answer();
    }
    return json({ ok: true });
  }

  if (update.message) {
    const msg = update.message;
    const chatId = msg.chat?.id;
    const fromId = msg.from?.id;
    if (!isAdmin(fromId, chatId, env)) {
      return json({ ok: true });
    }
    const text = String(msg.text ?? "").trim();
    const send = (screen) => tgCall(env, "sendMessage", { chat_id: chatId, parse_mode: "HTML", ...screen });

    if (text === "/start" || text === "/menu" || text === "/help") {
      await send(await renderAdminMenu(env));
    } else if (text === "/stats") {
      await send(await renderStats(env));
    } else if (text === "/pending") {
      await sendPendingQueue(env, chatId);
    } else if (text === "/approveall") {
      const row = await env.DB.prepare("SELECT COUNT(*) AS n FROM skins WHERE status = 'pending'").first();
      const n = row?.n ?? 0;
      if (n === 0) {
        await send({ text: "✅ Очередь модерации пуста." });
      } else {
        await send({
          text: `⚠️ Одобрить и опубликовать сразу все <b>${n}</b> скинов из очереди модерации?`,
          reply_markup: {
            inline_keyboard: [
              [
                { text: `✅ Да, принять все (${n})`, callback_data: "approveall:0" },
                { text: "Отмена", callback_data: "cancel:0" },
              ],
            ],
          },
        });
      }
    } else if (text === "/reports") {
      await sendOpenReports(env, chatId);
    } else if (text === "/list") {
      await send(await renderCatalogPage(env, 0));
    } else if (text.startsWith("/find")) {
      const q = cleanText(text.slice(5), 80);
      if (!q) {
        await send({ text: "Использование: <code>/find название, автор или ID</code>" });
      } else {
        const rows = await env.DB.prepare(
          "SELECT id, name, author, tags, description, downloads, likes, status FROM skins ORDER BY created_at DESC LIMIT 1000"
        ).all();
        const needle = q.toLocaleLowerCase();
        const matched = (rows.results ?? [])
          .filter((r) => `${r.id}\n${r.name}\n${r.author}\n${r.tags}\n${r.description}`.toLocaleLowerCase().includes(needle))
          .slice(0, 10);
        if (matched.length === 0) {
          await send({ text: `По запросу «${escapeHtml(q)}» ничего не найдено.` });
        } else {
          const lines = [`🔎 <b>Найдено (${matched.length}):</b>`, ""];
          const kb = [];
          for (const s of matched) {
            const badge = s.status === "approved" ? "✅" : "⏳";
            lines.push(`${badge} <b>${escapeHtml(s.name)}</b> — ${escapeHtml(s.author)} (⬇ ${s.downloads} · ♥ ${s.likes ?? 0}) · <code>${s.id}</code>`);
            const label = s.name.length > 26 ? `${s.name.slice(0, 25)}…` : s.name;
            kb.push([
              { text: `👁 ${label}`, callback_data: `view:${s.id}` },
              { text: "🗑 Удалить", callback_data: `askdel:${s.id}` },
            ]);
          }
          kb.push([{ text: "◀️ Главное меню", callback_data: "nav:menu" }]);
          await send({ text: lines.join("\n"), reply_markup: { inline_keyboard: kb } });
        }
      }
    } else if (text.startsWith("/delete")) {
      const id = text.split(/\s+/)[1]?.trim();
      if (!id) {
        await send({ text: "Использование: <code>/delete id</code>" });
      } else {
        const removed = await deleteSkinEverywhere(env, id);
        if (removed) {
          await send({ text: `🗑 Удалён скин <b>${escapeHtml(removed.name)}</b> (<code>${escapeHtml(id)}</code>).` });
        } else {
          await send({ text: `Скин <code>${escapeHtml(id)}</code> не найден.` });
        }
      }
    }
  }

  return json({ ok: true });
}

export default {
  async fetch(request, env, ctx) {
    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS });
    }
    const url = new URL(request.url);
    const path = url.pathname;
    try {
      if (request.method === "GET" && path === "/api/health") {
        return await handleHealth(env);
      }
      if (request.method === "POST" && path === "/api/ping") {
        return await handlePing(request, env);
      }
      if (request.method === "POST" && path === "/api/like") {
        return await handleLike(request, env);
      }
      if (request.method === "GET" && path === "/api/skins") {
        return await handleListSkins(request, env);
      }
      if (request.method === "POST" && path === "/api/upload") {
        return await handleUpload(request, env);
      }
      if (request.method === "POST" && path === "/api/skin/edit") {
        return await handleAuthorEdit(request, env, ctx);
      }
      if (request.method === "POST" && path === "/api/skin/update") {
        return await handleAuthorUpdatePackage(request, env);
      }
      if (request.method === "POST" && path === "/api/skin/delete") {
        return await handleAuthorDelete(request, env, ctx);
      }
      if (request.method === "POST" && path === "/api/report") {
        return await handleReport(request, env);
      }
      if (request.method === "POST" && path === "/api/tg/webhook") {
        return await handleTgWebhook(request, env);
      }
      const prevMatch = request.method === "GET" && path.match(/^\/files\/preview\/([a-f0-9]{6,32})$/);
      if (prevMatch) {
        return await handlePreviewFile(prevMatch[1], env);
      }
      const skinMatch = request.method === "GET" && path.match(/^\/files\/skin\/([a-f0-9]{6,32})\.skinlab$/);
      if (skinMatch) {
        return await handleSkinFile(skinMatch[1], env, ctx);
      }
      return json({ error: "Not found" }, 404);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      console.error(JSON.stringify({ event: "unhandled_error", path, method: request.method, error: message }));
      return json({ error: "Internal server error" }, 500);
    }
  },
};
