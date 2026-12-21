export type Lang = 'en' | 'ru';

export const SITE_URL = 'https://maximus657.github.io/ableton-skin-lab/';
export const DOWNLOAD_URL = 'https://github.com/Maximus657/ableton-skin-lab/releases/latest/download/AbletonSkinLab.exe';
export const GITHUB_URL = 'https://github.com/Maximus657/ableton-skin-lab';
export const WORKSHOP_API = 'https://ableton-skin-lab-workshop.ableton-skin-lab.workers.dev/api/skins?sort=popular&limit=250';

// Skins from the Workshop to try on at the top. `a` is the skin's own button colour, `b` a second
// colour from its picture: the page wears them the way Live does.
export const SKINS = [
  { id: 'acid-eyes', name: 'Acid Eyes Tokyo', a: '#4ade80', b: '#a68cff', x: 45 },
  { id: 'outrun', name: 'Outrun Sunset Drive', a: '#f45da8', b: '#38bdf8', x: 38 },
  { id: 'jellyfish', name: 'Abyssal Jellyfish', a: '#38bdf8', b: '#6d5cff', x: 78 },
  { id: 'blade', name: 'Blade 2049 Amber', a: '#f59e0b', b: '#ff5a36', x: 50 },
  { id: 'gargantua', name: 'Gargantua Violet', a: '#b06cff', b: '#e3d4ff', x: 45 },
  { id: 'sakura', name: 'Sakura Obsidian Moon', a: '#f472b6', b: '#f5dbe4', x: 88 },
];
export type Skin = (typeof SKINS)[number];

export const PANELS = ['browser', 'lanes', 'tracks', 'device'] as const;
export type Panel = (typeof PANELS)[number];

export const MODES = ['blur', 'ink', 'black'] as const;

export const HUES = {
  grey: '#c4c4cf',
  red: '#f8566a',
  amber: '#f7ab3c',
  green: '#4ade80',
  blue: '#45b9f5',
  violet: '#a970f8',
  pink: '#f66db3',
} as const;
export type Hue = keyof typeof HUES;

