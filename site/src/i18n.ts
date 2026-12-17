export type Lang = 'en' | 'ru';

export interface PresetSkin {
  id: string;
  name: string;
  author: string;
  styleTag: string;
  image: string;
  stops: [[number, number, number], [number, number, number], [number, number, number], [number, number, number]];
  accent: string;
  accent2: string;
}

export const HERO_PRESETS: PresetSkin[] = [
  {
    id: 'scarlet',
    name: 'Scarlet Rain Bokeh',
    author: 'blueberry',
    styleTag: 'blur · bokeh',
    image: './assets/after-scarlet.webp',
    stops: [
      [34, 10, 16],
      [226, 56, 74],
      [255, 198, 190],
      [255, 134, 62],
    ],
    accent: '#ff4d63',
    accent2: '#ff9642',
  },
  {
    id: 'makima',
    name: 'Makima Velvet',
    author: 'blueberry',
    styleTag: 'anime · crimson',
    image: './assets/after-makima.webp',
    stops: [
      [28, 10, 20],
      [216, 48, 86],
      [255, 204, 214],
      [158, 92, 255],
    ],
    accent: '#e84372',
    accent2: '#b06cff',
  },
  {
    id: 'ultraviolet',
    name: 'Ultraviolet Haze',
    author: 'blueberry',
    styleTag: 'cyber · violet',
    image: './assets/after-ultraviolet.webp',
    stops: [
      [20, 12, 42],
      [142, 86, 255],
      [216, 204, 255],
      [52, 212, 255],
    ],
    accent: '#9d6bff',
    accent2: '#3ad4ff',
  },
  {
    id: 'musashi',
    name: 'Gold Leaf Musashi',
    author: 'blueberry',
    styleTag: 'ink · gold',
    image: './assets/after-gold-ink.webp',
    stops: [
      [28, 22, 10],
      [224, 174, 58],
      [255, 238, 192],
      [220, 96, 62],
    ],
    accent: '#e6b84c',
    accent2: '#e26a48',
  },
];

