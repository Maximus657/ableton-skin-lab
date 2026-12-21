import { useCallback, useEffect, useRef, useState, type CSSProperties } from 'react';
import {
  COPY,
  DOWNLOAD_URL,
  GITHUB_URL,
  HUES,
  MODES,
  PANELS,
  SITE_URL,
  SKINS,
  WORKSHOP_API,
  type Hue,
  type Lang,
  type Panel,
  type Skin,
} from './i18n';
import { DitherWave } from './DitherWave';

const PHONE = /Android|iPhone|iPad|iPod/.test(navigator.userAgent);
const asset = (name: string) => `./assets/${name}.webp`;

/** The download button. A phone can't run the app, so there it sends the link to a computer. */
function Cta({ lang }: { lang: Lang }) {
  const t = COPY[lang];
  const [copied, setCopied] = useState(false);
  if (!PHONE) {
    return (
      <div className="cta">
        <a className="btn" href={DOWNLOAD_URL}>
          {t.cta}
        </a>
        <span className="muted">{t.meta}</span>
      </div>
    );
  }
  const share = async () => {
    if (navigator.share) return navigator.share({ title: 'Ableton Skin Lab', url: SITE_URL }).catch(() => {});
    await navigator.clipboard.writeText(SITE_URL);
    setCopied(true);
  };
  return (
    <div className="cta">
      <button type="button" className="btn" onClick={share}>
        {copied ? t.shared : t.share}
      </button>
      <span className="muted">{t.metaPhone}</span>
    </div>
  );
}

/** Live before and after, with a line to drag between them. */
function Compare({ lang, skin }: { lang: Lang; skin: Skin }) {
  const t = COPY[lang];
  const [pct, setPct] = useState(41);
  const [shown, setShown] = useState({ now: skin, was: skin });
  const ref = useRef<HTMLDivElement | null>(null);
  const dragging = useRef(false);

  // the new skin is wiped over the old one as soon as its picture is ready
  useEffect(() => {
    const img = new Image();
    img.onload = () => {
      setShown((s) => (s.now === skin ? s : { now: skin, was: s.now }));
      setPct((p) => (p > 90 ? 41 : p));
    };
    img.src = asset(`skin-${skin.id}`);
    return () => {
      img.onload = null;
    };
  }, [skin]);

  const move = useCallback((x: number) => {
    const r = ref.current?.getBoundingClientRect();
    if (!r) return;
    setPct(Math.max(0, Math.min(100, ((x - r.left) / r.width) * 100)));
  }, []);

  return (
    <div
      ref={ref}
      className="window compare"
      style={{ '--p': `${pct}%`, '--x': `${shown.now.x}%` } as CSSProperties}
      onPointerDown={(e) => {
        dragging.current = true;
        // a finger may be scrolling the page: wait until it moves sideways
        if (e.pointerType === 'mouse') {
          e.currentTarget.setPointerCapture(e.pointerId);
          move(e.clientX);
        }
      }}
      onPointerMove={(e) => dragging.current && move(e.clientX)}
      onPointerUp={() => (dragging.current = false)}
      onPointerCancel={() => (dragging.current = false)}
      role="slider"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(pct)}
      aria-label={t.drag}
      tabIndex={0}
      onKeyDown={(e) => {
        const step = { ArrowLeft: -5, ArrowRight: 5 }[e.key];
        if (step) setPct((p) => Math.max(0, Math.min(100, p + step)));
      }}
    >
      <img src={asset('live-before')} alt={t.before} draggable={false} />
      <img className="after" src={asset(`skin-${shown.was.id}`)} alt="" draggable={false} />
      <img
        key={shown.now.id}
        className={shown.now === shown.was ? 'after' : 'after wipe'}
        src={asset(`skin-${shown.now.id}`)}
        alt={shown.now.name}
        draggable={false}
      />
      <span className="tag left">{t.before}</span>
      <span className="tag right">{shown.now.name}</span>
      <div className="line">
        <svg viewBox="0 0 36 36" width="36" height="36" aria-hidden="true">
          <circle cx="18" cy="18" r="18" fill="#fff" />
          <path d="M14 12l-6 6 6 6M22 12l6 6-6 6" fill="none" stroke="#0a0a0f" strokeWidth="2.4" />
        </svg>
      </div>
    </div>
  );
}

