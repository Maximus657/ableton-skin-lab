<div align="center">

<br>

<img src="docs/icon.png" width="108" height="108" alt="Ableton Skin Lab">

# Ableton Skin Lab

**Свои картинки и цветовые темы под обложки прямо в Ableton Live.**<br>
*Арт в каждой панели, живой Bayer-дизеринг интерфейс, встроенная Мастерская и локальный AI API / MCP.*

<br>

[![Скачать AbletonSkinLab.exe](https://img.shields.io/badge/%E2%AC%87%20%D0%A1%D0%BA%D0%B0%D1%87%D0%B0%D1%82%D1%8C%20AbletonSkinLab.exe-f4f3ef?style=for-the-badge&logoColor=09090c)](https://github.com/Maximus657/ableton-skin-lab/releases/latest/download/AbletonSkinLab.exe)

<br>

[![Версия](https://img.shields.io/github/v/release/Maximus657/ableton-skin-lab?style=flat-square&label=%D0%B2%D0%B5%D1%80%D1%81%D0%B8%D1%8F&labelColor=0b0b0f&color=b47cff)](https://github.com/Maximus657/ableton-skin-lab/releases/latest)
![Windows](https://img.shields.io/badge/Windows-10%20%C2%B7%2011-0b0b0f?style=flat-square&labelColor=0b0b0f&color=242430)
![Ableton Live](https://img.shields.io/badge/Ableton%20Live-12%20%C2%B7%2013-0b0b0f?style=flat-square&labelColor=0b0b0f&color=242430)
![AI API + MCP](https://img.shields.io/badge/Local%20AI%20API-REST%20%2B%20MCP-b8ff59?style=flat-square&labelColor=0b0b0f)
[![MIT](https://img.shields.io/badge/%D0%BB%D0%B8%D1%86%D0%B5%D0%BD%D0%B7%D0%B8%D1%8F-MIT-0b0b0f?style=flat-square&labelColor=0b0b0f&color=242430)](LICENSE)

<br>

[English](README.md) · **Русский** · [Сайт](https://maximus657.github.io/ableton-skin-lab/)

<br>

</div>

<p align="center">
  <img src="docs/screenshots/v144-editor-ru.jpg" alt="Редактор Ableton Skin Lab v1.4.4">
</p>

<p align="center">
  <sub><code>v1.4.4</code> — сверху твой текущий скин, снизу полка «Мои скины / Мастерская» с поиском.</sub>
</p>

---

### `01` — Живой редактор и арт в каждой панели

Добавляй картинки за **Браузер**, **Аранжировку**, **Дорожки и микшер**, **Устройства**, **Справку** или на **Всё окно**. Live остаётся полностью кликабельным: картинки рисуются только на пустом фоне панелей — клипы, сетка, автоматизация, ручки и текст всегда сверху.

- **Гибкая расстановка** — заполнение панели, показ целиком с размытыми краями или наклейка в любом месте; перетаскивание мышью, размер за уголки и колёсиком, размытие, яркость, прозрачность, поворот и отражение.
- **Лайн-арт и тёмный арт** — *«Только линии, без бумаги»* убирает белую бумагу у скетчей и манги; *«Растворить чёрный фон»* растворяет тёмный арт в панелях Live.
- **Цвета под твои обложки** — авто-подбор гармоничной палитры (`Кнопки`, `Клипы`, `Оттенок`, `Окраска`, `Затемнение`, `Насыщенность`) прямо с прикреплённых картинок + тёмная кайма вокруг текста Live.
- **Динамический Void-интерфейс** — сам редактор оживает цветами твоих обложек: за превью и полупрозрачным стеклом инспектора плавно течёт **Bayer 4×4 пиксельная световая волна**, с мгновенным ресайзом окна и минимальной нагрузкой на систему.

| | |
|:-:|:-:|
| ![Фиолетовый манга-скин в Ableton Live](docs/screenshots/purple.webp) | ![Розовый скин в Ableton Live](docs/screenshots/pink.webp) |

<p align="center">
  <sub>Живой Ableton Live со скинами из Ableton Skin Lab — клипы, индикаторы, текст и ручки полностью читаемы и кликабельны.</sub>
</p>

---

### `02` — Встроенная Мастерская скинов

Смотри, ставь скины от других музыкантов в один клик или делись своим пресетом прямо из редактора.

<p align="center">
  <img src="docs/screenshots/v143-workshop-ru.jpg" alt="Мастерская скинов Ableton Skin Lab">
</p>

- **Полные необрезанные превью** — каждая карточка показывает весь скин целиком (от Браузера до Микшера) с лайками и счётчиком установок; описание и теги — по клику.
- **Легко найти своё** — сортировка по новизне, установкам и лайкам, фильтры по цвету и тегам, отдельные списки избранных, установленных и своих скинов.
- **Пакеты `.skinlab` с проверкой SHA-256** — безопасная установка в 1 клик, локальный экспорт/импорт и ключи автора для редактирования или удаления своих публикаций.

---

### `03` — Локальный AI API и встроенный MCP-сервер

Подключи свою нейросеть (**Claude Code**, **Cursor**, **Codex**, **Antigravity** или свой скрипт), чтобы она сама подбирала и расставляла картинки, настраивала цвета, смотрела живой рендер PNG и даже публиковала скины в Мастерскую напрямую — без кликов по экрану.

<p align="center">
  <img src="docs/screenshots/v14-ai-ru.jpg" alt="Локальный AI API и MCP-сервер Ableton Skin Lab">
</p>

- **Строго локально и безопасно** — выключен по умолчанию, слушает только `127.0.0.1:47831`, защищён CSPRNG-ключом `asl_...` (Bearer, constant-time проверка) и защитой от DNS-rebinding / cross-origin.
- **REST + Streamable HTTP MCP (`/mcp`)** — 16 инструментов: геометрия панелей (`/v1/info`), скины, слои картинок (`path` / `url` / `base64`), палитра, живое PNG-превью (`/v1/preview.png`), экспорт/импорт `.skinlab` и полный цикл работы с Мастерской.
- **Подключение в 1 клик** — готовый промпт для нейросети и конфиг MCP JSON копируются одной кнопкой: шестерёнка → **Доступ для нейросети (AI API)**. Применение темы `.ask` в Ableton Live всегда остаётся за тобой.

---

### `04` — Тихое автообновление и лёгкий фоновый движок

- **Автообновление (включено по умолчанию)** — и фоновый движок в трее, и редактор проверяют релизы на GitHub раз в 4 часа, сверяют размер, PE-заголовок и **SHA-256**, безопасно подменяют `AbletonSkinLab.exe` и перезапускаются без мигания настроек Live. Можно в любой момент отключить в настройках (шестерёнка) или в трее.
- **Бережёт CPU и батарею** — автоматически ставит на паузу захват экрана (WGC) и UI Automation, когда Ableton Live свёрнут, перекрыт другим окном или скин выключен.
- **Поддержка Full Screen (`F11`) и разных языков Live**.

---

### `05` — Как начать

1. Скачай [**AbletonSkinLab.exe**](https://github.com/Maximus657/ableton-skin-lab/releases/latest/download/AbletonSkinLab.exe) — один файл без установщика.
2. Если Windows SmartScreen предупредит *(у файла нет платной подписи)* — нажми **Подробнее → Выполнить в любом случае**.
3. Открой Ableton Live, перетащи картинки в Ableton Skin Lab, подкрути вид и нажми **Применить в Live**.

> Картинки появляются в Ableton Live мгновенно. Новые цвета интерфейса применяются по кнопке **Применить в Live** (Live на секунду откроет настройки, чтобы переключить тему). Редактор можно закрыть — лёгкий движок в трее продолжит рисовать скин.

---

### `06` — Как это устроено, CLI и сборка

Ableton Skin Lab ничего не инжектит в процесс Ableton Live и не трогает исполняемые файлы Live:

| Слой | Как работает |
|---|---|
| **Цвета** | Пишет палитру в две темы Live (`Skin Lab A.ask` / `Skin Lab B.ask`) в `Resources\Themes` и выбирает их через Windows UI Automation. |
| **Картинки** | Прозрачное сквозное окно DirectComposition / D3D11 поверх Live захватывает кадр через Windows Graphics Capture и подставляет арт строго вместо пустого фона панелей на GPU. |
| **Панели** | Отслеживает границы Браузера, Аранжировки, Дорожек, Устройств и Справки через UI Automation, чтобы картинки не съезжали при ресайзе. |

<details>
<summary><b>Аргументы командной строки</b></summary>

| Команда | Действие |
|---|---|
| `AbletonSkinLab.exe` | Открыть редактор (и запустить фоновый движок, если не запущен) |
| `AbletonSkinLab.exe --background` | Только фоновый движок в трее (рисует картинки поверх Live) |
| `AbletonSkinLab.exe --update` | Проверить релизы на GitHub и сразу обновиться, если вышла новая версия |
| `AbletonSkinLab.exe --new-skin "Имя" cover.png` | Создать скин из картинки и переключиться на него |

</details>

<details>
<summary><b>Сборка из исходников</b></summary>

Нужны [Rust](https://rustup.rs) (stable, MSVC) и Windows 10/11 SDK.

```bash
cd app
cargo test
cargo build --release
```

Готовый файл: `app/target/release/AbletonSkinLab.exe`.

</details>

<details>
<summary><b>Полезно знать и удаление</b></summary>

- Проверено на Windows 11 с Ableton Live 12 и 13 Beta. На старых сборках Windows 10 вокруг Live может появляться тонкая жёлтая рамка Windows Graphics Capture.
- Конфиг, копии картинок, кэш Мастерской и лог хранятся в `%APPDATA%\SkinLab`.
- Запись всего экрана сохраняет скин; захват отдельного окна Live — нет.
- **Удаление:** выключи **Скин в Live** (вернёт родную тему Live), выключи в настройках **Запускать вместе с Windows**, нажми **Выход** в трее и удали `AbletonSkinLab.exe` + `%APPDATA%\SkinLab`.

</details>

---

<div align="center">

Сделал музыкант **blueberry** · [YouTube @blueberry.4677](https://www.youtube.com/@blueberry.4677) · [Лицензия MIT](LICENSE)

<sub>Арт на скриншотах принадлежит его авторам и не входит в дистрибутив приложения.<br>Проект не связан с Ableton AG и не одобрен ею. Ableton и Live — товарные знаки Ableton AG.</sub>

</div>