export const COPY = {
  en: {
    navWorkshop: 'Workshop',
    navFeatures: 'Features',
    navAi: 'AI / MCP',
    navDownload: 'Download',
    badge: 'Free & Open-Source · Zero DLL Injection · 100+ Skins',
    heroLine1: 'Wallpaper Engine',
    heroLine2: 'inside Ableton Live.',
    heroSub:
      'Put custom artwork, bokeh blur, ink art, and cover-matched OKLCH themes straight into Ableton Live panels — while keeping clips, meters, knobs, and text razor-sharp.',
    ctaDownload: 'Download Free (.exe)',
    ctaGithub: 'View on GitHub',
    ctaGif: 'Export Before/After GIF',
    ctaGifBusy: 'Encoding GIF…',
    trust1: 'Zero DLL injection',
    trust2: 'Never modifies Live binaries',
    trust3: 'Rust + DirectComposition GPU',
    trust4: 'Windows 10/11 · Live 11 / 12 / 13',
    smartscreenLink: 'Windows SmartScreen info',
    beforeLabel: 'Stock Ableton Live',
    afterLabel: 'Ableton Skin Lab',
    dragHint: 'Drag slider to compare · pick a live preset below',
    featKicker: '01 — ARCHITECTURE',
    featTitle: 'Built for producers who care about flow & safety',
    featSub: 'Engineered in Rust so your DAW stays rock-solid during heavy sessions, with near-zero background CPU.',
    feats: [
      {
        title: 'Per-Panel Artwork & Shaders',
        desc: 'Drop pictures into Browser, Arrangement, Mixer, Devices, or full window. Built-in blur, chalk ink-lift, black-to-panel screen blend, and readable text rim.',
      },
      {
        title: '1-Click Community Workshop',
        desc: 'Browse 100+ curated anime, cyberpunk, lo-fi bokeh, and minimal studio skins directly inside the app — SHA-256 verified packages and instant switching.',
      },
      {
        title: 'Safe GPU Overlay · Zero Hacks',
        desc: 'Floats a click-through DirectComposition overlay keyed only into empty panel backgrounds. Never injects DLLs or touches Ableton Live executables.',
      },
    ],
    wsKicker: '02 — LIVE COMMUNITY WORKSHOP',
    wsTitle: '100+ skins ready in one click',
    wsSub: 'Live feed straight from the Ableton Skin Lab Workshop. Click any skin to inspect full-size, or download the app to install it instantly.',
    wsSearch: 'Search skins, tags, authors…',
    wsSortPop: 'Popular',
    wsSortNew: 'Newest',
    wsSortTop: 'Top Liked',
    wsShowMore: 'Show more skins',
    wsLoading: 'Loading live Workshop skins…',
    wsEmpty: 'No skins match that filter.',
    wsInstallCta: 'Install in Ableton Skin Lab',
    aiKicker: '03 — BUILT-IN LOCAL AI API & MCP',
    aiTitle: 'Let Claude or Cursor design skins for you',
    aiSub:
      'Ableton Skin Lab includes a local-only REST API & Streamable HTTP MCP server (127.0.0.1:47831). Your AI agent places art, tunes OKLCH colours, inspects live PNG previews, and leaves final Live theme approval to you.',
    aiReplay: 'Replay Agent Run',
    aiCopyMcp: 'Copy MCP JSON',
    aiCopied: 'Copied!',
    aiApprovalTitle: 'Human Approval Gate',
    aiApprovalDesc: 'Agent updates live preview safely; clicking "Apply to Live" always stays in your hands.',
    smartTitle: 'About Windows SmartScreen',
    smartBody:
      'Ableton Skin Lab is a free, MIT open-source indie project without a paid $400/yr code-signing certificate yet. Windows may show "Windows protected your PC" on first run — click "More info" → "Run anyway". Every line of Rust source code is public on GitHub.',
    close: 'Close',
    footerMade: 'Made by musician',
    footerOpen: 'MIT Open Source · Windows 10/11',
  },
  ru: {
    navWorkshop: 'Мастерская',
    navFeatures: 'Фишки',
    navAi: 'AI / MCP',
    navDownload: 'Скачать',
    badge: 'Бесплатно · Open-Source · Без DLL-инъекций · 100+ скинов',
    heroLine1: 'Wallpaper Engine',
    heroLine2: 'внутри Ableton Live.',
    heroSub:
      'Ставь арты, боке-блюр, мангу и подобранные под обложку OKLCH-темы прямо в панели Ableton Live — клипы, сетка, ручки и текст остаются кристально чёткими.',
    ctaDownload: 'Скачать бесплатно (.exe)',
    ctaGithub: 'Код на GitHub',
    ctaGif: 'Скачать До/После GIF',
    ctaGifBusy: 'Собираю GIF…',
    trust1: 'Без DLL-инъекций',
    trust2: 'Не трогает файлы Live',
    trust3: 'Rust + GPU DirectComposition',
    trust4: 'Windows 10/11 · Live 11 / 12 / 13',
    smartscreenLink: 'Про Windows SmartScreen',
    beforeLabel: 'Обычный Ableton Live',
    afterLabel: 'Ableton Skin Lab',
    dragHint: 'Потяни ползунок для сравнения · выбери пресет ниже',
    featKicker: '01 — АРХИТЕКТУРА',
    featTitle: 'Сделано для продюсеров: красиво, быстро и безопасно',
    featSub: 'Написано на Rust с нулевой нагрузкой в фоне — твои проекты в Live работают так же стабильно, как раньше.',
    feats: [
      {
        title: 'Арты и шейдеры по панелям',
        desc: 'Ставь картинки в Браузер, Аранжировку, Микшер, Девайсы или на всё окно. Встроенный блюр, режим туши/мела, мягкие края и кайма читаемости текста.',
      },
      {
        title: 'Мастерская на 100+ скинов',
        desc: 'Аниме, киберпанк, лоу-фай боке и тёмный минимализм прямо внутри программы в 1 клик — проверенные SHA-256 пакеты и мгновенное переключение.',
      },
      {
        title: 'Безопасный GPU-оверлей',
        desc: 'Рисует прозрачный DirectComposition-слой только поверх пустых фонов панелей. Никаких патчей экзешника и внедрений в процессы Ableton Live.',
      },
    ],
    wsKicker: '02 — ЖИВАЯ МАСТЕРСКАЯ СООБЩЕСТВА',
    wsTitle: '100+ готовых скинов в один клик',
    wsSub: 'Живой каталог прямо из сервера Ableton Skin Lab. Нажми на любой скин для просмотра во весь экран или скачай программу для установки.',
    wsSearch: 'Поиск по скинам, тегам, авторам…',
    wsSortPop: 'Популярные',
    wsSortNew: 'Новые',
    wsSortTop: 'Топ ♥',
    wsShowMore: 'Показать ещё скины',
    wsLoading: 'Загружаю живую Мастерскую…',
    wsEmpty: 'По этому фильтру ничего не нашлось.',
    wsInstallCta: 'Установить через Ableton Skin Lab',
    aiKicker: '03 — ВСТРОЕННЫЙ ЛОКАЛЬНЫЙ AI API & MCP',
    aiTitle: 'Пусть Claude или Cursor сам соберёт скин',
    aiSub:
      'Внутри встроен локальный REST API и MCP-сервер (127.0.0.1:47831). Нейросеть сама подбирает картинки, настраивает OKLCH-цвета, проверяет живой PNG-рендер, а финальное применение в Live остаётся за тобой.',
    aiReplay: 'Повторить запуск агента',
    aiCopyMcp: 'Скопировать MCP JSON',
    aiCopied: 'Скопировано!',
    aiApprovalTitle: 'Контроль применения',
    aiApprovalDesc: 'Агент безопасно собирает превью; кнопка «Применить к Live» всегда остаётся за человеком.',
    smartTitle: 'Почему появляется Windows SmartScreen',
    smartBody:
      'Ableton Skin Lab — бесплатный open-source проект под лицензией MIT без платного сертификата Microsoft за $400/год. При первом запуске Windows может показать синее окно SmartScreen — нажми «Подробнее» → «Выполнить в любом случае». Весь исходный код на Rust открыт на GitHub.',
    close: 'Закрыть',
    footerMade: 'Сделал музыкант',
    footerOpen: 'MIT Open Source · Windows 10/11',
  },
} as const;