/** Live's window where every panel's picture can be taken away and put back. */
function Panels({ lang }: { lang: Lang }) {
  const t = COPY[lang];
  const [off, setOff] = useState<Panel[]>([]);
  const [colours, setColours] = useState(true);
  const [ready, setReady] = useState(false); // no bare grey Live while the skin is still loading
  const flip = (p: Panel) => setOff((o) => (o.includes(p) ? o.filter((x) => x !== p) : [...o, p]));

  return (
    <section id="panels" className="section">
      <h2>{t.panelsTitle}</h2>
      <p className="lead">{t.panelsLead}</p>
      <div className="chips">
        {PANELS.map((p) => (
          <button key={p} type="button" className="chip" aria-pressed={!off.includes(p)} onClick={() => flip(p)}>
            {t.panels[p]}
          </button>
        ))}
        <button type="button" className="chip" aria-pressed={colours} onClick={() => setColours(!colours)}>
          {t.colours}
        </button>
      </div>
      <div className="scroller">
        <div className={ready ? 'window panels' : 'window panels loading'}>
          <img src={asset('live-before')} alt={t.before} loading="lazy" decoding="sync" />
          <img src={asset('panels-colours')} alt="" loading="lazy" decoding="sync" className={colours ? '' : 'gone'} />
          {PANELS.map((p) => (
            <button
              key={p}
              type="button"
              className={off.includes(p) ? `panel ${p} gone` : `panel ${p}`}
              aria-label={t.panels[p]}
              aria-pressed={!off.includes(p)}
              onClick={() => flip(p)}
            >
              <img src={asset('panels-pictures')} alt="" loading="lazy" decoding="sync" />
              <img
                src={asset('panels-full')}
                alt=""
                loading="lazy"
                decoding="sync"
                className={colours ? '' : 'gone'}
                onLoad={() => setReady(true)}
              />
            </button>
          ))}
        </div>
      </div>
    </section>
  );
}

function Modes({ lang }: { lang: Lang }) {
  const t = COPY[lang];
  const [off, setOff] = useState<string[]>([]);
  return (
    <section className="section">
      <h2>{t.modesTitle}</h2>
      <p className="lead">{t.modesLead}</p>
      <div className="modes">
        {MODES.map((m) => {
          const on = !off.includes(m);
          return (
            <button
              key={m}
              type="button"
              role="switch"
              aria-checked={on}
              aria-label={t.modes[m][0]}
              className="mode"
              onClick={() => setOff((o) => (on ? [...o, m] : o.filter((x) => x !== m)))}
            >
              <span className="shot">
                <img src={asset(`mode-${m}-off`)} alt="" loading="lazy" decoding="sync" />
                <img src={asset(`mode-${m}-on`)} alt="" loading="lazy" decoding="sync" className={on ? '' : 'gone'} />
              </span>
              <span className="mode-name">
                {t.modes[m][0]}
                <span className="toggle" />
              </span>
              <span className="muted">{t.modes[m][1]}</span>
            </button>
          );
        })}
      </div>
    </section>
  );
}

interface WorkshopSkin {
  id: string;
  name: string;
  description: string;
  colors: [number, number, number][];
  preview_url: string;
  download_url: string;
}