export const COPY = {
  en: {
    nav: { panels: 'How it looks', workshop: 'Workshop', faq: 'FAQ', download: 'Download' },
    title: 'Your own art inside Ableton Live',
    lead: 'Skin Lab puts your pictures behind Live’s panels and recolours the interface to match. The grid, clips and text stay on top, easy to read.',
    cta: 'Download for Windows',
    meta: 'Free, one 10 MB file. Windows 10 and 11, Live 12 and 13.',
    share: 'Send the link to my PC',
    shared: 'Link copied',
    metaPhone: 'Skin Lab is a free Windows app: open the link on your computer.',
    tryOn: 'Try a skin on',
    before: 'Stock Live',
    drag: 'Drag to compare with stock Live',

    panelsTitle: 'A picture for every panel',
    panelsLead: 'One picture for the whole window, or a different one for the browser, the arrangement, the mixer and the devices. Live’s colours follow. Click a panel to take its picture away or put it back.',
    panels: { browser: 'Browser', lanes: 'Arrangement', tracks: 'Tracks and mixer', device: 'Devices' },
    colours: 'Live’s colours',

    modesTitle: 'Easy to work on top of',
    modesLead: 'The grid is always drawn over the picture. And if the art gets in the way, there is a switch for that.',
    modes: {
      blur: ['Blur', 'Details stop catching the eye, the mood stays.'],
      ink: ['Lines only, no paper', 'An ink drawing lies on the panel without its white sheet.'],
      black: ['Melt the black background', 'Dark art blends into the panel, with no black box around it.'],
    },

    wsTitle: 'Ready-made skins in the Workshop',
    wsLead: (n: number) => `${n} skins, built into the app. Pick one and it goes on in one click. You can publish your own there too.`,
    wsDown: 'The Workshop isn’t answering right now, so there is nothing to show here. Try again a bit later.',
    hues: { grey: 'Grey', red: 'Red', amber: 'Amber', green: 'Green', blue: 'Blue', violet: 'Violet', pink: 'Pink' },
    all: 'All',
    more: (n: number) => `Show ${n} more`,
    close: 'Close',
    prev: 'Previous skin',
    next: 'Next skin',
    file: 'Skin file (.skinlab)',

    appTitle: 'The editor shows your own Live window',
    appPoints: [
      ['Drag, scale, done', 'Drop a picture onto a panel, move it with the mouse, zoom with the wheel.'],
      ['Colours from the picture', '“Match the picture” builds Live’s theme from your art. Fine-tune it with five sliders.'],
      ['Skins are files', 'Save a skin as .skinlab, send it to a friend or publish it in the Workshop.'],
      ['An AI agent can build one', 'Turn on the local API and Claude Code, Cursor or Codex will put a skin together from your description.'],
    ],

    faqTitle: 'Questions',
    faq: [
      ['Does it change Ableton’s files?', 'No. Pictures are drawn by a separate transparent layer over the window, colours are two regular Live themes in the Themes folder. Switch off “Skin in Live” and your usual theme is back.'],
      ['Windows says “protected your PC”', 'The app isn’t signed yet: a certificate costs about $400 a year. Click “More info”, then “Run anyway”. All the code is open on GitHub.'],
      ['Will Live slow down?', 'The app pauses itself when Live is minimised or covered, and uses almost no CPU when idle.'],
      ['How do updates work?', 'The app updates itself and checks every download’s checksum. You can turn this off in the settings.'],
      ['Is there a Mac version?', 'Not yet. The layer over the window relies on graphics that only Windows has.'],
      ['How much is it?', 'Nothing. It is free and open source under the MIT licence.'],
    ],
    finalTitle: 'Put your picture on it',
    finalLead: 'Open Live, drop a picture into Skin Lab, press “Apply to Live”.',
    footer: 'Made by',
  },
  ru: {
    nav: { panels: 'Как выглядит', workshop: 'Мастерская', faq: 'Вопросы', download: 'Скачать' },
    title: 'Свои картинки внутри Ableton Live',
    lead: 'Skin Lab ставит твои картинки за панели Live и перекрашивает интерфейс под них. Сетка, клипы и текст остаются сверху и хорошо читаются.',
    cta: 'Скачать для Windows',
    meta: 'Бесплатно, один файл на 10 МБ. Windows 10 и 11, Live 12 и 13.',
    share: 'Отправить ссылку на компьютер',
    shared: 'Ссылка скопирована',
    metaPhone: 'Skin Lab — бесплатная программа для Windows, открой ссылку на компьютере.',
    tryOn: 'Примерь скин',
    before: 'Обычный Live',
    drag: 'Потяни, чтобы сравнить с обычным Live',

    panelsTitle: 'Своя картинка на каждую панель',
    panelsLead: 'Одна картинка на всё окно или разные для браузера, аранжировки, микшера и устройств. Цвета Live подстроятся сами. Нажми на панель, чтобы убрать с неё картинку или вернуть.',
    panels: { browser: 'Браузер', lanes: 'Аранжировка', tracks: 'Дорожки и микшер', device: 'Устройства' },
    colours: 'Цвета Live',

    modesTitle: 'Поверх удобно работать',
    modesLead: 'Сетка всегда рисуется поверх картинки. А если арт мешает, для этого есть переключатель.',
    modes: {
      blur: ['Размытие', 'Детали не цепляют глаз, настроение остаётся.'],
      ink: ['Только линии, без бумаги', 'Рисунок тушью ложится на панель без белого листа.'],
      black: ['Растворить чёрный фон', 'Тёмный арт сливается с панелью, чёрного прямоугольника вокруг нет.'],
    },

    wsTitle: 'Готовые скины в Мастерской',
    wsLead: (n: number) => `Скинов уже ${n}, и все они прямо в программе. Выбираешь и ставишь в один клик. Свой туда тоже можно выложить.`,
    wsDown: 'Мастерская сейчас не отвечает, поэтому показать нечего. Загляни чуть позже.',
    hues: { grey: 'Серые', red: 'Красные', amber: 'Янтарные', green: 'Зелёные', blue: 'Синие', violet: 'Фиолетовые', pink: 'Розовые' },
    all: 'Все',
    more: (n: number) => `Показать ещё ${n}`,
    close: 'Закрыть',
    prev: 'Предыдущий скин',
    next: 'Следующий скин',
    file: 'Файл скина (.skinlab)',

    appTitle: 'В редакторе видно твоё окно Live',
    appPoints: [
      ['Перетащил, подвинул, готово', 'Кидаешь картинку на панель, двигаешь мышкой, масштаб меняешь колёсиком.'],
      ['Цвета из картинки', '«Подобрать по картинке» соберёт тему Live из твоего арта. Дальше можно докрутить пятью ползунками.'],
      ['Скин — это файл', 'Сохрани его в .skinlab, отправь другу или выложи в Мастерскую.'],
      ['Скин может собрать нейросеть', 'Включи локальный API, и Claude Code, Cursor или Codex соберут скин по твоему описанию.'],
    ],

    faqTitle: 'Вопросы',
    faq: [
      ['Программа меняет файлы Ableton?', 'Нет. Картинки рисует отдельный прозрачный слой поверх окна, а цвета — это две обычные темы Live в папке Themes. Выключишь «Скин в Live», и вернётся твоя прежняя тема.'],
      ['Windows пишет «Система защитила ваш компьютер»', 'У программы пока нет подписи: сертификат стоит около $400 в год. Нажми «Подробнее», потом «Выполнить в любом случае». Весь код открыт на GitHub.'],
      ['Live не начнёт тормозить?', 'Программа сама засыпает, когда Live свёрнут или перекрыт, и в простое почти не грузит процессор.'],
      ['Как она обновляется?', 'Сама, и сверяет контрольную сумму каждой загрузки. Это можно отключить в настройках.'],
      ['А на Mac?', 'Пока нет: слой поверх окна работает на графике, которая есть только в Windows.'],
      ['Сколько стоит?', 'Нисколько. Программа бесплатная, код открыт под лицензией MIT.'],
    ],
    finalTitle: 'Поставь свою картинку',
    finalLead: 'Открой Live, перетащи картинку в Skin Lab и нажми «Применить в Live».',
    footer: 'Сделал',
  },
} as const;
