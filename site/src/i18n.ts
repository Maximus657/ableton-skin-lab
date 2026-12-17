export type Lang = 'en' | 'ru';

export const DOWNLOAD_URL = 'https://github.com/Maximus657/ableton-skin-lab/releases/latest/download/AbletonSkinLab.exe';
export const GITHUB_URL = 'https://github.com/Maximus657/ableton-skin-lab';
export const WORKSHOP_API = 'https://ableton-skin-lab-workshop.ableton-skin-lab.workers.dev/api/skins?sort=popular&limit=250';

export const SKINS = [
  { id: 'outrun', name: 'Outrun Sunset', image: './assets/skin-outrun.webp' },
  { id: 'neon-city', name: 'Neon City', image: './assets/skin-neon-city.webp' },
  { id: 'sakura', name: 'Sakura Moon', image: './assets/skin-sakura.webp' },
  { id: 'jellyfish', name: 'Abyssal Jellyfish', image: './assets/skin-jellyfish.webp' },
  { id: 'acid-eyes', name: 'Acid Eyes', image: './assets/skin-acid-eyes.webp' },
];

export const COPY = {
  en: {
    nav: { workshop: 'Workshop', faq: 'FAQ', download: 'Download' },
    title: 'Your own art inside Ableton Live.',
    lead: 'A free Windows app that puts pictures behind Live’s panels and matches the theme colours to them. Clips, meters and text stay exactly where they were.',
    cta: 'Download for Windows',
    meta: 'Free · open source · Windows 10/11 · Live 11, 12, 13',
    before: 'Stock Live',
    drag: 'Drag to compare',
    stepsTitle: 'How it works',
    steps: [
      ['Drop a picture', 'Onto the browser, the arrangement, the mixer or the whole window.'],
      ['Colours follow', 'Live’s theme is rebuilt from the picture so nothing clashes.'],
      ['Keep working', 'It runs in the tray. Live is never patched or injected.'],
    ],
    wsTitle: 'Or pick one from the Workshop',
    wsLead: (n: number) => `${n} skins made by people who use the app. Install any of them in one click from inside Skin Lab.`,
    wsMore: 'See them all in the app',
    editorTitle: 'The editor',
    editorPoints: [
      'Live preview of your own Ableton window',
      'Blur, ink-on-paper and dark-art blend modes per picture',
      'Export and import skins as .skinlab files',
      'Local REST API and MCP server if you want an AI agent to build skins for you',
    ],
    faqTitle: 'Questions',
    faq: [
      ['Does it change Ableton’s files?', 'No. Pictures are drawn by a separate transparent overlay. Colours are written as two regular Live themes in your Themes folder.'],
      ['Windows says “protected your PC”.', 'The app isn’t code-signed yet (a certificate costs ~$400/year). Click “More info” → “Run anyway”. The full source is on GitHub.'],
      ['Mac?', 'Not yet. The overlay relies on Windows-only graphics APIs.'],
      ['Does it slow Live down?', 'It pauses itself when Live is minimised or covered and uses almost no CPU when idle.'],
      ['How much is it?', 'Free. MIT licence.'],
    ],
    footer: 'Made by',
  },
  ru: {
    nav: { workshop: 'Мастерская', faq: 'Вопросы', download: 'Скачать' },
    title: 'Свои картинки внутри Ableton Live.',
    lead: 'Бесплатная программа для Windows: ставит картинки за панели Live и подбирает под них цвета темы. Клипы, индикаторы и текст остаются на своих местах.',
    cta: 'Скачать для Windows',
    meta: 'Бесплатно · открытый код · Windows 10/11 · Live 11, 12, 13',
    before: 'Обычный Live',
    drag: 'Потяни, чтобы сравнить',
    stepsTitle: 'Как это работает',
    steps: [
      ['Кидаешь картинку', 'На браузер, аранжировку, микшер или всё окно.'],
      ['Цвета подстраиваются', 'Тема Live собирается из картинки, ничего не режет глаз.'],
      ['Работаешь дальше', 'Программа живёт в трее. Live не патчится и ничего в него не внедряется.'],
    ],
    wsTitle: 'Или возьми готовый из Мастерской',
    wsLead: (n: number) => `${n} скинов от тех, кто пользуется программой. Ставятся в один клик прямо из Skin Lab.`,
    wsMore: 'Все скины — в программе',
    editorTitle: 'Редактор',
    editorPoints: [
      'Живое превью твоего собственного окна Ableton',
      'Размытие, режим «тушь на бумаге» и смешивание тёмных артов для каждой картинки',
      'Экспорт и импорт скинов файлами .skinlab',
      'Локальный REST API и MCP-сервер — если хочешь, чтобы скин собрала нейросеть',
    ],
    faqTitle: 'Вопросы',
    faq: [
      ['Программа меняет файлы Ableton?', 'Нет. Картинки рисует отдельный прозрачный слой поверх окна. Цвета записываются как две обычные темы Live в папку Themes.'],
      ['Windows пишет «Система защитила ваш компьютер».', 'У программы пока нет платной подписи (сертификат стоит ~$400 в год). Нажми «Подробнее» → «Выполнить в любом случае». Весь код открыт на GitHub.'],
      ['А на Mac?', 'Пока нет — слой поверх окна работает на графике, которая есть только в Windows.'],
      ['Live не начнёт тормозить?', 'Программа сама засыпает, когда Live свёрнут или перекрыт, и в простое почти не грузит процессор.'],
      ['Сколько стоит?', 'Нисколько. Лицензия MIT.'],
    ],
    footer: 'Сделал',
  },
} as const;