/** Which of the filter's colours a skin goes under, by its main colour. */
function hueOf([r, g, b]: [number, number, number]): Hue {
  const max = Math.max(r, g, b);
  const d = max - Math.min(r, g, b);
  if (d < 28) return 'grey';
  const h = 60 * (max === r ? ((g - b) / d + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4);
  if (h < 18 || h >= 345) return 'red';
  if (h < 65) return 'amber';
  if (h < 170) return 'green';
  if (h < 240) return 'blue';
  return h < 290 ? 'violet' : 'pink';
}

const PAGE = 12;

function Workshop({ lang }: { lang: Lang }) {
  const t = COPY[lang];
  const [skins, setSkins] = useState<WorkshopSkin[] | null>(null); // null: still loading
  const [hue, setHue] = useState<Hue | null>(null);
  const [count, setCount] = useState(PAGE);
  const [open, setOpen] = useState<number | null>(null);
  const dialog = useRef<HTMLDialogElement | null>(null);

  useEffect(() => {
    fetch(WORKSHOP_API)
      .then((r) => r.json())
      .then((d) => setSkins(d.skins.filter((s: WorkshopSkin) => !/^(мой скин|my skin)$/i.test(s.name.trim()))))
      .catch(() => setSkins([]));
  }, []);

  useEffect(() => {
    if (open !== null && !dialog.current?.open) dialog.current?.showModal();
  }, [open]);

  const all = skins ?? [];
  const list = hue ? all.filter((s) => hueOf(s.colors[0]) === hue) : all;
  const big = open === null ? null : list[open];
  const step = (n: number) => setOpen((i) => (i === null ? i : (i + n + list.length) % list.length));
  const pick = (h: Hue | null) => {
    setHue(h);
    setCount(PAGE);
  };

  return (
    <section id="workshop" className="section">
      <h2>{t.wsTitle}</h2>
      <p className="lead">{t.wsLead(all.length || 106)}</p>
      <div className="chips" hidden={skins?.length === 0}>
        <button type="button" className="chip" aria-pressed={hue === null} onClick={() => pick(null)}>
          {t.all}
        </button>
        {(Object.keys(HUES) as Hue[]).map((h) => (
          <button key={h} type="button" className="chip" aria-pressed={hue === h} onClick={() => pick(h)}>
            <span className="dot" style={{ background: HUES[h] }} />
            {t.hues[h]}
          </button>
        ))}
      </div>
      {skins?.length === 0 && <p className="lead">{t.wsDown}</p>}
      <div className="grid">
        {!skins && Array.from({ length: PAGE }, (_, i) => <div key={i} className="tile empty" />)}
        {list.slice(0, count).map((s, i) => (
          <button key={s.id} type="button" className="tile" onClick={() => setOpen(i)}>
            <img src={s.preview_url} alt="" loading="lazy" />
            {s.name}
          </button>
        ))}
      </div>
      {list.length > count && (
        <button type="button" className="btn ghost more" onClick={() => setCount(count + PAGE * 2)}>
          {t.more(Math.min(PAGE * 2, list.length - count))}
        </button>
      )}

      <dialog
        ref={dialog}
        aria-label={big?.name}
        onClose={() => setOpen(null)}
        onClick={(e) => e.target === e.currentTarget && e.currentTarget.close()}
        onKeyDown={(e) => {
          if (e.key === 'ArrowLeft') step(-1);
          if (e.key === 'ArrowRight') step(1);
        }}
      >
        {big && (
          <div className="big">
            <img src={big.preview_url} alt={big.name} />
            <div className="big-text">
              <div>
                <h3>{big.name}</h3>
                {/* the Workshop keeps descriptions in English only */}
                {lang === 'en' && <p className="muted">{big.description}</p>}
              </div>
              <div className="big-actions">
                <a className="text-link" href={big.download_url}>
                  {t.file}
                </a>
                <button type="button" className="round" aria-label={t.prev} onClick={() => step(-1)}>
                  ←
                </button>
                <button type="button" className="round" aria-label={t.next} onClick={() => step(1)}>
                  →
                </button>
                <button type="button" className="round" aria-label={t.close} onClick={() => dialog.current?.close()}>
                  ✕
                </button>
              </div>
            </div>
          </div>
        )}
      </dialog>
    </section>
  );
}

export function App() {
  const [lang, setLang] = useState<Lang>(() => (navigator.language.toLowerCase().startsWith('ru') ? 'ru' : 'en'));
  const [skin, setSkin] = useState<Skin>(SKINS[0]);
  const t = COPY[lang];

  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);

  // the page takes the skin's colours, like Live does
  useEffect(() => {
    document.documentElement.style.setProperty('--a', skin.a);
    document.documentElement.style.setProperty('--b', skin.b);
  }, [skin]);

  return (
    <>
      <div className="top">
        <DitherWave a={skin.a} b={skin.b} />
        <header className="nav">
          <a href="#" className="brand">
            <img src="./assets/icon.png" alt="" width={28} height={28} />
            Ableton Skin Lab
          </a>
          <nav>
            <a href="#panels">{t.nav.panels}</a>
            <a href="#workshop">{t.nav.workshop}</a>
            <a href="#faq">{t.nav.faq}</a>
            <a href={GITHUB_URL}>GitHub</a>
            <button type="button" className="lang" onClick={() => setLang(lang === 'ru' ? 'en' : 'ru')}>
              {lang === 'ru' ? 'EN' : 'RU'}
            </button>
            {!PHONE && (
              <a className="btn small" href={DOWNLOAD_URL}>
                {t.nav.download}
              </a>
            )}
          </nav>
        </header>

        <section className="hero">
          <div className="hero-text">
            <h1>{t.title}</h1>
            <p className="lead">{t.lead}</p>
            <Cta lang={lang} />
          </div>
          <div className="rail" role="group" aria-label={t.tryOn}>
            <span className="rail-title">{t.tryOn}</span>
            {SKINS.map((s) => (
              <button
                key={s.id}
                type="button"
                aria-pressed={s === skin}
                aria-label={s.name}
                title={s.name}
                onClick={() => setSkin(s)}
              >
                <img src={asset(`skin-${s.id}-s`)} alt="" draggable={false} />
              </button>
            ))}
          </div>
          <Compare lang={lang} skin={skin} />
        </section>
      </div>

      <main>
        <Panels lang={lang} />
        <Modes lang={lang} />
        <Workshop lang={lang} />

        <section className="section">
          <h2>{t.appTitle}</h2>
          <img
            className="window app"
            src={asset(`app-${lang}`)}
            alt={t.appTitle}
            width={1480}
            height={880}
            loading="lazy"
          />
          <dl className="points">
            {t.appPoints.map(([title, body]) => (
              <div key={title}>
                <dt>{title}</dt>
                <dd>{body}</dd>
              </div>
            ))}
          </dl>
        </section>

        <section id="faq" className="section">
          <h2>{t.faqTitle}</h2>
          <dl className="points faq">
            {t.faq.map(([q, a]) => (
              <div key={q}>
                <dt>{q}</dt>
                <dd>{a}</dd>
              </div>
            ))}
          </dl>
        </section>
      </main>

      <section className="final">
        <DitherWave a={skin.a} b={skin.b} flip />
        <h2>{t.finalTitle}</h2>
        <p className="lead">{t.finalLead}</p>
        <Cta lang={lang} />
      </section>

      <footer className="footer">
        <span>
          {t.footer} <a href="https://www.youtube.com/@blueberry.4677">blueberry</a>
        </span>
        <a href={GITHUB_URL}>GitHub</a>
      </footer>
    </>
  );
}
