import { useCallback, useEffect, useRef, useState } from 'react';
import { COPY, DOWNLOAD_URL, GITHUB_URL, SKINS, WORKSHOP_API, type Lang } from './i18n';
import { DitherWave } from './DitherWave';

interface WorkshopSkin {
  id: string;
  name: string;
  author: string;
  preview_url: string;
}

function Compare({ lang }: { lang: Lang }) {
  const t = COPY[lang];
  const [skin, setSkin] = useState(SKINS[0]);
  const [pct, setPct] = useState(50);
  const ref = useRef<HTMLDivElement | null>(null);
  const dragging = useRef(false);

  useEffect(() => {
    SKINS.forEach((s) => {
      const img = new Image();
      img.src = s.image;
    });
  }, []);

  const move = useCallback((x: number) => {
    const r = ref.current?.getBoundingClientRect();
    if (!r) return;
    setPct(Math.max(0, Math.min(100, ((x - r.left) / r.width) * 100)));
  }, []);

  return (
    <figure className="compare-wrap">
      <div
        ref={ref}
        className="compare"
        onPointerDown={(e) => {
          dragging.current = true;
          e.currentTarget.setPointerCapture(e.pointerId);
          move(e.clientX);
        }}
        onPointerMove={(e) => dragging.current && move(e.clientX)}
        onPointerUp={() => (dragging.current = false)}
        role="slider"
        aria-valuenow={Math.round(pct)}
        aria-label={t.drag}
        tabIndex={0}
        onKeyDown={(e) => {
          if (e.key === 'ArrowLeft') setPct((p) => Math.max(0, p - 5));
          if (e.key === 'ArrowRight') setPct((p) => Math.min(100, p + 5));
        }}
      >
        <img src="./assets/hero-before.webp" alt={t.before} draggable={false} />
        <img
          src={skin.image}
          alt={skin.name}
          draggable={false}
          style={{ clipPath: `inset(0 0 0 ${pct}%)` }}
        />
        <div className="compare-line" style={{ left: `${pct}%` }}>
          <span className="compare-knob" />
        </div>
        <span className="compare-label left">{t.before}</span>
        <span className="compare-label right">{skin.name}</span>
      </div>
      <figcaption>
        <span className="muted">{t.drag}</span>
        <span className="skin-tabs">
          {SKINS.map((s) => (
            <button key={s.id} type="button" aria-pressed={s.id === skin.id} onClick={() => setSkin(s)}>
              {s.name}
            </button>
          ))}
        </span>
      </figcaption>
    </figure>
  );
}

function Workshop({ lang }: { lang: Lang }) {
  const t = COPY[lang];
  const [skins, setSkins] = useState<WorkshopSkin[]>([]);
  const [total, setTotal] = useState(107);

  useEffect(() => {
    fetch(WORKSHOP_API)
      .then((r) => r.json())
      .then((d) => {
        const list: WorkshopSkin[] = Array.isArray(d?.skins) ? d.skins : [];
        setTotal(list.length || 107);
        setSkins(list.filter((s) => !/^(мой скин|my skin)$/i.test(s.name.trim())).slice(0, 9));
      })
      .catch(() => {});
  }, []);

  return (
    <section id="workshop" className="section">
      <h2>{t.wsTitle}</h2>
      <p className="lead narrow">{t.wsLead(total)}</p>
      <div className="grid">
        {skins.map((s) => (
          <article key={s.id} className="tile">
            <img src={s.preview_url} alt={s.name} loading="lazy" />
            <div className="tile-text">
              <span>{s.name}</span>
              <span className="muted">{s.author}</span>
            </div>
          </article>
        ))}
      </div>
      <a className="text-link" href={DOWNLOAD_URL}>
        {t.wsMore} →
      </a>
    </section>
  );
}

export function App() {
  const [lang, setLang] = useState<Lang>(() => (navigator.language.toLowerCase().startsWith('ru') ? 'ru' : 'en'));
  const t = COPY[lang];

  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);

  return (
    <>
      <div className="top">
      <DitherWave className="wave" />
      <header className="nav">
        <a href="#" className="brand">
          <img src="./assets/icon.png" alt="" width={24} height={24} />
          Ableton Skin Lab
        </a>
        <nav>
          <a href="#workshop">{t.nav.workshop}</a>
          <a href="#faq">{t.nav.faq}</a>
          <a href={GITHUB_URL}>GitHub</a>
          <button type="button" className="lang" onClick={() => setLang(lang === 'ru' ? 'en' : 'ru')}>
            {lang === 'ru' ? 'EN' : 'RU'}
          </button>
          <a className="btn small" href={DOWNLOAD_URL}>
            {t.nav.download}
          </a>
        </nav>
      </header>

      <main>
        <section className="hero">
          <h1>{t.title}</h1>
          <p className="lead">{t.lead}</p>
          <div className="hero-cta">
            <a className="btn" href={DOWNLOAD_URL}>
              {t.cta}
            </a>
            <span className="muted">{t.meta}</span>
          </div>
        </section>
      </main>
      </div>

      <main>

        <Compare lang={lang} />

        <section className="section">
          <h2>{t.stepsTitle}</h2>
          <ol className="steps">
            {t.steps.map(([title, body], i) => (
              <li key={title}>
                <span className="num">{String(i + 1).padStart(2, '0')}</span>
                <h3>{title}</h3>
                <p>{body}</p>
              </li>
            ))}
          </ol>
        </section>

        <Workshop lang={lang} />

        <section className="section editor">
          <div>
            <h2>{t.editorTitle}</h2>
            <ul className="points">
              {t.editorPoints.map((p) => (
                <li key={p}>{p}</li>
              ))}
            </ul>
          </div>
          <img src="./assets/app-editor.webp" alt="Ableton Skin Lab editor" loading="lazy" />
        </section>

        <section id="faq" className="section">
          <h2>{t.faqTitle}</h2>
          <dl className="faq">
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
        <DitherWave className="wave" flip />
        <h2>{t.title}</h2>
        <a className="btn" href={DOWNLOAD_URL}>
          {t.cta}
        </a>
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
